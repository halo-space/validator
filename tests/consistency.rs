use halo::validator::prelude::*;
use serde::Serialize;
use serde_json::json;

#[derive(Serialize, Validate)]
struct Settings {
    #[validate(alias = "policy")]
    enabled: bool,
}

#[derive(Serialize, Validate)]
struct Related {
    enabled: bool,
    #[validate(required_with("enabled"))]
    detail: String,
    #[validate(excluded_with("enabled"))]
    extra: String,
}

fn rules(result: Result<(), Error>) -> Vec<String> {
    match result {
        Ok(()) => Vec::new(),
        Err(Error::Failed(fields)) => fields.iter().map(|f| f.reason().to_owned()).collect(),
        Err(error) => panic!("unexpected configuration error: {error}"),
    }
}

#[tokio::test]
async fn boolean_presence_and_defaults_match_across_entries() {
    for (expression, yaml, expected) in [
        ("required", "required", [true, true]),
        ("isdefault", "isdefault", [true, false]),
        ("omitempty,isdefault", "omitempty,isdefault", [true, false]),
        (
            "omitempty,eq(value=true)",
            "omitempty,{eq: true}",
            [true, true],
        ),
    ] {
        let v = Validator::new().alias("policy", expression).unwrap();
        let schema = Schema::from_yaml(format!(
            "fields:\n  enabled:\n    type: boolean\n    rules: [{yaml}]"
        ))
        .unwrap();
        let bound = Validator::with_schema(schema);
        for (enabled, ok) in [false, true].into_iter().zip(expected) {
            let value = Settings { enabled };
            let failures = if ok { vec![] } else { vec!["isdefault"] };
            assert_eq!(rules(v.validate(&value).await), failures);
            assert_eq!(rules(v.value(&enabled, expression).await), failures);
            assert_eq!(rules(v.value(&json!(enabled), expression).await), failures);
            assert_eq!(
                rules(bound.check_map(&json!({ "enabled": enabled })).await),
                failures
            );
            assert_eq!(rules(bound.check_serde(&value).await), failures);
        }
        for data in [json!({}), json!({ "enabled": null })] {
            let expected = if expression == "required" {
                vec!["required"]
            } else {
                vec![]
            };
            assert_eq!(rules(bound.check_map(&data).await), expected);
            assert_eq!(rules(bound.check_serde(&data).await), expected);
        }
    }
}

#[tokio::test]
async fn boolean_presence_drives_cross_field_rules() {
    let schema = Schema::from_yaml(
        r#"
fields:
  enabled: {type: boolean}
  detail: {type: string, rules: [{required_with: [enabled]}]}
  extra: {type: string, rules: [{excluded_with: [enabled]}]}
"#,
    )
    .unwrap();
    let v = Validator::with_schema(schema);
    for enabled in [false, true] {
        let data = Related {
            enabled,
            detail: String::new(),
            extra: "present".into(),
        };
        let expected = ["required_with", "excluded_with"];
        assert_eq!(rules(v.validate(&data).await), expected);
        assert_eq!(rules(v.check_map(&json!(data)).await), expected);
        assert_eq!(rules(v.check_serde(&data).await), expected);
    }
}

#[tokio::test]
async fn an_early_rule_error_does_not_invalidate_unvisited_paths() {
    #[derive(Validate)]
    struct Data {
        #[validate(alias = "missing_rule")]
        a: String,
        #[validate(required)]
        b: String,
    }
    let v = Validator::new();
    let data = Data {
        a: String::new(),
        b: String::new(),
    };
    for result in [
        v.partial(&data, ["a", "b"]).await,
        v.except(&data, ["b"]).await,
    ] {
        assert!(matches!(result, Err(Error::UnknownRule { name }) if name == "missing_rule"));
    }
    assert!(
        matches!(v.partial(&data, ["b", "missing"]).await, Err(Error::UnknownField { field }) if field == "missing")
    );
}

struct Business;

impl Provider for Business {
    fn register(&self, config: Config) -> Result<Config, Error> {
        config.alias("present", "required")
    }
}

#[tokio::test]
async fn bound_schema_uses_provider_and_cache_policy() {
    let schema =
        Schema::from_yaml("fields:\n  enabled: {type: boolean, rules: [present]}").unwrap();
    for (capacity, hits, misses) in [(0, 0, 2), (1, 1, 1)] {
        let config = Config::default()
            .provider(Business)
            .unwrap()
            .cache(0)
            .schema_cache(capacity);
        let v = Validator::with_schema(config.bind(schema.clone()));
        v.check_map(&json!({ "enabled": false })).await.unwrap();
        v.check_serde(&Settings { enabled: true }).await.unwrap();
        assert_eq!(v.stats().schema_hits, hits);
        assert_eq!(v.stats().schema_misses, misses);
        for _ in 0..2 {
            v.value(&true, "present").await.unwrap();
        }
        assert_eq!(v.stats().compiled_hits, 0);
    }
}

#[tokio::test]
async fn hits_protect_hot_rules_from_eviction() {
    let v = Validator::from(Config::default().cache(2));
    for expr in [
        "required",
        "length(min=1)",
        "required",
        "length(min=2)",
        "required",
    ] {
        v.value(&"hello", expr).await.unwrap();
    }
    let stats = v.stats();
    assert_eq!((stats.compiled_hits, stats.compiled_misses), (2, 3));
}
