use halo::validator::prelude::*;
use serde::Serialize;
use serde_json::json;
use std::collections::BTreeMap;

fn names(result: Result<(), Error>) -> Vec<(String, String)> {
    result
        .unwrap_err()
        .into_fields()
        .unwrap()
        .into_iter()
        .map(|e| (e.namespace().to_string(), e.code().to_owned()))
        .collect()
}

#[derive(Validate, Serialize)]
#[serde(tag = "kind", content = "payload")]
enum Body {
    Unit,
    Empty {},
    Tuple(),
    Data { x: i32 },
}
#[derive(Validate, Serialize)]
struct Form {
    payload: String,
    #[serde(flatten)]
    #[validate(nested)]
    body: Body,
}

fn schema() -> Validator {
    Validator::with_schema(Schema::from_json(r#"{"fields":{}}"#).unwrap())
}

#[tokio::test]
async fn adjacent_empty_payload_reserves_content_but_unit_does_not() {
    let v = Validator::new();
    let s = schema();
    let form = |body| Form {
        payload: "provided".to_owned(),
        body,
    };
    let unit = form(Body::Unit);
    v.validate(&unit).await.unwrap();
    s.check_serde(&unit).await.unwrap();
    assert!(matches!(
        v.validate(&form(Body::Data { x: 1 })).await,
        Err(Error::InvalidData { .. })
    ));
    for body in [Body::Empty {}, Body::Tuple()] {
        let x = form(body);
        let raw = serde_json::to_string(&x).unwrap();
        assert_eq!(raw.matches("\"payload\":").count(), 2);
        assert!(
            matches!(v.validate(&x).await, Err(Error::InvalidData { reason }) if reason.contains("payload"))
        );
        assert!(matches!(
            s.check_serde(&x).await,
            Err(Error::InvalidData { .. })
        ));
    }
}

#[tokio::test]
async fn flattened_struct_reserves_its_serde_tag() {
    #[derive(Validate, Serialize)]
    #[serde(tag = "kind")]
    struct Payload {
        name: String,
    }
    #[derive(Validate, Serialize)]
    struct Input {
        kind: String,
        #[serde(flatten)]
        #[validate(nested)]
        body: Payload,
    }
    let x = Input {
        kind: "provided".into(),
        body: Payload { name: "A".into() },
    };
    assert_eq!(
        serde_json::to_string(&x)
            .unwrap()
            .matches("\"kind\":")
            .count(),
        2
    );
    assert!(
        matches!(Validator::new().validate(&x).await, Err(Error::InvalidData { reason }) if reason.contains("kind"))
    );
    assert!(matches!(
        schema().check_serde(&x).await,
        Err(Error::InvalidData { .. })
    ));
}

#[tokio::test]
async fn custom_rule_and_error_share_full_array_paths() {
    use std::sync::{Arc, Mutex};
    struct Probe(Arc<Mutex<Vec<String>>>);
    impl Rule for Probe {
        async fn check(&self, f: &Field<'_>) -> Result<bool, Error> {
            assert_eq!(f.namespace(), f.struct_namespace());
            self.0
                .lock()
                .unwrap()
                .push(f.struct_namespace().to_string());
            Ok(false)
        }
    }
    #[derive(Validate)]
    struct Address {
        #[validate(probe)]
        line: String,
    }
    #[derive(Validate)]
    struct Order {
        #[validate(dive(nested))]
        places: Vec<Address>,
    }
    let log = Arc::new(Mutex::new(Vec::new()));
    let v = Validator::new().rule("probe", Probe(log.clone())).unwrap();
    let order = Order {
        places: vec![Address { line: "A".into() }, Address { line: "B".into() }],
    };
    let es = v.validate(&order).await.unwrap_err().into_fields().unwrap();
    assert_eq!(es[0].struct_namespace().as_str(), "Order.places[0].line");
    assert_eq!(es[1].struct_namespace().as_str(), "Order.places[1].line");
    assert_eq!(
        *log.lock().unwrap(),
        ["Order.places[0].line", "Order.places[1].line"]
    );
}

#[derive(Validate, Eq, PartialEq, Ord, PartialOrd)]
struct Key {
    #[serde(rename = "keyID")]
    #[validate(required)]
    id: String,
}
impl std::fmt::Display for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("alpha")
    }
}
#[derive(Validate)]
struct Data {
    #[serde(rename = "valueID")]
    #[validate(required)]
    id: String,
}
#[tokio::test]
async fn nested_map_keys_and_values_have_separate_names() {
    #[derive(Validate)]
    struct Double {
        #[validate(dive(keys(nested), values(nested)))]
        labels: BTreeMap<Key, Data>,
    }
    #[derive(Validate)]
    struct Single {
        #[validate(dive(keys(nested), values(required)))]
        labels: BTreeMap<Key, String>,
    }
    let v = Validator::new();
    let key = || Key { id: String::new() };
    let one = Single {
        labels: [(key(), "ok".into())].into(),
    };
    assert_eq!(
        names(v.validate(&one).await)[0].0,
        r#"labels["alpha"].keyID"#
    );
    let both = Double {
        labels: [(key(), Data { id: "".into() })].into(),
    };
    for result in [
        v.validate(&both).await,
        v.partial(&both, [r#"labels["alpha"].id"#]).await,
    ] {
        let es = names(result);
        assert_eq!(es.len(), 2);
        assert_eq!(es[0].0, r#"labels["alpha"].keyID"#);
        assert_eq!(es[1].0, r#"labels["alpha"].valueID"#);
    }
}

async fn collision(def: serde_json::Value, data: serde_json::Value, declared: &str, unknown: &str) {
    let v = Validator::with_schema(Schema::from_json(def.to_string()).unwrap());
    for result in [v.check_map(&data).await, v.check_serde(&data).await] {
        let es = names(result);
        assert_eq!(
            es,
            [
                (declared.into(), "required".into()),
                (unknown.into(), "unknown".into())
            ]
        );
    }
}
#[tokio::test]
async fn empty_parent_keeps_its_own_schema_segment() {
    collision(
        json!({"fields":{"":{"fields":{"name":{"rules":"required"}}}},"deny_unknown_fields":true}),
        json!({"":{},"name":"x"}),
        r#"[""].name"#,
        "name",
    )
    .await;
}
#[tokio::test]
async fn literal_and_escaped_unknown_have_distinct_schema_paths() {
    collision(
        json!({"fields":{r#"["x.y"]"#:{"rules":"required"}},"deny_unknown_fields":true}),
        json!({"x.y":5}),
        r#"["[\"x.y\"]"]"#,
        r#"["x.y"]"#,
    )
    .await;
}

#[tokio::test]
async fn dynamic_flatten_keys_cannot_replace_a_struct_tag() {
    #[derive(Validate, Serialize)]
    #[serde(tag = "kind")]
    struct Tagged {
        #[serde(flatten)]
        extra: BTreeMap<String, String>,
        #[validate(required)]
        name: String,
    }
    let mut x = Tagged {
        extra: BTreeMap::new(),
        name: "ok".into(),
    };
    let v = Validator::new();
    v.validate(&x).await.unwrap();
    x.extra.insert("kind".into(), "override".into());
    for result in [
        v.validate(&x).await,
        v.partial(&x, ["name"]).await,
        schema().check_serde(&x).await,
    ] {
        assert!(matches!(result, Err(Error::InvalidData { .. })));
    }
}

#[tokio::test]
async fn nested_map_scopes_survive_variants_callbacks_and_fail_fast() {
    use halo::validator::{i18n, valid::Valid};

    #[derive(Validate, Eq, PartialEq, Ord, PartialOrd)]
    #[validate(check = "reject")]
    struct Label {
        #[serde(rename = "keyID")]
        #[validate(inspect)]
        id: String,
    }
    impl std::fmt::Display for Label {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a.b")
        }
    }
    async fn reject(_: &Label, report: &mut Valid<'_>) {
        report.field("id").rule("duplicate").push();
    }
    struct Inspect;
    impl Rule for Inspect {
        async fn check(&self, f: &Field<'_>) -> Result<bool, Error> {
            assert_eq!(f.field(), "keyID");
            assert_eq!(f.namespace().as_str(), r#"events[0].payload["a.b"].keyID"#);
            assert_eq!(
                f.struct_namespace().as_str(),
                r#"Batch.events[0].Update[0]["a.b"].id"#
            );
            Ok(false)
        }
    }
    #[derive(Validate)]
    #[serde(tag = "kind", content = "payload")]
    enum Event {
        Update(#[validate(dive(keys(nested), values(nested)))] BTreeMap<Label, Data>),
    }
    #[derive(Validate)]
    struct Batch {
        #[validate(dive(nested))]
        events: Vec<Event>,
    }
    let entries = BTreeMap::from([(Label { id: "a".into() }, Data { id: String::new() })]);
    let input = Batch {
        events: vec![Event::Update(entries)],
    };
    let v = Validator::new().rule("inspect", Inspect).unwrap();
    let selector = r#"events[0].Update[0]["a.b"].id"#;
    let es = v
        .partial(&input, [selector])
        .await
        .unwrap_err()
        .into_fields()
        .unwrap();
    assert_eq!(es.len(), 3);
    for (error, name) in es.iter().zip(["keyID", "keyID", "valueID"]) {
        assert_eq!(error.field(), name);
        assert_eq!(
            error.namespace().as_str(),
            format!(r#"events[0].payload["a.b"].{name}"#)
        );
        assert_eq!(
            error.struct_namespace().as_str(),
            format!("Batch.{selector}")
        );
    }
    let fast = Validator::from(
        Config::new()
            .fail_fast(true)
            .rule("inspect", Inspect)
            .unwrap(),
    );
    assert_eq!(
        fast.validate(&input).await.unwrap_err().fields().unwrap(),
        &es[..1]
    );
    v.except(&input, [selector]).await.unwrap();
    let locale = i18n::Locale::new("test")
        .field("keyID", "key")
        .field("valueID", "value")
        .rule("inspect", "{field}")
        .rule("duplicate", "{field}")
        .rule("required", "{field}");
    let rendered = i18n::new().use_locale(locale).locale("test").render(&es);
    assert_eq!(
        rendered.iter().map(|e| e.text.as_str()).collect::<Vec<_>>(),
        ["key", "key", "value"]
    );
}

#[tokio::test]
async fn schema_escapes_path_syntax_in_nested_and_collection_fields() {
    let schema = Schema::from_json(
        json!({"fields":{
            "a":{"fields":{},"deny_unknown_fields":true},
            "a.b":{"rules":"required"},
            "rows":{"items":{"fields":{"":{"rules":"required"}}}},
            "tags":{"values":{"fields":{"a.b":{"fields":{"[0]":{"rules":"required"}}}}}}
        }})
        .to_string(),
    )
    .unwrap();
    let v = Validator::with_schema(schema);
    let data = json!({"a":{"b":"extra"}, "rows":[{}], "tags":{"a.b":{"a.b":{}}}});
    for result in [v.check_map(&data).await, v.check_serde(&data).await] {
        let es = result.unwrap_err().into_fields().unwrap();
        assert_eq!(
            es.iter()
                .map(|e| e.namespace().as_str())
                .collect::<Vec<_>>(),
            [
                "a.b",
                r#"["a.b"]"#,
                r#"rows[0][""]"#,
                r#"tags["a.b"]["a.b"].[0]"#
            ]
        );
        assert_eq!(es[1].field(), "a.b");
        assert_eq!(es[2].field(), "");
        assert_eq!(es[3].field(), "[0]");
    }
}
