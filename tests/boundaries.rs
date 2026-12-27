use halo::validator::prelude::*;
use serde::Serialize;
use serde_json::{Value as Json, json};

#[derive(Validate, Serialize)]
struct Order {
    rate: f32,
    #[validate(required_if(rate = "0.1"))]
    reason: String,
}

#[tokio::test]
async fn decimal_conditions_follow_declared_precision() {
    let schema = Schema::from_yaml(
        r#"
fields:
  rate: {type: float}
  reason: {type: string, rules: [{required_if: {rate: '0.1'}}]}
"#,
    )
    .unwrap();
    let v = Validator::with_schema(schema);
    for rate in [0.1_f32, 0.1_f32.next_up()] {
        let order = Order {
            rate,
            reason: String::new(),
        };
        for result in [v.validate(&order).await, v.check_serde(&order).await] {
            if rate == 0.1 {
                assert_eq!(
                    result.unwrap_err().fields().unwrap()[0].rule(),
                    "required_if"
                );
            } else {
                result.unwrap();
            }
        }
    }
}

#[tokio::test]
async fn nonfinite_values_are_not_optional_nulls() {
    #[derive(Serialize)]
    struct Amount {
        cost: Option<f64>,
    }
    let schema = Schema::from_yaml("fields:\n  cost: {type: float, rules: [{gte: 0}]}").unwrap();
    let v = Validator::with_schema(schema);
    v.check_serde(&Amount { cost: None }).await.unwrap();
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let data = Amount { cost: Some(value) };
        assert!(matches!(
            v.check_serde(&data).await,
            Err(Error::InvalidData { .. })
        ));
        assert!(matches!(
            v.check_serde(&vec![data]).await,
            Err(Error::InvalidData { .. })
        ));
        assert!(matches!(
            v.check_serde(&std::collections::BTreeMap::from([("cost", value as f32)]))
                .await,
            Err(Error::InvalidData { .. })
        ));
    }
}

#[test]
fn json_rejects_duplicates_at_every_level() {
    for source in [
        r#"{"fields":{},"fields":{}}"#,
        r#"{"fields":{"x":{},"\u0078":{}}}"#,
        r#"{"fields":{"x":{"rules":["required"],"rules":[]}}}"#,
        r#"{"fields":{"x":{"rules":[{"length":{"min":2,"min":0}}]}}}"#,
        r#"{"fields":{"x":{"rules":[{"min":0.5,"min":0.0}]}}}"#,
        r#"{"fields":{"$serde_json::private::Number":{},"$serde_json::private::Number":{}}}"#,
    ] {
        assert!(
            matches!(Schema::from_json(source),Err(Error::InvalidSchema{reason}) if reason.contains("duplicate"))
        );
    }
}

#[tokio::test]
async fn omit_only_accepts_an_empty_signature() {
    let schema =
        Schema::from_yaml("fields:\n  x: {rules: [{omitempty: false}, required]}").unwrap();
    let v = Validator::with_schema(schema)
        .alias("bad", "omitempty(a=1)")
        .unwrap();
    for r in [
        v.value(&"", "omitempty(enabled=false),required").await,
        v.value(&"", "bad").await,
        v.check_map(&json!({})).await,
    ] {
        assert!(matches!(r, Err(Error::InvalidRuleExpression { .. })));
    }
}

#[tokio::test]
async fn dynamic_dive_checks_types_per_item() {
    #[derive(Validate)]
    struct Batch {
        #[validate(dive(min = 1))]
        ids: Vec<Json>,
    }
    let v = Validator::new();
    for ids in [vec![], vec![json!(3), json!("x"), json!(1.5)]] {
        v.validate(&Batch { ids }).await.unwrap();
    }
    let err = v
        .validate(&Batch {
            ids: vec![json!(2), json!(0)],
        })
        .await
        .unwrap_err();
    assert_eq!(
        err.fields().unwrap()[0].namespace().as_str(),
        "Batch.ids[1]"
    );
    assert!(matches!(
        v.validate(&Batch {
            ids: vec![json!(false)]
        })
        .await,
        Err(Error::InvalidRuleExpression { .. })
    ));
}

