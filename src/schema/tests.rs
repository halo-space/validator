use super::Schema;

#[test]
fn cloned_schema_keeps_identity() {
    let schema = Schema::from_yaml(
        r#"
fields:
  title:
    type: string
"#,
    )
    .unwrap();
    let cloned = schema.clone();

    assert_eq!(schema, cloned);
}

#[test]
fn equivalent_schemas_share_content_identity() {
    let first = Schema::from_json(r#"{"fields":{"title":{"type":"string"}}}"#).unwrap();
    let second = Schema::from_yaml(
        r#"
fields:
  title:
    type: string
"#,
    )
    .unwrap();

    assert_eq!(first, second);
}

#[test]
fn scalar_schema_field_rejects_nested_fields() {
    let error = Schema::from_yaml(
        r#"
fields:
  title:
    type: string
    fields:
      value:
        type: string
"#,
    )
    .unwrap_err();

    assert!(matches!(error, crate::Error::InvalidSchema { .. }));
}

#[test]
fn fingerprint_keeps_typed_delimiters_and_utf8_byte_lengths() {
    let node = serde_json::json!({"中": ["x;}", null, true, -10], "a": {"x:y":false}});
    assert_eq!(
        super::fingerprint(&node),
        "object{1:aobject{3:x:ybool:false;};3:中array[string:3:x;};null;bool:true;number:-10;];}"
    );
    let a = Schema::from_json(
        r#"{"fields":{"z":{"rules":["required","ascii"]},"中":{"type":"string"}}}"#,
    )
    .unwrap();
    let b = Schema::from_yaml("fields:\n  中: {type: string}\n  z: {rules: [required, ascii]}")
        .unwrap();
    let different = Schema::from_json(
        r#"{"fields":{"中":{"type":"string"},"z":{"rules":["ascii","required"]}}}"#,
    )
    .unwrap();
    assert_eq!(a, b);
    assert_ne!(a, different);
}
