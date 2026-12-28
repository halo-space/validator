use std::sync::Arc;

use halo::validator::{prelude::*, valid::Valid};
use serde_json::json;

struct Tenant {
    id: i64,
}

struct Owns;

impl Rule for Owns {
    fn validate_params(&self, field: &Field<'_>) -> Result<(), Error> {
        assert!(
            field.context::<Tenant>().is_none(),
            "preflight must be request-independent"
        );
        Ok(())
    }

    async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
        let Some(tenant) = field.context::<Tenant>() else {
            return Ok(false);
        };
        tokio::task::yield_now().await;
        Ok(field.value().int() == Some(tenant.id.into()))
    }
}

#[derive(Validate)]
#[validate(check = "check_owner")]
struct Record {
    #[validate(owns)]
    id: i64,
    owner: i64,
}

async fn check_owner(row: &Record, valid: &mut Valid<'_>) {
    let expected = valid.context::<Tenant>().map(|t| t.id);
    tokio::task::yield_now().await;
    if Some(row.owner) != expected {
        valid.field("owner").rule("owner").push();
    }
}

fn validator() -> Validator {
    let schema =
        Schema::from_yaml("fields: {ids: {items: {type: int, rules: permitted}}}").unwrap();
    let config = Config::new()
        .rule("owns", Owns)
        .unwrap()
        .alias("permitted", "owns")
        .unwrap();
    Validator::with_schema(config.bind(schema))
}

#[tokio::test]
async fn typed_context_is_local_to_a_request() {
    let v = validator();
    let request = v.with_context(Arc::new(Tenant { id: 7 }));
    let data = Record { id: 7, owner: 7 };
    request.validate(&data).await.unwrap();
    request.value(&7, "permitted").await.unwrap();
    assert_eq!(request.context::<Tenant>().unwrap().id, 7);
    assert!(request.context::<String>().is_none());
    assert!(v.context::<Tenant>().is_none());
    assert!(v.validate(&data).await.is_err());
    let other = request.with_context(Arc::new(Tenant { id: 9 }));
    assert!(other.validate(&data).await.is_err());
    request.validate(&data).await.unwrap();
    assert_eq!(request.stats(), v.stats());
}

#[derive(Validate)]
struct Batch {
    #[validate(dive(nested))]
    rows: Vec<Record>,
    #[validate(dive(owns))]
    ids: Vec<i64>,
}

#[tokio::test]
async fn selections_and_children_keep_their_request_across_await() {
    let v = validator().with_context(Arc::new(Tenant { id: 7 }));
    let input = Batch {
        rows: vec![Record { id: 7, owner: 7 }, Record { id: 7, owner: 6 }],
        ids: vec![7, 9],
    };
    let failed = v.validate(&input).await.unwrap_err().into_fields().unwrap();
    let paths = failed
        .iter()
        .map(|f| f.namespace().as_str())
        .collect::<Vec<_>>();
    assert_eq!(paths, ["Batch.rows[1].owner", "Batch.ids[1]"]);
    v.partial(&input, ["rows[0].id", "rows[0].owner", "ids[0]"])
        .await
        .unwrap();
    v.except(&input, ["rows[1].owner", "ids[1]"]).await.unwrap();
    v.filter(&input, |path| !path.as_str().contains("[1]"))
        .await
        .unwrap();
    let e = v.partial(&input, ["rows[1].owner"]).await.unwrap_err();
    assert_eq!(e.fields().unwrap()[0].rule(), "owner");
}

