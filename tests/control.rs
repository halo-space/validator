use halo::validator::prelude::*;
use serde_json::json;

#[tokio::test]
async fn omit_empty_stops_at_the_current_schema_field() {
    for rules in ["omitempty,required", "optional", "required|optional"] {
        let schema = Schema::from_json(
            json!({"fields":{
                "profile":{"rules":rules, "fields":{"name":{"rules":"required"}}},
                "tail":{"rules":"required"}
            }})
            .to_string(),
        )
        .unwrap();
        let v = Validator::with_schema(schema)
            .alias("optional", "omitempty,required")
            .unwrap();
        v.check_map(&json!({"profile":{}, "tail":"ok"}))
            .await
            .unwrap();
        for (profile, expected) in [(json!({}), "tail"), (json!({"name":""}), "profile.name")] {
            let error = v
                .check_serde(&json!({"profile":profile}))
                .await
                .unwrap_err();
            assert_eq!(error.fields().unwrap()[0].namespace().as_str(), expected);
        }
        let error = v
            .check_map(&json!({"profile":false, "tail":"ok"}))
            .await
            .unwrap_err();
        assert_eq!(error.fields().unwrap()[0].rule(), "type");
    }
}

#[tokio::test]
async fn skip_unless_controls_the_remaining_derive_rules_and_dive() {
    #[derive(Validate)]
    struct Record {
        status: String,
        enabled: bool,
        #[validate(skip_unless(status = "live", enabled = true), min = 3)]
        title: String,
        #[validate(skip_unless(status = "live"), dive(required))]
        tags: Vec<String>,
        #[validate(required_if(status = "live"), min = 3)]
        summary: String,
    }

    let mut record = Record {
        status: "draft".into(),
        enabled: true,
        title: "x".into(),
        tags: vec![String::new()],
        summary: "x".into(),
    };
    let v = Validator::new();
    let error = v.validate(&record).await.unwrap_err();
    let fields = error.fields().unwrap();
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].namespace().as_str(), "Record.summary");
    assert_eq!(fields[0].rule(), "min");

    record.status = "live".into();
    record.enabled = false;
    record.summary = "valid".into();
    let error = v.validate(&record).await.unwrap_err();
    let fields = error.fields().unwrap();
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].namespace().as_str(), "Record.tags[0]");

    record.tags[0] = "tag".into();
    record.enabled = true;
    record.title.clear();
    let error = v.validate(&record).await.unwrap_err();
    let fields = error.fields().unwrap();
    assert_eq!(
        fields.iter().map(|f| f.rule()).collect::<Vec<_>>(),
        ["skip_unless", "min"]
    );
}

#[tokio::test]
async fn skip_unless_preserves_earlier_errors_and_siblings() {
    #[derive(Validate)]
    struct Record {
        enabled: bool,
        #[validate(max = 1, skip_unless(enabled = true), min = 5)]
        title: String,
        #[validate(required)]
        tail: String,
    }
    let error = Validator::new()
        .validate(&Record {
            enabled: false,
            title: "abc".into(),
            tail: String::new(),
        })
        .await
        .unwrap_err();
    let fields = error.fields().unwrap();
    assert_eq!(
        fields.iter().map(|f| f.rule()).collect::<Vec<_>>(),
        ["max", "required"]
    );
    assert_eq!(fields[1].namespace().as_str(), "Record.tail");
}

#[tokio::test]
async fn skip_unless_controls_schema_array_descent_and_alternatives() {
    for rules in [
        "skip_unless(enabled=true),min=2",
        "guard",
        "guard|required,min=2",
        "skip_unless(enabled=true)|required,min=2",
    ] {
        let schema = Schema::from_json(
            json!({"fields":{
                "enabled":{"type":"boolean"},
                "rows":{"type":"array","rules":rules,"fields":{"id":{"rules":"required"}}},
                "tail":{"rules":"required"}
            }})
            .to_string(),
        )
        .unwrap();
        for fast in [false, true] {
            let config = Config::new()
                .fail_fast(fast)
                .alias("guard", "skip_unless(enabled=true),min=2")
                .unwrap();
            let v = Validator::with_schema(config.bind(schema.clone()));
            v.check_map(&json!({"enabled":false, "rows":[{}], "tail":true}))
                .await
                .unwrap();
            let error = v
                .check_serde(&json!({"enabled":false, "rows":[{}]}))
                .await
                .unwrap_err();
            let fields = error.fields().unwrap();
            assert_eq!(fields.len(), 1);
            assert_eq!(fields[0].namespace().as_str(), "tail");
            let error = v
                .check_map(&json!({"enabled":true, "rows":[{},{}], "tail":true}))
                .await
                .unwrap_err();
            let fields = error.fields().unwrap();
            assert_eq!(fields.len(), if fast { 1 } else { 2 });
            assert_eq!(fields[0].namespace().as_str(), "rows[0].id");
        }
    }
}

#[tokio::test]
async fn skip_unless_checks_missing_values_and_boolean_presence() {
    let schema = Schema::from_yaml(
        r#"
fields:
  enabled: {type: boolean}
  value:
    type: boolean
    rules: [{skip_unless: {enabled: true}}, required]
"#,
    )
    .unwrap();
    let v = Validator::with_schema(schema);
    v.check_map(&json!({"enabled":true,"value":false}))
        .await
        .unwrap();
    for input in [json!({}), json!({"value":null})] {
        v.check_map(&input).await.unwrap();
        let mut input = input;
        input["enabled"] = json!(true);
        let error = v.check_map(&input).await.unwrap_err();
        assert_eq!(error.fields().unwrap()[0].rule(), "skip_unless");
    }
}

#[tokio::test]
async fn skip_unless_cannot_suppress_preflight_errors() {
    for rules in [
        "skip_unless(enabled=invalid)",
        "skip_unless(enabled=true),range(min=5,max=2)",
    ] {
        let schema = Schema::from_json(
            json!({"fields":{
                "enabled":{"type":"boolean"},
                "value":{"type":"int","rules":rules}
            }})
            .to_string(),
        )
        .unwrap();
        let v = Validator::with_schema(schema);
        assert!(matches!(
            v.prepare(),
            Err(Error::InvalidRuleExpression { .. })
        ));
    }
}