#[tokio::test]
async fn optional_sibling_retains_its_declared_type() {
    #[derive(Validate)]
    struct Data {
        count: Option<u32>,
        #[validate(required_if(count = "bad"))]
        reason: String,
    }
    for count in [None, Some(2)] {
        assert!(matches!(
            Validator::new()
                .validate(&Data {
                    count,
                    reason: String::new()
                })
                .await,
            Err(Error::InvalidRuleExpression { .. })
        ));
    }
}

#[tokio::test]
async fn alias_budget_applies_before_execution_and_schema_projection() {
    let schema = Schema::from_yaml("fields:\n  x: {rules: [a14]}").unwrap();
    let mut v = Validator::with_schema(schema);
    let mut prev = String::from("required");
    for i in 1..=14 {
        let tag = format!("a{i}");
        v = v.alias(&tag, format!("{prev},{prev}")).unwrap();
        prev = tag;
    }
    for r in [
        v.value(&"ok", "a14").await,
        v.check_map(&json!({"x":"ok"})).await,
    ] {
        assert!(matches!(r, Err(Error::InvalidRuleExpression { .. })));
    }
    // Alternative branches count even if the first branch passes.
    assert!(matches!(
        v.value(&"ok", "required|a14").await,
        Err(Error::InvalidRuleExpression { .. })
    ));
    let err = v.value(&"", "a2").await.unwrap_err();
    assert_eq!(err.fields().unwrap().len(), 4);
}

#[derive(Validate)]
struct Node {
    #[validate(required)]
    label: String,
    #[validate(dive(nested))]
    children: Vec<Node>,
}

#[tokio::test]
async fn recursive_dive_is_send_and_retains_paths() {
    let n = Node {
        label: "root".into(),
        children: vec![Node {
            label: String::new(),
            children: vec![],
        }],
    };
    let v = Validator::new();
    fn send<T: Send>(_: &T) {}
    let run = v.validate(&n);
    send(&run);
    let err = run.await.unwrap_err();
    assert_eq!(
        err.fields().unwrap()[0].namespace().as_str(),
        "Node.children[0].label"
    );
}

#[tokio::test]
async fn alias_depth_is_bounded_even_on_memo_hits() {
    let mut v = Validator::new();
    let mut prev = String::from("required");
    for i in 1..=33 {
        let tag = format!("level{i}");
        v = v.alias(&tag, &prev).unwrap();
        prev = tag;
    }
    v.value(&"ok", "level32").await.unwrap();
    for expr in ["level33", "level32,level33"] {
        assert!(matches!(
            v.value(&"ok", expr).await,
            Err(Error::InvalidRuleExpression { .. })
        ));
    }
}

#[derive(Validate)]
struct Person {
    #[validate(required)]
    name: String,
}
#[derive(Validate)]
struct Profile {
    #[validate(omitempty, nested)]
    person: Option<Person>,
}
#[derive(Validate)]
struct Account {
    #[validate(required, nested)]
    profile: Option<Profile>,
}

#[tokio::test]
async fn selection_distinguishes_missing_children_from_typos() {
    let v = Validator::new();
    let absent = Profile { person: None };
    v.partial(&absent, ["person.name"]).await.unwrap();
    v.except(&absent, ["person.name"]).await.unwrap();
    assert!(matches!(
        v.partial(&absent, ["person.nme"]).await,
        Err(Error::UnknownField { .. })
    ));
    let required = Account { profile: None };
    let err = v
        .partial(&required, ["profile.person.name"])
        .await
        .unwrap_err();
    assert_eq!(err.fields().unwrap()[0].rule(), "required");
    assert!(matches!(
        v.except(&required, ["profile.person.typo"]).await,
        Err(Error::UnknownField { .. })
    ));
    assert!(matches!(
        v.partial(&required, ["profile.person.name[0]"]).await,
        Err(Error::UnknownField { .. })
    ));
}

#[tokio::test]
async fn null_conditions_match_only_absence() {
    #[derive(Validate, Serialize)]
    struct Request {
        status: Option<String>,
        #[validate(required_if(status = "null"))]
        reason: String,
    }
    let schema = Schema::from_yaml(
        "fields:\n  status: {type: string}\n  reason: {rules: [{required_if: {status: 'null'}}]}",
    )
    .unwrap();
    let v = Validator::with_schema(schema);
    for status in [None, Some("null".to_owned()), Some(String::new())] {
        let data = Request {
            status,
            reason: String::new(),
        };
        for result in [v.validate(&data).await, v.check_serde(&data).await] {
            if data.status.is_none() {
                assert_eq!(
                    result.unwrap_err().fields().unwrap()[0].rule(),
                    "required_if"
                );
            } else {
                result.unwrap();
            }
        }
    }
    assert!(v.check_map(&json!({})).await.unwrap_err().is_failed());
}

