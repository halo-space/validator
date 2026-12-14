#[cfg(feature = "format")]
#[tokio::test]
async fn schema_unique_field_validates_array_object_fields() {
    let schema = Schema::from_yaml(
        r#"
fields:
  users:
    type: array
    rules:
      - unique: email
    fields:
      email:
        type: string
        rules:
          - required
          - email
"#,
    )
    .unwrap();
    let validator = Validator::with_schema(schema);

    validator
        .check_map(&serde_json::json!({
            "users": [
                { "email": "first@example.com" },
                { "email": "second@example.com" }
            ]
        })).await
        .unwrap();

    let fields = validator
        .check_map(&serde_json::json!({
            "users": [
                { "email": "same@example.com" },
                { "email": "same@example.com" }
            ]
        })).await
        .unwrap_err()
        .into_fields()
        .unwrap();
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].namespace().as_str(), "users");
    assert_eq!(fields[0].rule(), "unique");
    assert_eq!(param_list(&fields[0], "fields"), vec!["email"]);
}

#[tokio::test]
async fn schema_compound_unique_fields_compare_complete_nested_keys() {
    let schema = Schema::from_yaml(
        r#"
fields:
  users:
    type: array
    rules:
      - unique: [tenant_id, profile.email]
    fields:
      tenant_id:
        type: uint
      profile:
        type: object
        fields:
          email:
            type: string
"#,
    )
    .unwrap();
    let validator = Validator::with_schema(schema);

    validator
        .check_map(&json!({
            "users": [
                { "tenant_id": 1, "profile": { "email": "same@example.com" } },
                { "tenant_id": 2, "profile": { "email": "same@example.com" } }
            ]
        })).await
        .unwrap();

    let fields = fields(
        validator
            .check_map(&json!({
                "users": [
                    { "tenant_id": 1, "profile": { "email": "same@example.com" } },
                    { "tenant_id": 1, "profile": { "email": "same@example.com" } }
                ]
            })).await
            .unwrap_err(),
    );

    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].namespace().as_str(), "users");
    assert_eq!(fields[0].rule(), "unique");
    assert_eq!(
        param_list(&fields[0], "fields"),
        vec!["tenant_id", "profile.email"]
    );
    assert_eq!(fields[0].params().text("field"), None);
}

#[tokio::test]
async fn schema_compound_unique_fields_preserve_none_and_malformed_data() {
    let schema = Schema::from_yaml(
        r#"
fields:
  users:
    type: array
    rules:
      - unique: [tenant_id, profile.email]
    fields:
      tenant_id:
        type: uint
      profile:
        type: object
        fields:
          email:
            type: string
"#,
    )
    .unwrap();
    let validator = Validator::with_schema(schema);

    validator
        .check_map(&json!({
            "users": [
                { "tenant_id": 1 },
                { "tenant_id": 2, "profile": null }
            ]
        })).await
        .unwrap();

    let none = fields(
        validator
            .check_map(&json!({
                "users": [
                    { "tenant_id": 1 },
                    { "tenant_id": 1, "profile": null }
                ]
            })).await
            .unwrap_err(),
    );
    assert_eq!(none.len(), 1);
    assert_eq!(none[0].rule(), "unique");

    let malformed = fields(
        validator
            .check_map(&json!({
                "users": [
                    { "tenant_id": 1, "profile": "invalid" },
                    { "tenant_id": 1, "profile": "invalid" }
                ]
            })).await
            .unwrap_err(),
    );
    assert_eq!(malformed.len(), 2);
    assert!(malformed.iter().all(|field| field.rule() == "type"));
    assert_eq!(malformed[0].namespace().as_str(), "users[0].profile");
    assert_eq!(malformed[1].namespace().as_str(), "users[1].profile");
}

#[tokio::test]
async fn schema_alias_preserves_unique_field_context() {
    let schema = Schema::from_yaml(
        r#"
fields:
  users:
    type: array
    rules: unique_email
    fields:
      email:
        type: string
"#,
    )
    .unwrap();
    let validator = Validator::with_schema(schema)
        .alias("unique_email", "unique=email")
        .unwrap();

    let fields = validator
        .check_map(&serde_json::json!({
            "users": [
                { "email": "same@example.com" },
                { "email": "same@example.com" }
            ]
        })).await
        .unwrap_err()
        .into_fields()
        .unwrap();

    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].namespace().as_str(), "users");
    assert_eq!(fields[0].rule(), "unique_email");
    assert_eq!(fields[0].reason(), "unique");
    assert_eq!(param_list(&fields[0], "fields"), vec!["email"]);
}

