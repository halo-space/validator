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

#[tokio::test]
async fn optional_json_null_has_the_same_presence_across_inputs() {
    #[derive(Serialize, Validate)]
    struct Input {
        #[validate(required)]
        a: Option<serde_json::Value>,
        #[validate(required_if(a = "null"))]
        b: String,
    }

    let schema = Schema::from_json(
        r#"{"fields":{"a":{"rules":"required"},"b":{"rules":"required_if(a=null)"}}}"#,
    )
    .unwrap();
    let v = Validator::with_schema(schema);
    let plan = v.compile::<Option<serde_json::Value>>("required").unwrap();
    for a in [
        None,
        Some(json!(null)),
        Some(json!(false)),
        Some(json!(true)),
    ] {
        let missing = a.as_ref().is_none_or(serde_json::Value::is_null);
        let input = Input {
            a,
            b: String::new(),
        };
        let expected = if missing {
            vec!["required", "required_if"]
        } else {
            vec![]
        };
        assert_eq!(rules(v.validate(&input).await), expected);
        assert_eq!(rules(v.check_map(&json!(input)).await), expected);
        assert_eq!(rules(v.check_serde(&input).await), expected);
        let required = rules(plan.check(&input.a).await);
        let condition = rules(v.partial(&input, ["b"]).await);
        if missing {
            assert_eq!(required, ["required"]);
            assert_eq!(condition, ["required_if"]);
        } else {
            assert!(required.is_empty() && condition.is_empty());
        }
    }
}

#[tokio::test]
async fn optional_presence_and_unique_distinguish_null_from_present_defaults() {
    let v = Validator::new();
    let null = Some(json!(null));
    let pair = vec![None, null.clone()];
    assert_eq!(rules(v.value(&pair, "unique").await), ["unique"]);
    assert_eq!(
        rules(v.value(&[null.clone(), null.clone()], "unique").await),
        ["unique"]
    );
    v.value(&null, "min=1").await.unwrap();
    v.value(&[null, Some(json!(false))], "unique")
        .await
        .unwrap();
    assert_eq!(
        rules(v.value(&Some(None::<u8>), "required").await),
        ["required"]
    );
    v.value(&Some(Some(false)), "required").await.unwrap();
    v.value(&Some(0_u32), "required").await.unwrap();
    v.value(&Some(""), "required").await.unwrap();
    v.value(&Some(Vec::<i32>::new()), "required").await.unwrap();
}

#[tokio::test]
async fn fieldexcludes_distinguishes_absence_from_unsupported_values() {
    #[derive(Serialize, Validate)]
    struct Row {
        #[validate(fieldexcludes = "needle")]
        text: serde_json::Value,
        needle: Option<serde_json::Value>,
    }
    let v = Validator::with_schema(
        Schema::from_json(r#"{"fields":{"text":{"rules":"fieldexcludes=needle"},"needle":{}}}"#)
            .unwrap(),
    );
    v.prepare().unwrap();
    for (text, needle, pass) in [
        (json!("123"), None, true),
        (json!("123"), Some(json!(null)), true),
        (json!("123"), Some(json!("4")), true),
        (json!("123"), Some(json!("2")), false),
        (json!("123"), Some(json!(2)), false),
        (json!(123), Some(json!("2")), false),
        (json!(123), None, false),
        (json!("123"), Some(json!(false)), false),
        (json!("123"), Some(json!([])), false),
        (json!(null), Some(json!("2")), true),
    ] {
        let input = Row { text, needle };
        let expected = if pass { vec![] } else { vec!["fieldexcludes"] };
        assert_eq!(rules(v.validate(&input).await), expected);
        assert_eq!(rules(v.check_map(&json!(input)).await), expected);
        assert_eq!(rules(v.check_serde(&input).await), expected);
    }
}

#[tokio::test]
async fn fieldexcludes_rejects_non_text_on_either_side_of_a_typed_rule() {
    #[derive(Serialize, Validate)]
    struct Row {
        #[validate(fieldexcludes = "b")]
        a: String,
        #[validate(fieldexcludes = "a")]
        b: i32,
    }
    let input = Row {
        a: "1".into(),
        b: 1,
    };
    let schema = Schema::from_json(
        r#"{"fields":{
        "a":{"type":"string","rules":"fieldexcludes=b"},
        "b":{"type":"int","rules":"fieldexcludes=a"}
    }}"#,
    )
    .unwrap();
    let v = Validator::with_schema(schema);
    for result in [
        v.validate(&input).await,
        v.check_map(&json!(input)).await,
        v.check_serde(&input).await,
    ] {
        let fields = result.unwrap_err().into_fields().unwrap();
        assert_eq!(fields.len(), 2);
        for (field, name) in fields.iter().zip(["a", "b"]) {
            assert_eq!(field.field(), name);
            assert_eq!(field.rule(), "fieldexcludes");
        }
    }
}