#[cfg(feature = "format")]
#[tokio::test]
async fn datetime_requires_ascii_digits_in_every_component() {
    let v = Validator::new();
    v.value(&"2024-02-29T03:04:05.123-04:30", "datetime")
        .await
        .unwrap();
    for date in [
        "+026-02-01T03:04:05Z",
        "2026-+2-01T03:04:05Z",
        "2026-02-+1T03:04:05Z",
        "2026-02-01T+3:04:05Z",
        "2026-02-01T03:+4:05Z",
        "2026-02-01T03:04:+5Z",
        "2026-02-01T03:04:05++3:00",
        "2026-02-01T03:04:05+03:+0",
    ] {
        assert!(
            v.value(&date, "datetime").await.unwrap_err().is_failed(),
            "{date}"
        );
    }
}

#[tokio::test]
async fn literal_keys_cannot_shadow_emitted_paths() {
    for fields in [
        json!({"a.b":{}, "a":{"fields":{"b":{}}}}),
        json!({"a.b":{"fields":{"c":{}}},"a":{"fields":{"b.c":{}}}}),
        json!({"a[12].b":{}, "a":{"type":"array","fields":{"b":{}}}}),
    ] {
        let schema = Schema::from_json(json!({"fields":fields}).to_string()).unwrap();
        assert!(matches!(
            Validator::with_schema(schema).check_map(&json!({})).await,
            Err(Error::InvalidSchema { .. })
        ));
    }
    let schema = Schema::from_json(r#"{"fields":{"a.b":{},"with-dash":{}}}"#).unwrap();
    Validator::with_schema(schema)
        .check_map(&json!({}))
        .await
        .unwrap();
}

#[tokio::test]
async fn cached_limits_preserve_numeric_precision_and_original_text() {
    let v = Validator::new();
    v.value(&0.1_f32, "eq=0.1").await.unwrap();
    v.value(&0.1_f64, "eq=0.1").await.unwrap();
    assert!(
        v.value(&0.1_f32.next_up(), "eq=0.1")
            .await
            .unwrap_err()
            .is_failed()
    );
    assert!(matches!(
        v.value(&1_u64, "eq=0.1").await,
        Err(Error::InvalidRuleExpression { .. })
    ));
    let expression = format!("eq={}", u128::MAX);
    v.value(&u128::MAX, &expression).await.unwrap();
    assert!(matches!(
        v.value(&1_i128, &expression).await,
        Err(Error::InvalidRuleExpression { .. })
    ));
    let err = v.value(&0_u8, "min=001").await.unwrap_err();
    let params = err.fields().unwrap()[0].params();
    let mut original = Params::new();
    original.insert("min", "001");
    assert_eq!(params, &original);
    assert_eq!(format!("{params:?}"), format!("{original:?}"));
}

#[tokio::test]
async fn schema_can_retry_after_configuration_error() {
    let schema = Schema::from_yaml("fields:\n  name: {rules: [present_later]}").unwrap();
    let v = Validator::with_schema(schema);
    let data = json!({"name":"Ada"});
    assert!(matches!(
        v.check_map(&data).await,
        Err(Error::UnknownRule { .. })
    ));
    let v = v.alias("present_later", "required").unwrap();
    v.check_map(&data).await.unwrap();
    v.check_map(&data).await.unwrap();
    assert_eq!((v.stats().schema_misses, v.stats().schema_hits), (2, 1));
}

#[tokio::test]
async fn json_schema_numbers_survive_dependency_feature_unification() {
    let source =
        r#"{"fields":{"rate":{"type":"float","rules":[{"min":0.5},{"gte":5e-1},{"lt":1.25}]}}}"#;
    let v = Validator::with_schema(Schema::from_json(source).unwrap());
    v.prepare().unwrap();
    v.check_map(&json!({"rate":0.5})).await.unwrap();
    v.check_serde(&json!({"rate":0.6})).await.unwrap();
    for (value, rule) in [(0.4, "min"), (1.25, "lt")] {
        let err = v.check_map(&json!({"rate":value})).await.unwrap_err();
        assert_eq!(err.fields().unwrap()[0].rule(), rule);
    }
    let key = r#"{"fields":{"$serde_json::private::Number":{"rules":["required"]}}}"#;
    let v = Validator::with_schema(Schema::from_json(key).unwrap());
    assert!(matches!(
        v.check_map(&json!({})).await,
        Err(Error::Failed(_))
    ));
    assert!(
        Schema::from_json(
            r#"{"fields":{"x":{"rules":[{"min":{"$serde_json::private::Number":"0.5"}}]}}}"#
        )
        .map(Validator::with_schema)
        .and_then(|v| v.prepare())
        .is_err()
    );
}

#[tokio::test]
async fn json_serde_rejects_overlapping_fields_per_object() {
    #[derive(Serialize)]
    struct Named {
        name: &'static str,
    }
    #[derive(Serialize)]
    struct Extra {
        name: &'static str,
        #[serde(flatten)]
        extra: Named,
    }
    #[derive(Serialize)]
    struct First {
        #[serde(flatten)]
        extra: Named,
        name: &'static str,
    }
    #[derive(Serialize)]
    struct Renamed {
        name: &'static str,
        #[serde(rename = "name", skip_serializing_if = "Option::is_none")]
        alias: Option<&'static str>,
    }
    #[derive(Serialize)]
    enum Event {
        Update {
            name: String,
            #[serde(rename = "name")]
            alias: String,
        },
    }
    let schema = Schema::from_yaml("fields:\n  name: {type: string, rules: [required]}").unwrap();
    let v = Validator::with_schema(schema);
    let named = || Named { name: "ok" };
    for result in [
        v.check_serde(&Extra {
            name: "",
            extra: named(),
        })
        .await,
        v.check_serde(&First {
            extra: named(),
            name: "",
        })
        .await,
        v.check_serde(&Renamed {
            name: "ok",
            alias: Some("ok"),
        })
        .await,
        v.check_serde(&(
            "a",
            [Event::Update {
                name: String::new(),
                alias: String::new(),
            }],
        ))
        .await,
    ] {
        assert!(
            matches!(result, Err(Error::InvalidData {ref reason}) if reason.contains("duplicate")),
            "{result:?}"
        );
    }
    v.check_serde(&Renamed {
        name: "ok",
        alias: None,
    })
    .await
    .unwrap();
    v.check_serde(&json!({"name":"ok", "other":[{"name":"a"}, {"name":"b"}]}))
        .await
        .unwrap();
}

#[tokio::test]
async fn json_serde_compares_the_serialized_map_keys() {
    use serde::ser::SerializeMap;
    struct Entries(&'static str);
    impl Serialize for Entries {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut map = serializer.serialize_map(None)?;
            map.serialize_entry(&1u8, "one")?;
            map.serialize_key(self.0)?;
            map.serialize_value("two")?;
            map.end()
        }
    }
    let v = Validator::with_schema(Schema::from_yaml("fields:\n  name: {type: string}").unwrap());
    v.check_serde(&Entries("01")).await.unwrap();
    let result = v.check_serde(&Entries("1")).await;
    assert!(
        matches!(result, Err(Error::InvalidData {ref reason}) if reason.contains("duplicate")),
        "{result:?}"
    );
}

#[tokio::test]
async fn json_serde_validates_map_keys_in_one_pass() {
    use serde::ser::SerializeMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Count(AtomicUsize);
    impl Serialize for Count {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            self.0.fetch_add(1, Ordering::Relaxed);
            serializer.serialize_str("count")
        }
    }
    struct Pair<T>(T, &'static str);
    impl<T: Serialize> Serialize for Pair<T> {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry(&self.0, "a")?;
            map.serialize_entry(self.1, "b")?;
            map.end()
        }
    }
    #[derive(Serialize)]
    struct Id(u128);
    #[derive(Serialize)]
    enum Tag {
        Name,
    }
    let v = Validator::with_schema(Schema::from_yaml("fields:\n  name: {type: string}").unwrap());
    let data = Pair(Count(AtomicUsize::new(0)), "other");
    v.check_serde(&data).await.unwrap();
    assert_eq!(data.0.0.load(Ordering::Relaxed), 1);
    v.check_serde(&Pair(1.0, "1")).await.unwrap();
    v.check_serde(&Pair(Id(u128::MAX), "id")).await.unwrap();
    for result in [
        v.check_serde(&Pair(1.0, "1.0")).await,
        v.check_serde(&Pair(0.1_f32, "0.1")).await,
        v.check_serde(&Pair(Id(23), "23")).await,
        v.check_serde(&Pair(Tag::Name, "Name")).await,
        v.check_serde(&Pair(true, "true")).await,
        v.check_serde(&Pair('λ', "λ")).await,
    ] {
        assert!(
            matches!(result, Err(Error::InvalidData {ref reason}) if reason.contains("duplicate")),
            "{result:?}"
        );
    }
    for result in [
        v.check_serde(&Pair(f32::NAN, "other")).await,
        v.check_serde(&Pair(Some(1), "other")).await,
        v.check_serde(&Pair([0, 1], "other")).await,
    ] {
        assert!(
            matches!(result, Err(Error::InvalidData { .. })),
            "{result:?}"
        );
    }
}