#[tokio::test]
async fn schema_alias_preserves_compound_unique_field_context() {
    let schema = Schema::from_yaml(
        r#"
fields:
  users:
    type: array
    rules: unique_account
    fields:
      tenant_id:
        type: uint
      profile:
        type: object
        fields:
          email:
            type: string
"#,
    )
    .unwrap();
    let validator = Validator::with_schema(schema)
        .alias("unique_account", "unique=tenant_id profile.email")
        .unwrap();

    let fields = fields(
        validator
            .check_map(&json!({
                "users": [
                    { "tenant_id": 1, "profile": { "email": "same@example.com" } },
                    { "tenant_id": 1, "profile": { "email": "same@example.com" } }
                ]
            })).await
            .unwrap_err(),
    );

    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].rule(), "unique_account");
    assert_eq!(fields[0].reason(), "unique");
    assert_eq!(
        param_list(&fields[0], "fields"),
        vec!["tenant_id", "profile.email"]
    );
}

#[cfg(feature = "format")]
#[tokio::test]
async fn schema_array_fields_report_indexed_child_errors() {
    let schema = Schema::from_yaml(
        r#"
fields:
  users:
    type: array
    fields:
      email:
        type: string
        rules: email
"#,
    )
    .unwrap();
    let fields = Validator::with_schema(schema)
        .check_map(&serde_json::json!({
            "users": [
                { "email": "invalid" },
                "not-an-object"
            ]
        })).await
        .unwrap_err()
        .into_fields()
        .unwrap();

    assert_eq!(fields.len(), 2);
    assert_eq!(fields[0].namespace().as_str(), "users[0].email");
    assert_eq!(fields[0].rule(), "email");
    assert_eq!(fields[1].namespace().as_str(), "users[1]");
    assert_eq!(fields[1].rule(), "type");
    assert_eq!(fields[1].params().text("expected"), Some("object"));
}

#[tokio::test]
async fn schema_array_fields_reject_null_items_as_indexed_type_errors() {
    let schema = Schema::from_yaml(
        r#"
fields:
  users:
    type: array
    fields:
      name:
        type: string
"#,
    )
    .unwrap();
    let fields = fields(
        Validator::with_schema(schema)
            .check_map(&json!({ "users": [null] })).await
            .unwrap_err(),
    );

    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].namespace().as_str(), "users[0]");
    assert_eq!(fields[0].kind(), Kind::Option);
    assert_eq!(fields[0].rule(), "type");
    assert_eq!(fields[0].params().text("expected"), Some("object"));
}

#[tokio::test]
async fn schema_unique_field_leaves_invalid_values_to_child_type_validation() {
    let schema = Schema::from_yaml(
        r#"
fields:
  users:
    type: array
    rules:
      - unique: age
    fields:
      age:
        type: uint
"#,
    )
    .unwrap();
    let fields = fields(
        Validator::with_schema(schema)
            .check_map(&json!({
                "users": [
                    { "age": "invalid" },
                    { "age": 1 }
                ]
            })).await
            .unwrap_err(),
    );

    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].namespace().as_str(), "users[0].age");
    assert_eq!(fields[0].kind(), Kind::String);
    assert_eq!(fields[0].rule(), "type");
    assert_eq!(fields[0].params().text("expected"), Some("uint"));
}

