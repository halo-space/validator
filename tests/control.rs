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

#[tokio::test]
async fn unsupported_conditions_are_rejected_before_short_circuiting() {
    use std::{net::IpAddr, time::SystemTime};

    #[derive(Validate)]
    struct Row {
        ip: IpAddr,
        time: Option<SystemTime>,
        enabled: bool,
        #[validate(required_if(ip = "127.0.0.1"))]
        a: String,
        #[validate(omitempty, skip_unless(ip = "127.0.0.1"), min = 5)]
        b: String,
        #[validate(excluded_if(enabled = true, time = "yesterday"))]
        c: String,
        #[validate(required_unless(enabled = false, time = "now"))]
        d: String,
        #[validate(excluded_unless(ip = "127.0.0.1"))]
        e: String,
    }
    let v = Validator::new();
    for time in [None, Some(SystemTime::UNIX_EPOCH)] {
        let row = Row {
            ip: "127.0.0.1".parse().unwrap(),
            time,
            enabled: false,
            a: String::new(),
            b: String::new(),
            c: String::new(),
            d: String::new(),
            e: String::new(),
        };
        for (field, rule, target) in [
            ("a", "required_if", "ip"),
            ("b", "skip_unless", "ip"),
            ("c", "excluded_if", "time"),
            ("d", "required_unless", "time"),
            ("e", "excluded_unless", "ip"),
        ] {
            let error = v.partial(&row, [field]).await.unwrap_err();
            assert!(
                matches!(error, Error::InvalidRuleExpression {ref expression,ref reason}
                if expression == rule && reason.contains(target)),
                "{error:?}"
            );
        }
    }
}

#[tokio::test]
async fn null_and_presence_checks_remain_valid_for_non_comparable_types() {
    use std::time::SystemTime;
    #[derive(Validate)]
    struct Row {
        time: Option<SystemTime>,
        #[validate(required_if(time = "null"))]
        missing: String,
        #[validate(required_with("time"))]
        present: String,
    }
    let v = Validator::new();
    for (time, rule) in [
        (None, "required_if"),
        (Some(SystemTime::UNIX_EPOCH), "required_with"),
    ] {
        let input = Row {
            time,
            missing: String::new(),
            present: String::new(),
        };
        let errors = v.validate(&input).await.unwrap_err().into_fields().unwrap();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].rule(), rule);
    }
}

#[derive(Validate)]
struct Detail {
    #[validate(required)]
    title: String,
}