#[tokio::test]
async fn json_serde_checks_large_structs_even_with_inexact_size_hints() {
    use serde::ser::SerializeStruct;
    struct Wide(&'static str);
    impl Serialize for Wide {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut object = serializer.serialize_struct("Wide", 1)?;
            for key in ["a", "b", "c", "d", "e", "f", "g", "h", "i", self.0] {
                object.serialize_field(key, "ok")?;
            }
            object.end()
        }
    }
    let v = Validator::with_schema(Schema::from_yaml("fields:\n  name: {type: string}").unwrap());
    v.check_serde(&Wide("j")).await.unwrap();
    for key in ["a", "i"] {
        assert!(
            matches!(v.check_serde(&Wide(key)).await, Err(Error::InvalidData {reason}) if reason.contains("duplicate"))
        );
    }
}

#[path = "consumer/precision.rs"]
mod precision;
#[path = "consumer/raw.rs"]
mod raw;

#[tokio::test]
async fn nonfinite_limits_are_rejected_before_execution() {
    let v = Validator::new();
    for expr in [
        "max=1e999",
        "ne=NaN",
        "eq=NaN",
        "gt=inf",
        "range(min=-inf,max=inf)",
        "omitempty,min=-inf",
        "min=0|lt=NaN",
    ] {
        assert!(
            matches!(
                v.compile::<f64>(expr),
                Err(Error::InvalidRuleExpression { .. })
            ),
            "{expr}"
        );
        assert!(
            matches!(
                v.value(&0f32, expr).await,
                Err(Error::InvalidRuleExpression { .. })
            ),
            "{expr}"
        );
        let schema =
            Schema::from_json(json!({"fields":{"x":{"type":"float","rules":expr}}}).to_string())
                .unwrap();
        assert!(
            matches!(
                Validator::with_schema(schema).prepare(),
                Err(Error::InvalidRuleExpression { .. })
            ),
            "{expr}"
        );
    }
    assert!(v.compile::<f32>("max=1e39").is_err());
    v.compile::<f64>("max=1e39").unwrap();
    v.value(&"NaN", "eq=NaN").await.unwrap();
    v.value(&"inf", "eq=inf").await.unwrap();
    #[derive(Validate)]
    struct Data {
        amount: Option<f32>,
        #[validate(required_if(amount = "1e39"))]
        reason: String,
    }
    assert!(matches!(
        v.validate(&Data {
            amount: None,
            reason: String::new()
        })
        .await,
        Err(Error::InvalidRuleExpression { .. })
    ));
    let s=Schema::from_json(r#"{"fields":{"rate":{"type":"float"},"reason":{"rules":[{"required_if":{"rate":"NaN"}}]}}}"#).unwrap();
    assert!(matches!(
        Validator::with_schema(s).prepare(),
        Err(Error::InvalidRuleExpression { .. })
    ));
}

#[cfg(feature = "format")]
#[path = "consumer/markers.rs"]
mod markers;

#[test]
fn yaml_preserves_schema_scalars_and_rejects_duplicate_names() {
    let yaml = Schema::from_yaml(
        r#"
fields:
  enabled: {type: boolean, rules: [{eq: false}]}
  amount: {type: float, rules: [{range: {min: -0.5, max: 10}}]}
  label: {rules: [{oneof: ["01", "02"]}, {required: null}]}
"#,
    )
    .unwrap();
    let json = Schema::from_json(
        r#"{"fields":{
        "enabled":{"type":"boolean","rules":[{"eq":false}]},
        "amount":{"type":"float","rules":[{"range":{"min":-0.5,"max":10}}]},
        "label":{"rules":[{"oneof":["01","02"]},{"required":null}]}
    }}"#,
    )
    .unwrap();
    assert_eq!(yaml, json);
    Validator::with_schema(yaml).prepare().unwrap();
    for text in [
        "fields:\n  id: {rules: required}\n  id: {}",
        "fields: {id: {rules: required, rules: min=1}}",
        "fields: {id: {rules: [{length: {min: 1, min: 2}}]}}",
    ] {
        assert!(
            matches!(Schema::from_yaml(text), Err(Error::InvalidSchema { .. })),
            "{text}"
        );
    }
}

