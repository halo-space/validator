use halo::validator::prelude::*;
use serde_json::json;

const KEYS: [&str; 2] = [
    "$serde_json::private::RawValue",
    "$serde_json::private::Number",
];

#[test]
fn yaml_rejects_disguised_schema_roots() {
    for key in KEYS {
        let source = format!(r#"{key}: '{{"fields":{{"id":{{"rules":"required"}}}}}}'"#);
        assert!(
            matches!(Schema::from_yaml(source), Err(Error::InvalidSchema { .. })),
            "{key}"
        );
    }
}

#[tokio::test]
async fn yaml_preserves_literal_field_names_at_every_level() {
    for key in KEYS {
        let yaml = format!(
            "fields:\n  profile:\n    fields:\n      '{key}': {{ type: string, rules: required }}\n      other: {{}}"
        );
        let schema = Schema::from_yaml(yaml).unwrap();
        let fields = json!({ "fields": {"profile": {"fields": {key: {"type":"string","rules":"required"}, "other":{}}}} });
        assert_eq!(schema, Schema::from_json(fields.to_string()).unwrap());
        let v = Validator::with_schema(schema);
        let good = json!({"profile":{key:"text"}});
        v.check_map(&good).await.unwrap();
        v.check_serde(&good).await.unwrap();
        let err = v.check_map(&json!({"profile":{}})).await.unwrap_err();
        assert_eq!(
            err.fields().unwrap()[0].namespace().as_str(),
            format!("profile.{key}")
        );
    }
}

#[tokio::test]
async fn json_rule_treats_marker_names_as_ordinary_keys() {
    let v = Validator::new();
    for key in KEYS {
        for text in [
            format!(r#"{{"{key}":"x","a":1}}"#),
            format!(r#"{{"a":1,"{key}":"x"}}"#),
            format!(r#"[{{"{key}":{{"id":7}}}}]"#),
            format!(r#"{{"nested":{{"{key}":null}}}}"#),
        ] {
            v.value(&text, "json").await.unwrap();
            assert!(
                v.value(&format!("{text} false"), "json")
                    .await
                    .unwrap_err()
                    .is_failed()
            );
        }
    }
}
