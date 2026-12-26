use halo::validator::prelude::*;
use halo::validator::valid::Valid;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::Relaxed},
};

struct Tick(Arc<AtomicUsize>);

impl Rule for Tick {
    async fn check(&self, _: &Field<'_>) -> Result<bool, Error> {
        self.0.fetch_add(1, Relaxed);
        tokio::task::yield_now().await;
        Ok(false)
    }
}

fn config(enabled: bool) -> (Config, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let config = Config::new()
        .fail_fast(enabled)
        .rule("tick", Tick(calls.clone()))
        .unwrap()
        .alias("twice", "tick,tick")
        .unwrap();
    (config, calls)
}

fn first(result: Result<(), Error>, path: &str, rule: &str) {
    let error = result.unwrap_err();
    let fields = error.fields().unwrap_or_else(|| panic!("{error:?}"));
    assert_eq!(fields.len(), 1, "{fields:?}");
    assert_eq!(fields[0].namespace().as_str(), path);
    assert_eq!(fields[0].struct_namespace().as_str(), path);
    assert_eq!(fields[0].rule(), rule);
}

#[tokio::test]
async fn direct_and_compiled_keep_the_configured_policy() {
    for fast in [false, true] {
        let (config, calls) = config(fast);
        let v = Validator::from(config);
        let group = v.compile::<u32>("twice,tick").unwrap().clone();
        let count = if fast { 1 } else { 3 };
        for result in [v.value(&5u32, "twice,tick").await, group.check(&5).await] {
            let fields = result.unwrap_err().into_fields().unwrap();
            assert_eq!(fields.len(), count);
            assert_eq!(fields[0].rule(), "twice");
            assert_eq!(fields[0].reason(), "tick");
        }
        assert_eq!(calls.load(Relaxed), 2 * count);
    }
    let all = Validator::new()
        .value(&"", "required,min=3")
        .await
        .unwrap_err();
    assert_eq!(all.fields().unwrap().len(), 2);
}

#[tokio::test]
async fn a_failed_alternative_is_not_a_committed_failure() {
    let (config, calls) = config(true);
    let v = Validator::from(config);
    v.value(&"yes", "twice|required").await.unwrap();
    assert_eq!(calls.load(Relaxed), 1);
    first(
        v.value(&"", "twice|required,tick").await,
        "$value",
        "twice|required",
    );
    assert_eq!(calls.load(Relaxed), 2);
    v.value(&"", "omitempty,twice").await.unwrap();
    assert_eq!(calls.load(Relaxed), 2);
    assert!(matches!(
        v.value(&"", "tick,missing_rule").await,
        Err(Error::UnknownRule { .. })
    ));
    assert_eq!(calls.load(Relaxed), 2);
}

#[derive(Validate)]
struct Child {
    #[validate(alias = "twice")]
    name: String,
    #[validate(tick)]
    extra: String,
}

#[derive(Validate)]
struct Batch {
    #[validate(dive(nested))]
    rows: Vec<Child>,
    #[validate(tick)]
    after: String,
}

#[tokio::test]
async fn nested_failures_rebase_once_and_stop_outer_traversal() {
    let (config, calls) = config(true);
    let v = Validator::from(config);
    let batch = Batch {
        rows: (0..4)
            .map(|_| Child {
                name: String::new(),
                extra: String::new(),
            })
            .collect(),
        after: String::new(),
    };
    first(v.validate(&batch).await, "Batch.rows[0].name", "twice");
    first(
        v.partial(&batch, ["rows[2].name", "after"]).await,
        "Batch.rows[2].name",
        "twice",
    );
    first(
        v.except(&batch, ["rows[0]", "after"]).await,
        "Batch.rows[1].name",
        "twice",
    );
    first(
        v.filter(&batch, |p| p.as_str() != "rows[0]").await,
        "Batch.rows[1].name",
        "twice",
    );
    assert_eq!(calls.load(Relaxed), 4);
    assert!(matches!(
        v.partial(&batch, ["rows[99].name"]).await,
        Err(Error::UnknownField { .. })
    ));
}