#[cfg(all(feature = "format", feature = "network"))]
#[tokio::test]
async fn format_boundaries_match_across_derive_map_and_serde() {
    #[derive(Validate, Serialize)]
    struct Input {
        #[validate(datetime)]
        date: String,
        #[validate(email)]
        email: String,
        #[validate(fqdn)]
        host: String,
        #[validate(ulid)]
        id: String,
    }
    let schema = Schema::from_json(
        json!({"fields":{
            "date":{"rules":"datetime"}, "email":{"rules":"email"},
            "host":{"rules":"fqdn"}, "id":{"rules":"ulid"}
        }})
        .to_string(),
    )
    .unwrap();
    let v = Validator::with_schema(schema);
    let input = Input {
        date: "2024-02-01T12:34:60Z".into(),
        email: "hello@a~b.org".into(),
        host: vec!["a".repeat(63); 4].join("."),
        id: "80000000000000000000000000".into(),
    };
    for result in [
        v.validate(&input).await,
        v.check_map(&json!(input)).await,
        v.check_serde(&input).await,
    ] {
        let fields = result.unwrap_err().into_fields().unwrap();
        let rules: Vec<_> = fields.iter().map(|e| e.rule()).collect();
        assert_eq!(rules, ["datetime", "email", "fqdn", "ulid"]);
    }
}