#[tokio::test]
async fn presence_conditions_can_guard_nested_structs_without_value() {
    #[derive(Validate)]
    struct Record {
        enabled: bool,
        #[validate(required_if(enabled = true), nested)]
        detail: Option<Detail>,
        #[validate(skip_unless(enabled = true), nested)]
        gated: Option<Detail>,
        #[validate(excluded_if(enabled = false), nested)]
        extra: Option<Detail>,
        #[validate(required_with("enabled"), nested)]
        required: Option<Detail>,
    }
    let v = Validator::new();
    let mut record = Record {
        enabled: true,
        detail: None,
        gated: None,
        extra: None,
        required: None,
    };
    let failures = |error: Error| {
        error
            .fields()
            .unwrap()
            .iter()
            .map(|f| {
                (
                    f.namespace().as_str().to_owned(),
                    f.rule().to_owned(),
                    f.kind(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        failures(v.validate(&record).await.unwrap_err()),
        [
            ("Record.detail".into(), "required_if".into(), Kind::Option),
            ("Record.gated".into(), "skip_unless".into(), Kind::Option),
            (
                "Record.required".into(),
                "required_with".into(),
                Kind::Option
            ),
        ]
    );
    record.enabled = false;
    record.gated = Some(Detail {
        title: String::new(),
    });
    record.extra = Some(Detail { title: "ok".into() });
    record.required = Some(Detail { title: "ok".into() });
    v.partial(&record, ["gated", "detail"]).await.unwrap();
    assert_eq!(
        failures(v.validate(&record).await.unwrap_err()),
        [("Record.extra".into(), "excluded_if".into(), Kind::Other)]
    );
    record.enabled = true;
    record.detail = Some(Detail {
        title: String::new(),
    });
    assert_eq!(
        failures(v.validate(&record).await.unwrap_err()),
        [
            (
                "Record.detail.title".into(),
                "required".into(),
                Kind::String
            ),
            ("Record.gated.title".into(), "required".into(), Kind::String)
        ]
    );
    v.partial(&record, ["gated.title"]).await.unwrap_err();
}

#[tokio::test]
async fn container_constraints_do_not_require_value_on_nested_elements() {
    use std::collections::{BTreeMap, HashMap};
    #[derive(Validate)]
    struct Form<'a> {
        #[validate(min = 1, dive(nested))]
        entries: Vec<Detail>,
        #[validate(length(exact = 2), dive(nested))]
        array: [Detail; 1],
        #[validate(range(min = 1, max = 2), dive(nested))]
        slice: &'a [Detail],
        #[validate(required, dive(keys(required), values(nested)))]
        indexed: HashMap<String, Detail>,
        #[validate(omitempty, max = 1, dive(keys(required), values(nested)))]
        optional: BTreeMap<String, Detail>,
        #[validate(dive(min = 1, dive(nested)))]
        groups: Vec<Vec<Detail>>,
    }
    let v = Validator::new();
    let mut form = Form {
        entries: vec![],
        array: [Detail { title: "ok".into() }],
        slice: &[],
        indexed: HashMap::new(),
        optional: BTreeMap::new(),
        groups: vec![vec![]],
    };
    let error = v.validate(&form).await.unwrap_err();
    let rules = error
        .fields()
        .unwrap()
        .iter()
        .map(|f| (f.rule(), f.kind()))
        .collect::<Vec<_>>();
    assert_eq!(
        rules,
        [
            ("min", Kind::Vec),
            ("length", Kind::Array),
            ("range", Kind::Slice),
            ("required", Kind::Map),
            ("min", Kind::Vec)
        ]
    );
    form.entries.push(Detail {
        title: String::new(),
    });
    let error = v.partial(&form, ["entries[0].title"]).await.unwrap_err();
    assert_eq!(
        error.fields().unwrap()[0].namespace().as_str(),
        "Form.entries[0].title"
    );
    form.entries[0].title = "ok".into();
    v.partial(&form, ["entries"]).await.unwrap();
}

#[tokio::test]
async fn nested_adapters_prefer_existing_value_and_keep_siblings_visible() {
    #[derive(Validate)]
    struct Existing {
        visible: bool,
    }
    impl Value for Existing {
        fn kind(&self) -> Kind {
            Kind::Bool
        }
        fn required(&self) -> bool {
            self.visible
        }
        fn boolean(&self) -> Option<bool> {
            Some(self.visible)
        }
    }
    struct Observe;
    impl Rule for Observe {
        async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
            Ok(field.sibling("detail").and_then(Value::boolean) == Some(false))
        }
    }
    #[derive(Validate)]
    struct Form {
        enabled: bool,
        #[validate(required_if(enabled = true), nested)]
        detail: Existing,
        #[validate(observe)]
        note: String,
    }
    let v = Validator::new().rule("observe", Observe).unwrap();
    let form = Form {
        enabled: true,
        detail: Existing { visible: false },
        note: String::new(),
    };
    let err = v.validate(&form).await.unwrap_err();
    let fields = err.fields().unwrap();
    assert_eq!(fields.len(), 1);
    assert_eq!(
        (fields[0].rule(), fields[0].kind()),
        ("required_if", Kind::Bool)
    );
}

#[tokio::test]
async fn empty_nested_containers_still_preflight_size_parameters() {
    #[derive(Validate)]
    struct Form {
        #[validate(omitempty, min = "oops", dive(nested))]
        entries: Vec<Detail>,
        #[validate(dive(range(min = 2, max = 1), dive(nested)))]
        groups: Vec<Vec<Detail>>,
    }
    let form = Form {
        entries: vec![],
        groups: vec![],
    };
    for field in ["entries", "groups"] {
        assert!(matches!(
            Validator::new().partial(&form, [field]).await,
            Err(Error::InvalidRuleExpression { .. })
        ));
    }
}