#[tokio::test]
async fn required_option_and_map_keys_stop_before_values() {
    #[derive(Validate)]
    struct Data {
        #[validate(required, nested)]
        info: Option<Child>,
        #[validate(dive(keys(required), values(tick)))]
        attrs: BTreeMap<String, String>,
        #[validate(tick)]
        after: String,
    }
    let (config, calls) = config(true);
    let v = Validator::from(config);
    let data = Data {
        info: None,
        attrs: BTreeMap::from([(String::new(), "value".into())]),
        after: String::new(),
    };
    first(v.validate(&data).await, "Data.info", "required");
    first(
        v.except(&data, ["info"]).await,
        r#"Data.attrs[""]"#,
        "required",
    );
    assert_eq!(calls.load(Relaxed), 0);
}

#[derive(Validate)]
#[validate(check = "pair", check = "later")]
struct Pair {
    #[validate(required)]
    left: String,
    right: String,
    calls: AtomicUsize,
}
async fn pair(value: &Pair, valid: &mut Valid<'_>) {
    value.calls.fetch_add(1, Relaxed);
    valid.field("left").rule("first").push();
    if value.right.is_empty() {
        valid.field("right").rule("second").push();
    }
}
async fn later(value: &Pair, _: &mut Valid<'_>) {
    value.calls.fetch_add(1, Relaxed);
}

#[tokio::test]
async fn struct_callbacks_stop_after_the_first_selected_error() {
    let v = Validator::from(Config::new().fail_fast(true));
    let mut pair = Pair {
        left: String::new(),
        right: String::new(),
        calls: AtomicUsize::new(0),
    };
    first(v.validate(&pair).await, "Pair.left", "required");
    assert_eq!(pair.calls.load(Relaxed), 0);
    pair.left = "ok".into();
    first(v.validate(&pair).await, "Pair.left", "first");
    first(v.partial(&pair, ["right"]).await, "Pair.right", "second");
    assert_eq!(pair.calls.load(Relaxed), 2);
}

#[tokio::test]
async fn schema_stops_on_type_item_rule_and_missing_field_errors() {
    let (config, calls) = config(true);
    let schema = Schema::from_yaml(
        r#"
fields:
  rows:
    type: array
    rules: [required]
    fields:
      name: {type: string, rules: [twice]}
  tail: {rules: [tick]}
"#,
    )
    .unwrap();
    let v = Validator::with_schema(config.bind(schema));
    for (rows, path, rule, n) in [
        (json!(null), "rows", "required", 0),
        (json!(true), "rows", "type", 0),
        (json!([1,{"name":"x"}]), "rows[0]", "type", 0),
        (json!([{"name":2}]), "rows[0].name", "type", 0),
        (
            json!([{"name":"x"},{"name":"y"}]),
            "rows[0].name",
            "twice",
            1,
        ),
    ] {
        let data = json!({"rows":rows,"tail":"value"});
        calls.store(0, Relaxed);
        first(v.check_map(&data).await, path, rule);
        first(v.check_serde(&data).await, path, rule);
        assert_eq!(calls.load(Relaxed), n * 2);
    }
}

#[tokio::test]
async fn failed_projection_stops_before_dive() {
    #[derive(Validate)]
    struct Member {
        #[validate(tick)]
        id: u32,
    }
    #[derive(Validate)]
    struct Team {
        #[validate(unique = "id", dive(nested))]
        members: Vec<Member>,
    }
    let (config, calls) = config(true);
    let v = Validator::from(config);
    first(
        v.validate(&Team {
            members: vec![Member { id: 1 }, Member { id: 1 }],
        })
        .await,
        "Team.members",
        "unique",
    );
    assert_eq!(calls.load(Relaxed), 0);
}