#[test]
fn negative_limits_are_rejected_only_when_they_describe_lengths() {
    use std::collections::{BTreeMap, HashMap};

    fn reject<T: Value>(v: &Validator, expr: &str) {
        assert!(
            matches!(
                v.compile::<T>(expr),
                Err(Error::InvalidRuleExpression { .. })
            ),
            "{}: {expr}",
            std::any::type_name::<T>()
        );
    }
    let v = Validator::new();
    for expr in [
        "min=-1",
        "max=-1",
        "length(exact=-1)",
        "length(min=-1)",
        "length(max=-1)",
        "length(min=-2,max=-1)",
        "range(min=-3,max=1)",
        "range(min=-3,max=-1)",
        "gt=-1",
        "gte=-1",
        "lt=-1",
        "lte=-1",
        "omitempty,min=-1",
        "required|max=-1",
    ] {
        v.compile::<i32>(expr).unwrap();
        v.compile::<f64>(expr).unwrap();
        reject::<String>(&v, expr);
        reject::<Option<&str>>(&v, expr);
        reject::<Vec<u8>>(&v, expr);
    }
    for expr in ["eq=-1", "ne=-1"] {
        v.compile::<String>(expr).unwrap();
        v.compile::<i32>(expr).unwrap();
        reject::<Vec<u8>>(&v, expr);
        reject::<[u8; 2]>(&v, expr);
        reject::<&[u8]>(&v, expr);
        reject::<HashMap<String, u8>>(&v, expr);
        reject::<BTreeMap<String, u8>>(&v, expr);
    }
}