struct Manual(i64);
impl Validate for Manual {
    async fn validate(&self, validator: &Validator) -> Result<(), Error> {
        let tenant = validator.context::<Tenant>().expect("manual validator");
        assert_eq!(tenant.id, self.0);
        validator.value(&self.0, "permitted").await
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_tenants_share_plans_but_never_request_data() {
    let v = validator();
    v.prepare().unwrap();
    let plan = v.compile::<i64>("permitted").unwrap();
    let mut jobs = Vec::new();
    for id in 1..=64 {
        let tenant = Arc::new(Tenant { id });
        let request = v.with_context(Arc::clone(&tenant));
        let bound = plan.with_context(tenant);
        jobs.push(tokio::spawn(async move {
            let obj = json!({"ids":[id,id]});
            let other = json!({"ids":[id+1]});
            for _ in 0..4 {
                request.validate(&Record { id, owner: id }).await.unwrap();
                request.validate(&Manual(id)).await.unwrap();
                request.value(&id, "eq=-1|permitted").await.unwrap();
                request.check_map(&obj).await.unwrap();
                request.check_serde(&obj).await.unwrap();
                bound.check(&id).await.unwrap();
                assert!(bound.check(&(id + 1)).await.unwrap_err().is_failed());
                assert!(request.check_map(&other).await.unwrap_err().is_failed());
                assert!(
                    request
                        .value(&(id + 1), "permitted")
                        .await
                        .unwrap_err()
                        .is_failed()
                );
            }
        }));
    }
    for job in jobs {
        job.await.unwrap();
    }
    let stats = v.stats();
    assert_eq!(stats.schema_misses, 1);
    assert_eq!(stats.schema_hits, 64 * 4 * 3);
    assert!(stats.compiled_hits > 0 && stats.spec_hits > 0);
    assert!(plan.check(&1).await.unwrap_err().is_failed());
}

#[tokio::test]
async fn cached_groups_schema_and_errors_do_not_retain_tenants() {
    let v = validator();
    let tenant = Arc::new(Tenant { id: 7 });
    let weak = Arc::downgrade(&tenant);
    let request = v.with_context(tenant);
    request.prepare().unwrap();
    let plan = request.compile::<i64>("owns").unwrap();
    let failure = request.check_serde(&json!({"ids":[6]})).await.unwrap_err();
    request.validate(&Record { id: 7, owner: 7 }).await.unwrap();
    request.value(&7, "owns").await.unwrap();
    drop(request);
    assert!(weak.upgrade().is_none());
    assert_eq!(failure.fields().unwrap()[0].namespace().as_str(), "ids[0]");
    assert!(plan.check(&7).await.unwrap_err().is_failed());

    let second = Arc::new(Tenant { id: 8 });
    let weak = Arc::downgrade(&second);
    let bound = plan.with_context(second);
    let copy = bound.clone();
    drop(bound);
    copy.check(&8).await.unwrap();
    drop(copy);
    assert!(weak.upgrade().is_none());
    assert!(
        v.check_map(&json!({"ids":[7]}))
            .await
            .unwrap_err()
            .is_failed()
    );
}

#[tokio::test]
async fn cancelling_a_suspended_check_drops_its_state() {
    let v = validator();
    let data = Arc::new(Tenant { id: 4 });
    let weak = Arc::downgrade(&data);
    let request = v.with_context(data);
    let mut future = Box::pin(async move { request.value(&4, "owns").await });
    let mut task = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(future.as_mut().poll(&mut task).is_pending());
    assert!(weak.upgrade().is_some());
    drop(future);
    assert!(weak.upgrade().is_none());
    assert!(v.value(&4, "owns").await.unwrap_err().is_failed());
}

#[tokio::test]
async fn registration_forks_configuration_and_keeps_existing_handles_unchanged() {
    let v = validator();
    v.prepare().unwrap();
    let request = v.with_context(Arc::new(Tenant { id: 11 }));
    let other = request
        .rule("extra", Owns)
        .unwrap()
        .alias("local", "extra")
        .unwrap();
    other.value(&11, "local").await.unwrap();
    other.check_map(&json!({"ids":[11]})).await.unwrap();
    assert!(matches!(
        v.value(&11, "extra").await,
        Err(Error::UnknownRule { .. })
    ));
    assert!(matches!(
        v.value(&11, "local").await,
        Err(Error::UnknownRule { .. })
    ));
    assert_eq!(v.stats().schema_hits, 0);
    assert_eq!(other.stats().schema_misses, 1);
}

#[tokio::test]
async fn uncached_rules_fail_fast_and_missing_or_mistyped_data_fails_closed() {
    let cfg = Config::new()
        .rule("owns", Owns)
        .unwrap()
        .cache(0)
        .fail_fast(true);
    let v = Validator::from(cfg);
    let data = Record { id: 9, owner: 9 };
    let wrong = v.with_context(Arc::new(9_i64));
    let e = wrong.validate(&data).await.unwrap_err();
    assert_eq!(e.fields().unwrap().len(), 1);
    assert_eq!(e.fields().unwrap()[0].rule(), "owns");
    let request = v.with_context(Arc::new(Tenant { id: 9 }));
    request.validate(&data).await.unwrap();
    request.value(&json!(9), "owns").await.unwrap();
    let plan = request.compile::<serde_json::Value>("owns").unwrap();
    plan.with_context(Arc::new(Tenant { id: 9 }))
        .check(&json!(9))
        .await
        .unwrap();
    assert_eq!(v.stats().compiled_hits, 0);
}

struct Label;
impl Rule for Label {
    async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
        let Some(label) = field.context::<String>() else {
            return Ok(false);
        };
        tokio::task::yield_now().await;
        Ok(field.value().string().as_deref() == Some(label.as_str()))
    }
}

#[tokio::test]
async fn map_keys_values_and_nested_schemas_see_the_same_request() {
    let schema = Schema::from_yaml(
        r#"
fields:
  teams:
    items:
      fields:
        owners:
          keys: {rules: label}
          values: {rules: label}
"#,
    )
    .unwrap();
    let config = Config::new().rule("label", Label).unwrap();
    let v = Validator::with_schema(config.bind(schema));
    let data = json!({"teams":[{"owners":{"east":"east"}}]});
    let west = v.with_context(Arc::new("west".to_owned()));
    west.prepare().unwrap();
    let east = v.with_context(Arc::new("east".to_owned()));
    for result in [west.check_serde(&data).await, west.check_map(&data).await] {
        let fields = result.unwrap_err().into_fields().unwrap();
        assert_eq!(fields.len(), 2);
        for field in fields {
            assert_eq!(field.namespace().as_str(), r#"teams[0].owners["east"]"#);
        }
    }
    east.check_serde(&data).await.unwrap();
    east.check_map(&data).await.unwrap();
    assert_eq!(v.stats().schema_misses, 1);
}