#[tokio::test]
async fn unselected_callback_errors_do_not_stop_later_callbacks() {
    let v = Validator::from(Config::new().fail_fast(true));
    let pair = Pair {
        left: "ok".into(),
        right: "ok".into(),
        calls: AtomicUsize::new(0),
    };
    v.partial(&pair, ["right"]).await.unwrap();
    assert_eq!(pair.calls.load(Relaxed), 2);
}

#[tokio::test]
async fn nested_collection_paths_are_stable_across_await_and_iteration() {
    struct Observe;
    impl Rule for Observe {
        async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
            let path = field.namespace().as_str();
            tokio::task::yield_now().await;
            assert_eq!(path, field.struct_namespace().as_str());
            assert_eq!(field.field(), field.struct_field());
            assert_eq!(path, format!("Grid.{}", field.field()));
            Ok(false)
        }
    }
    #[derive(Validate)]
    struct Grid {
        #[validate(dive(dive(keys(required), values(dive(observe)))))]
        rows: Vec<BTreeMap<String, Vec<String>>>,
    }
    let keys = ["a.b[0]", "中\n\"\\", "z"];
    let grid = Grid {
        rows: keys
            .iter()
            .map(|k| BTreeMap::from([(k.to_string(), vec![String::new(); 2])]))
            .collect(),
    };
    let v = Validator::new().rule("observe", Observe).unwrap();
    let fields = v.validate(&grid).await.unwrap_err().into_fields().unwrap();
    assert_eq!(fields.len(), 6);
    for (n, e) in fields.iter().enumerate() {
        let key = serde_json::to_string(&keys[n / 2]).unwrap();
        let relative = format!("rows[{}][{key}][{}]", n / 2, n % 2);
        assert_eq!(e.field(), relative);
        assert_eq!(e.namespace().as_str(), format!("Grid.{relative}"));
        first(
            v.partial(&grid, [relative]).await,
            e.namespace().as_str(),
            "observe",
        );
    }
}

#[tokio::test]
async fn manual_validation_batches_are_limited_at_the_public_boundary() {
    struct Manual;
    impl Validate for Manual {
        async fn validate(&self, _: &Validator) -> Result<(), Error> {
            Validator::new().value(&"", "required,min=3").await
        }
    }
    let v = Validator::from(Config::default().fail_fast(true));
    first(v.validate(&Manual).await, "$value", "required");
}

#[tokio::test]
async fn alias_candidates_preserve_nested_failures_stops_and_call_order() {
    for fast in [true, false] {
        let (config, calls) = config(fast);
        let v = Validator::from(config)
            .alias("maybe", "tick,omitempty,tick")
            .unwrap()
            .alias("either", "maybe|twice")
            .unwrap()
            .alias("outer", "either|eq=ok")
            .unwrap();
        v.value(&"ok", "outer|required").await.unwrap();
        assert_eq!(calls.swap(0, Relaxed), if fast { 2 } else { 4 });
        let err = v.value(&"", "outer").await.unwrap_err();
        let fields = err.fields().unwrap();
        assert_eq!(fields.len(), 1);
        assert_eq!(
            (fields[0].rule(), fields[0].reason()),
            ("outer", "either|eq")
        );
        assert_eq!(calls.load(Relaxed), if fast { 2 } else { 3 });
    }
}

#[tokio::test]
async fn alias_candidate_propagates_execution_errors_after_a_rejection() {
    struct Broken;
    impl Rule for Broken {
        async fn check(&self, _: &Field<'_>) -> Result<bool, Error> {
            tokio::task::yield_now().await;
            Err(Error::InvalidData {
                reason: "lookup".into(),
            })
        }
    }
    for fast in [false, true] {
        let v = Validator::from(Config::new().fail_fast(fast))
            .rule("broken", Broken)
            .unwrap()
            .alias("candidate", "min=100,broken")
            .unwrap();
        let result = v.value(&"ok", "candidate|required").await;
        if fast {
            result.unwrap();
        } else {
            assert!(matches!(result, Err(Error::InvalidData { reason }) if reason == "lookup"));
        }
    }
}