#[tokio::test]
async fn negative_lengths_cannot_hide_behind_optional_fields_or_empty_dives() {
    #[derive(Validate)]
    struct Input {
        #[validate(omitempty, length(exact = "-1"))]
        title: Option<String>,
        #[validate(dive(max = "-1"))]
        names: Vec<String>,
    }
    let v = Validator::new().alias("negative", "max=-1").unwrap();
    let data = Input {
        title: None,
        names: vec![],
    };
    for name in ["title", "names"] {
        assert!(matches!(
            v.partial(&data, [name]).await,
            Err(Error::InvalidRuleExpression { .. })
        ));
    }
    assert!(matches!(
        v.value(&"", "omitempty,required|negative").await,
        Err(Error::InvalidRuleExpression { .. })
    ));
    for ty in ["string", "array", "object"] {
        let s = Schema::from_json(
            json!({"fields":{"a":{"type":ty,"rules":"omitempty,required|negative"}}}).to_string(),
        )
        .unwrap();
        let schema = Validator::with_schema(s)
            .alias("negative", "max=-1")
            .unwrap();
        for result in [
            schema.prepare(),
            schema.check_map(&json!({})).await,
            schema.check_serde(&json!({})).await,
        ] {
            assert!(
                matches!(result, Err(Error::InvalidRuleExpression { .. })),
                "{ty}: {result:?}"
            );
        }
    }
}

#[tokio::test]
async fn shared_limits_follow_the_current_input_kind() {
    let v = Validator::new();
    let schema =
        Validator::with_schema(Schema::from_yaml("fields:\n  x: {rules: [{min: -2}]}").unwrap());
    schema.prepare().unwrap();
    schema.check_map(&json!({"x": -1})).await.unwrap();
    assert!(matches!(
        schema.check_serde(&json!({"x": ""})).await,
        Err(Error::InvalidRuleExpression { .. })
    ));
    schema.check_map(&json!({"x": -2})).await.unwrap();

    let plan = v.compile::<Json>("min=-2").unwrap();
    plan.check(&json!(-1)).await.unwrap();
    for value in [json!("abc"), json!([]), json!({})] {
        assert!(matches!(
            plan.check(&value).await,
            Err(Error::InvalidRuleExpression { .. })
        ));
    }
    plan.check(&json!(-2)).await.unwrap();
    v.value(&-2i32, "range(min=-3,max=-1),length(exact=-2)")
        .await
        .unwrap();
    v.value(&-1.5f64, "range(min=-2,max=-1)").await.unwrap();
    v.value(&"-1", "eq=-1").await.unwrap();
    v.value(&"", "length(exact=0),lt=1").await.unwrap();
    v.value(&Vec::<u8>::new(), "eq=0,range(min=0,max=0)")
        .await
        .unwrap();
}

#[tokio::test]
async fn numeric_rules_match_only_finite_native_numbers() {
    #[derive(Validate)]
    struct Input {
        #[validate(number)]
        scalar: f32,
        #[validate(dive(omitempty, numeric))]
        values: Vec<Option<f64>>,
    }
    let v = Validator::new();
    for rule in ["number", "numeric"] {
        let plan = v.compile::<f64>(rule).unwrap();
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            for result in [
                plan.check(&value).await,
                v.value(&(value as f32), rule).await,
                v.value(&Some(value), rule).await,
            ] {
                let err = result.unwrap_err();
                assert_eq!(err.fields().unwrap()[0].rule(), rule);
            }
        }
        for value in [0.0, -0.0, -1.25, f64::MIN, f64::MAX] {
            plan.check(&value).await.unwrap();
        }
        v.value(&i128::MIN, rule).await.unwrap();
        v.value(&u128::MAX, rule).await.unwrap();
        v.value(&"0123", rule).await.unwrap();
        assert!(v.value(&"NaN", rule).await.unwrap_err().is_failed());
    }
    let err = v
        .validate(&Input {
            scalar: f32::NAN,
            values: vec![None, Some(f64::INFINITY), Some(0.0)],
        })
        .await
        .unwrap_err();
    let fields = err.fields().unwrap();
    assert_eq!(fields.len(), 2);
    assert_eq!(fields[0].namespace().as_str(), "Input.scalar");
    assert_eq!(fields[1].namespace().as_str(), "Input.values[1]");
    v.value(&"-1.5", "numeric").await.unwrap();
    assert!(v.value(&"-1.5", "number").await.unwrap_err().is_failed());
    v.value(&vec![f64::NAN, f64::NAN], "unique").await.unwrap();
}