#[tokio::test]
async fn invalid_json_dependencies_are_checked_on_every_selected_request() {
    #[derive(Validate)]
    struct Invoice {
        amount: serde_json::Value,
        #[validate(required)]
        label: String,
        #[validate(required_without("amount"))]
        reason: String,
        #[validate(required_with("label", "amount"))]
        extra: String,
        #[validate(ne_field = "amount")]
        other: i64,
        #[validate(omitempty, required_without("amount"))]
        optional: String,
        #[validate(required_if(amount = 1))]
        note: String,
    }
    let v = Validator::new();
    let mut row = Invoice {
        amount: json!(1),
        label: "ok".into(),
        reason: String::new(),
        extra: "ok".into(),
        other: 2,
        optional: String::new(),
        note: "ok".into(),
    };
    v.validate(&row).await.unwrap();
    for raw in ["1e400", "340282366920938463463374607431768211456"] {
        row.amount = serde_json::from_str(raw).unwrap();
        assert!(matches!(
            v.validate(&row).await,
            Err(Error::InvalidData { .. })
        ));
        for name in ["reason", "extra", "other", "optional", "note"] {
            let result = v.partial(&row, [name]).await;
            assert!(
                matches!(result, Err(Error::InvalidData { .. })),
                "{name}: {result:?}"
            );
        }
        v.partial(&row, ["label"]).await.unwrap();
    }
    row.amount = json!(1);
    v.validate(&row).await.unwrap();
}

#[tokio::test]
async fn rune_rules_require_one_unicode_scalar_during_preflight() {
    #[derive(Validate)]
    struct Input {
        #[validate(omitempty, containsrune(value = "ab"))]
        text: String,
    }
    let v = Validator::new();
    assert!(matches!(
        v.validate(&Input {
            text: String::new()
        })
        .await,
        Err(Error::InvalidRuleExpression { .. })
    ));
    for name in ["containsrune", "excludesrune"] {
        for arg in ["", "ab", "好啊", "e\u{301}", "👩‍💻"] {
            let expr = format!("{name}='{arg}'");
            assert!(
                matches!(
                    v.compile::<String>(&expr),
                    Err(Error::InvalidRuleExpression { .. })
                ),
                "{expr}"
            );
            let alias = Validator::new().alias("symbol", &expr).unwrap();
            assert!(matches!(
                alias.value(&"", "omitempty,required|symbol").await,
                Err(Error::InvalidRuleExpression { .. })
            ));
            let schema = Schema::from_json(
                json!({"fields":{"text":{"type":"string", "rules":expr}}}).to_string(),
            )
            .unwrap();
            assert!(matches!(
                Validator::with_schema(schema).prepare(),
                Err(Error::InvalidRuleExpression { .. })
            ));
        }
    }
    for ch in ["好", "🎯", "é", "\u{301}"] {
        v.value(&ch, format!("containsrune='{ch}'")).await.unwrap();
        v.value(&"abc", format!("excludesrune='{ch}'"))
            .await
            .unwrap();
    }
    v.value(&"a", "containsany=ab,excludesall=cd")
        .await
        .unwrap();
}

#[tokio::test]
async fn nested_dependencies_and_extensions_validate_before_shortcuts() {
    struct Accept;
    impl Rule for Accept {
        fn signature(&self) -> Signature {
            Signature::field("compare")
        }
        async fn check(&self, _: &Field<'_>) -> Result<bool, Error> {
            Ok(true)
        }
    }
    struct Meta {
        amount: Option<serde_json::Value>,
    }
    #[derive(Validate)]
    struct Row {
        meta: Option<Meta>,
        #[validate(ne_field = "meta.amount")]
        other: i64,
        #[validate(field(name = "accept", target = "meta.amount"))]
        name: String,
    }
    for fast in [false, true] {
        let v = Validator::from(Config::new().fail_fast(fast))
            .rule("accept", Accept)
            .unwrap();
        let mut row = Row {
            meta: None,
            other: 7,
            name: String::new(),
        };
        v.partial(&row, ["name"]).await.unwrap();
        row.meta = Some(Meta {
            amount: Some(json!(2)),
        });
        v.validate(&row).await.unwrap();
        row.meta = Some(Meta {
            amount: Some(serde_json::from_str("1e400").unwrap()),
        });
        for field in ["other", "name"] {
            assert!(matches!(
                v.partial(&row, [field]).await,
                Err(Error::InvalidData { .. })
            ));
        }
        let schema = Schema::from_json(
            json!({"fields":{
                "a":{"type":"string", "rules":"omitempty,required|policy,required"},
                "z":{}
            }})
            .to_string(),
        )
        .unwrap();
        let bound = Validator::with_schema(Config::new().fail_fast(fast).bind(schema))
            .alias("policy", "required_without=z")
            .unwrap();
        bound.prepare().unwrap();
        let data = serde_json::from_str(r#"{"a":"","z":1e400}"#).unwrap();
        assert!(matches!(
            bound.check_map(&data).await,
            Err(Error::InvalidData { .. })
        ));
        assert!(matches!(
            bound.check_serde(&data).await,
            Err(Error::InvalidData { .. })
        ));
    }
}