#[tokio::test]
async fn schema_unique_field_rejects_invalid_configuration() {
    for yaml in [
        r#"
fields:
  users:
    type: array
    rules:
      - unique: missing
    fields:
      email:
        type: string
"#,
        r#"
fields:
  users:
    type: object
    rules:
      - unique: email
    fields:
      email:
        type: string
"#,
        r#"
fields:
  users:
    type: array
    rules:
      - unique: profile
    fields:
      profile:
        type: object
        fields:
          email:
            type: string
"#,
        r#"
fields:
  users:
    type: array
    rules:
      - unique: profile.missing
    fields:
      profile:
        type: object
        fields:
          email:
            type: string
"#,
        r#"
fields:
  users:
    type: array
    rules:
      - unique: profile..email
    fields:
      profile:
        type: object
        fields:
          email:
            type: string
"#,
    ] {
        let schema = Schema::from_yaml(yaml).unwrap();
        let error = Validator::with_schema(schema)
            .check_map(&serde_json::json!({ "users": [] })).await
            .unwrap_err();
        assert!(matches!(error, Error::InvalidSchema { .. }));
    }
}

#[tokio::test]
async fn schema_unique_fields_reject_invalid_lists() {
    let error = Schema::from_yaml(
        r#"
fields:
  users:
    type: array
    rules:
      - unique: []
    fields:
      email:
        type: string
"#,
    )
    .unwrap_err();
    assert!(matches!(error, Error::InvalidSchema { .. }));

    let schema = Schema::from_yaml(
        r#"
fields:
  users:
    type: array
    rules:
      - unique: [email, email]
    fields:
      email:
        type: string
"#,
    )
    .unwrap();
    let error = Validator::with_schema(schema)
        .check_map(&json!({ "users": [] })).await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidRuleExpression { .. }));
}

#[tokio::test]
async fn schema_unique_field_distinguishes_absent_and_empty_fields() {
    let without_fields = Schema::from_yaml(
        r#"
fields:
  users:
    type: array
    rules:
      - unique: email
"#,
    )
    .unwrap();
    let error = Validator::with_schema(without_fields)
        .check_map(&json!({ "users": [] })).await
        .unwrap_err();
    assert!(matches!(
        error,
        Error::InvalidSchema { reason }
            if reason.contains("requires an array with object fields")
    ));

    let empty_fields = Schema::from_yaml(
        r#"
fields:
  users:
    type: array
    rules:
      - unique: email
    fields: {}
"#,
    )
    .unwrap();
    let error = Validator::with_schema(empty_fields)
        .check_map(&json!({ "users": [] })).await
        .unwrap_err();
    assert!(matches!(
        error,
        Error::InvalidSchema { reason }
            if reason.contains("references undeclared field 'email'")
    ));
}

#[tokio::test]
async fn schema_unique_field_treats_missing_and_null_as_none() {
    let schema = Schema::from_yaml(
        r#"
fields:
  users:
    type: array
    rules:
      - unique: nickname
    fields:
      nickname:
        type: string
"#,
    )
    .unwrap();
    let validator = Validator::with_schema(schema);

    validator
        .check_map(&serde_json::json!({
            "users": [{}, { "nickname": "rust" }]
        })).await
        .unwrap();

    let fields = validator
        .check_map(&serde_json::json!({
            "users": [{}, { "nickname": null }]
        })).await
        .unwrap_err()
        .into_fields()
        .unwrap();
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].rule(), "unique");
    assert_eq!(param_list(&fields[0], "fields"), vec!["nickname"]);
}

#[tokio::test]
async fn schema_rows_keep_indices_and_sibling_values_after_invalid_items() {
    for rules in ["[]", "[{unique: id}]"] {
        let schema = Schema::from_yaml(format!(
            r#"
fields:
  rows:
    type: array
    rules: {rules}
    fields:
      id: {{type: int, rules: [required]}}
      copy: {{type: int, rules: [{{eq_field: id}}]}}
"#
        )).unwrap();
        let v = Validator::with_schema(schema);
        let data = json!({"rows": [
            null,
            {"id": 1, "copy": 1},
            3,
            {"id": 2, "copy": 1},
            {"id": 3, "copy": 3}
        ]});
        for result in [v.check_map(&data).await, v.check_serde(&data).await] {
            let errors = fields(result.unwrap_err());
            let paths: Vec<_> = errors.iter()
                .map(|err| (err.namespace().as_str(), err.rule()))
                .collect();
            assert_eq!(paths, [
                ("rows[0]", "type"),
                ("rows[2]", "type"),
                ("rows[3].copy", "eq_field"),
            ]);
        }
    }
}
