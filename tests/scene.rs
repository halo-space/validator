use halo::validator::prelude::*;
use std::{collections::BTreeMap, sync::Arc};

#[derive(Validate)]
struct User {
    #[serde(rename = "loginName")]
    #[validate(required)]
    login_name: String,
    #[validate(required)]
    password: String,
    #[validate(dive(required))]
    roles: Vec<String>,
    #[validate(dive(keys(required), values(required)))]
    labels: BTreeMap<String, String>,
}

fn empty() -> User {
    User {
        login_name: String::new(),
        password: String::new(),
        roles: vec!["".into(), "".into()],
        labels: BTreeMap::from([("a.b".into(), String::new())]),
    }
}

#[tokio::test]
async fn named_paths_match_partial_and_own_the_configuration() {
    let user = empty();
    let paths = ["roles[1]", "login_name", r#"labels["a.b"]"#, "roles[1]"];
    let config = Config::new()
        .scene("edit", paths.map(String::from))
        .unwrap()
        .scene("login", ["login_name", "password"])
        .unwrap();
    let v = Validator::from(config);
    let errors = v
        .scene(&user, "edit")
        .await
        .unwrap_err()
        .into_fields()
        .unwrap();
    assert_eq!(
        errors,
        v.partial(&user, paths)
            .await
            .unwrap_err()
            .into_fields()
            .unwrap()
    );
    assert_eq!(errors.len(), 3);
    assert_eq!(errors[0].field(), "loginName");
    assert_eq!(errors[0].struct_field(), "login_name");
    assert_eq!(
        v.scene(&user, "login")
            .await
            .unwrap_err()
            .into_fields()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        v.validate(&user)
            .await
            .unwrap_err()
            .into_fields()
            .unwrap()
            .len(),
        5
    );
}

#[tokio::test]
async fn scenes_reject_bad_config_and_never_fall_back_to_all_fields() {
    for name in ["", "bad name", "login!"] {
        assert!(matches!(
            Config::new().scene(name, ["password"]),
            Err(Error::InvalidSchema { .. })
        ));
    }
    for paths in [vec![], vec![""], vec!["login_name", "   "]] {
        assert!(matches!(
            Config::new().scene("edit", paths),
            Err(Error::InvalidSchema { .. })
        ));
    }
    let config = Config::new().scene("edit", ["password"]).unwrap();
    assert!(
        matches!(config.scene("edit",["login_name"]),Err(Error::DuplicateName { name }) if name=="edit")
    );
    let v = Validator::from(Config::new().scene("required", ["loginName"]).unwrap());
    assert!(
        matches!(v.scene(&empty(),"missing").await,Err(Error::InvalidSchema{reason}) if reason.contains("missing"))
    );
    assert!(
        matches!(v.scene(&empty(),"required").await,Err(Error::UnknownField{field}) if field=="loginName")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn scenes_share_paths_but_never_match_state() {
    let v = Validator::from(Config::new().scene("roles", ["roles[1]"]).unwrap());
    let mut tasks = vec![];
    for i in 0..16 {
        let v = v.with_context(Arc::new(i));
        tasks.push(tokio::spawn(async move {
            let mut item=empty();
            item.roles[1]="admin".into();
            if i%2==0 {
                v.scene(&item,"roles").await.unwrap();
            }
            item.roles.clear();
            assert!(matches!(v.scene(&item,"roles").await,Err(Error::UnknownField{field}) if field=="roles[1]"));
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }
    let fork = v
        .with_context(Arc::new(1))
        .alias("role", "required")
        .unwrap();
    assert!(matches!(
        fork.scene(&empty(), "roles").await,
        Err(Error::Failed(_))
    ));
}

#[tokio::test]
async fn nested_enum_selection_keeps_fast_failure_and_callback_context() {
    #[derive(Validate)]
    #[validate(check = "check")]
    struct Pair {
        first: String,
        second: String,
    }
    async fn check(pair: &Pair, valid: &mut halo::validator::valid::Valid<'_>) {
        assert_eq!(valid.context::<u32>(), Some(&42));
        if pair.first == pair.second {
            valid.field("first").rule("different").push();
            valid.field("second").rule("different").push();
        }
    }
    #[derive(Validate)]
    enum Request {
        Edit {
            #[validate(nested)]
            pair: Pair,
        },
    }
    let req = Request::Edit {
        pair: Pair {
            first: String::new(),
            second: String::new(),
        },
    };
    let v = Validator::from(
        Config::new()
            .fail_fast(true)
            .scene("one", ["Edit.pair.second"])
            .unwrap()
            .scene("both", ["Edit.pair"])
            .unwrap(),
    )
    .with_context(Arc::new(42u32));
    for (name, field) in [("one", "second"), ("both", "first")] {
        let errors = v
            .scene(&req, name)
            .await
            .unwrap_err()
            .into_fields()
            .unwrap();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].struct_field(), field);
    }
}

#[cfg(all(feature = "format", feature = "network"))]
#[tokio::test]
async fn scene_rules_and_schema_share_codes_and_localization() {
    use halo::validator::i18n;
    #[derive(Validate, serde::Serialize)]
    struct Job {
        #[validate(uuid7)]
        id: String,
        #[validate(dive(duration))]
        delays: Vec<String>,
    }
    let config = Config::new()
        .scene("schedule", ["delays"])
        .unwrap()
        .alias("identifier", "uuid7")
        .unwrap();
    let schema=Schema::from_yaml("fields:\n  id: {type: string, rules: identifier}\n  delays:\n    type: array\n    items: {type: string, rules: duration}").unwrap();
    let v = Validator::with_schema(config.bind(schema));
    v.prepare().unwrap();
    let mut job = Job {
        id: "017f22e2-79b0-7cc3-98c4-dc0c0c07398f".into(),
        delays: vec!["1h30m".into(), "1.5s".into()],
    };
    v.validate(&job).await.unwrap();
    v.check_serde(&job).await.unwrap();
    job.id.clear();
    job.delays[1] = "9223372036854775808ns".into();
    let errors = v
        .scene(&job, "schedule")
        .await
        .unwrap_err()
        .into_fields()
        .unwrap();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code(), "duration");
    // Derive visits declaration order. Schema visits field names in sorted order.
    for (result, id, delay) in [
        (v.validate(&job).await, 0, 1),
        (v.check_serde(&job).await, 1, 0),
        (v.check_map(&serde_json::json!(job)).await, 1, 0),
    ] {
        let errors = result.unwrap_err().into_fields().unwrap();
        assert_eq!(errors.len(), 2);
        assert_eq!(errors[id].code(), "uuid7");
        assert_eq!(errors[delay].code(), "duration");
        assert!(errors[delay].namespace().as_str().ends_with("delays[1]"));
        let en = i18n::en().render(&errors);
        let zh = i18n::zh_cn().render(&errors);
        assert!(en[id].text.contains("UUID v7") && zh[id].text.contains("UUID v7"));
        assert!(en[delay].text.contains("duration") && zh[delay].text.contains("时长"));
    }
}

#[test]
fn duration_and_uuid7_follow_their_feature_groups() {
    let v = Validator::new();
    for (key, enabled) in [
        ("duration", cfg!(feature = "format")),
        ("uuid7", cfg!(feature = "network")),
    ] {
        let result = v.compile::<String>(key);
        if enabled {
            result.unwrap();
        } else {
            assert!(matches!(result,Err(Error::UnknownRule{name}) if name==key));
        }
    }
}
