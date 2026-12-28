use halo::validator::prelude::*;
use serde_json::{Value, json};

fn bind(yaml: &str) -> Validator {
    Validator::with_schema(Schema::from_yaml(yaml).unwrap())
}

async fn errors(v: &Validator, data: &Value, expected: &[(&str, &str)]) {
    for result in [v.check_map(data).await, v.check_serde(data).await] {
        let fields = result.unwrap_err().into_fields().unwrap();
        let actual = fields
            .iter()
            .map(|f| (f.namespace().as_str(), f.rule()))
            .collect::<Vec<_>>();
        assert_eq!(actual, expected);
    }
}

#[tokio::test]
async fn array_items_and_nested_maps() {
    let v = bind(
        r#"
fields:
  tags:
    type: array
    items: { type: string, rules: [required, ascii] }
  users:
    type: object
    keys: { rules: lowercase }
    values:
      type: object
      fields:
        id: { type: int, rules: "min=1" }
        name: { rules: required }
"#,
    );
    v.prepare().unwrap();
    errors(&v, &json!({"tags":["a","汉", 1, ""], "users":{"a.b": {"id":0, "name":"ok"},"ok":{"id":2,"name":"yes"}}}),
        &[("tags[1]","ascii"),("tags[2]","type"),("tags[3]","required"),(r#"users["a.b"].id"#,"min")]).await;
}

#[tokio::test]
async fn unknown_fields_are_opt_in_and_scoped() {
    let v = bind(
        r#"
deny_unknown_fields: true
fields:
  child: {fields: {}}
  rows:
    type: array
    deny_unknown_fields: true
    fields: {id: {rules: required}}
"#,
    );
    errors(
        &v,
        &json!({"extra":true,"child":{"ok":true},"rows":[{"id":1,"extra":"x"}]}),
        &[("rows[0].extra", "unknown"), ("extra", "unknown")],
    )
    .await;
}

#[tokio::test]
async fn typed_entries_keep_indices_and_explicit_null_is_not_a_string() {
    let v = bind(
        "fields: {x: {items: {type: string, rules: required}}, y: {values: {rules: required}}}",
    );
    errors(
        &v,
        &json!({"x":[null,"",false,"ok"], "y":{"a": null}}),
        &[
            ("x[0]", "type"),
            ("x[1]", "required"),
            ("x[2]", "type"),
            (r#"y["a"]"#, "required"),
        ],
    )
    .await;
    errors(
        &v,
        &json!({"x":"bad","y":[]}),
        &[("x", "type"), ("y", "type")],
    )
    .await;
    for data in [
        json!({}),
        json!({"x":[],"y":{}}),
        json!({"x":["ok"],"y":{"b":false}}),
    ] {
        v.check_map(&data).await.unwrap();
        v.check_serde(&data).await.unwrap();
    }
}

#[tokio::test]
async fn map_keys_precede_values_and_escape_once() {
    let schema = Schema::from_json(
        r#"{"fields":{"m":{"keys":{"rules":"lowercase"},"values":{"type":"int","rules":"gt=0"}}}}"#,
    )
    .unwrap();
    let v = Validator::with_schema(schema.clone());
    let data = json!({"m":{"A.b\"\\\n":-1}});
    let key = r#"m["A.b\"\\\n"]"#;
    errors(&v, &data, &[(key, "lowercase"), (key, "gt")]).await;
    let fast = Validator::with_schema(Config::new().fail_fast(true).bind(schema));
    errors(&fast, &data, &[(key, "lowercase")]).await;
    let v = bind("fields: {m: {keys: {rules: required}}}");
    errors(
        &v,
        &json!({"m":{"": {}, "other":[1,2,3]}}),
        &[(r#"m[""]"#, "required")],
    )
    .await;
}

#[tokio::test]
async fn nested_cursors_resume_outer_scopes_and_preserve_sibling_access() {
    let v = bind(
        r#"
fields:
  groups:
    items:
      values:
        items:
          fields:
            a: { type: string }
            b: { type: string, rules: [{eq_field: a}] }
  z: {rules: required}
"#,
    );
    let data = json!({"groups":[{"a":[{"a":"x","b":"x"},{"a":"a","b":"x"}]},{},{"c":[{"a":"y","b":"x"}]}]});
    errors(
        &v,
        &data,
        &[
            (r#"groups[0]["a"][1].b"#, "eq_field"),
            (r#"groups[2]["c"][0].b"#, "eq_field"),
            ("z", "required"),
        ],
    )
    .await;
}

#[tokio::test]
async fn static_preflight_is_independent_of_data_and_short_circuits() {
    for def in [
        json!({"items":{"type":"string","rules":"min=-1"}}),
        json!({"keys":{"rules":"min=-1"}}),
        json!({"values":{"items":{"rules":"missing_thing"}}}),
        json!({"items":{"rules":"eq_field=other"}}),
        json!({"values":{"type":"string","rules":"unique"}}),
    ] {
        let v = Validator::with_schema(
            Schema::from_json(json!({"fields":{"other":{},"x":def}}).to_string()).unwrap(),
        );
        assert!(v.prepare().is_err());
        assert!(v.check_map(&json!({})).await.is_err());
    }
}

#[test]
fn invalid_shapes_and_conflicting_names_are_rejected() {
    for field in [
        json!({"type":"string","items":{}}),
        json!({"type":"object","items":{}}),
        json!({"type":"array","values":{}}),
        json!({"fields":{},"keys":{}}),
        json!({"fields":{},"items":{}}),
        json!({"values":{},"items":{}}),
        json!({"keys":{"type":"uint"}}),
        json!({"keys":{"fields":{}}}),
        json!({"keys":{"rules":"required"},"deny_unknown_fields":true}),
        json!({"items":"min=2"}),
        json!({"fields":{},"deny_unknown_fields":1}),
    ] {
        let text = json!({"fields":{"x": field}}).to_string();
        assert!(
            matches!(Schema::from_json(&text), Err(Error::InvalidSchema { .. })),
            "{text}"
        );
    }
    assert!(Schema::from_json(r#"{"fields":{},"deny_unknown_fields":"yes"}"#).is_err());
    for fields in [
        json!({"x":{"items":{}},"x[0]":{}}),
        json!({"x":{"items":{"items":{}}},"x[0][1]":{}}),
        json!({"m":{"values":{}},"m[\"id\"].a":{}}),
        json!({"m":{"values":{"fields":{"a.b":{}, "a":{"fields":{"b":{}}}}}}}),
    ] {
        let v = Validator::with_schema(
            Schema::from_json(json!({"fields":fields}).to_string()).unwrap(),
        );
        assert!(matches!(v.prepare(), Err(Error::InvalidSchema { .. })));
    }
}

#[tokio::test]
async fn depth_limit_applies_to_dynamic_containers() {
    let s = Schema::from_yaml("fields: {data: {items: {values: {items: {type: int}}}}}").unwrap();
    let v = Validator::with_schema(Config::new().depth(2).bind(s.clone()));
    assert!(matches!(v.prepare(), Err(Error::InvalidSchema { .. })));
    let v = Validator::with_schema(Config::new().depth(3).bind(s));
    errors(
        &v,
        &json!({"data":[{"x":[1,2,"no"]}]}),
        &[(r#"data[0]["x"][2]"#, "type")],
    )
    .await;
}

#[tokio::test]
async fn skip_unless_stops_descent_and_aliases_apply_to_each_entry() {
    let s = Schema::from_yaml(
        r#"
fields:
  active: {type: boolean}
  xs:
    rules: [ {skip_unless: {active: true}} ]
    items: {type: string, rules: tag}
"#,
    )
    .unwrap();
    let v = Validator::with_schema(
        Config::new()
            .alias("tag", "required,min=2")
            .unwrap()
            .bind(s),
    );
    v.check_map(&json!({"active":false,"xs":[1]}))
        .await
        .unwrap();
    errors(&v, &json!({"active":true,"xs":["a"]}), &[("xs[0]", "tag")]).await;
}

#[tokio::test]
async fn unknown_names_are_escaped_and_the_policy_is_local() {
    let v = bind(
        r#"
fields:
  obj:
    deny_unknown_fields: true
    fields: {a: {type: string}}
"#,
    );
    errors(
        &v,
        &json!({"obj":{"a.b":"bad"},"ok":"ignored"}),
        &[(r#"obj["a.b"]"#, "unknown")],
    )
    .await;
    let v = bind("fields: {obj: {fields: {}}}");
    v.check_serde(&json!({"obj":{"a.b":1}})).await.unwrap();
}

#[tokio::test]
async fn dynamic_values_are_preflighted_even_after_a_matching_alternative() {
    let v = bind(r#"fields: {xs: {items: {rules: "required|min=-1"}}}"#);
    v.prepare().unwrap();
    assert!(matches!(
        v.check_map(&json!({"xs":["a"]})).await,
        Err(Error::InvalidRuleExpression { .. })
    ));
}

#[tokio::test]
async fn deepest_supported_entry_stack_has_a_stable_path() {
    let mut def = json!({"type":"int","rules":"min=1"});
    let mut row = json!(0);
    for _ in 0..32 {
        def = json!({"items":def});
        row = json!([row]);
    }
    let s = Schema::from_json(json!({"fields":{"x":def}}).to_string()).unwrap();
    let v = Validator::with_schema(s);
    v.prepare().unwrap();
    errors(
        &v,
        &json!({"x": row}),
        &[(&format!("x{}", "[0]".repeat(32)), "min")],
    )
    .await;
    assert!(Schema::from_json(json!({"fields":{"x":{"items":def}}}).to_string()).is_err());
}

#[tokio::test]
async fn raw_json_and_projected_unknown_data_preserve_errors() {
    let v = bind("deny_unknown_fields: true\nfields: {xs: {items: {rules: required}}}");
    let raw =
        serde_json::value::RawValue::from_string(r#"{"extra":[1,2],"xs":[""]}"#.into()).unwrap();
    let fields = v
        .check_serde(&raw)
        .await
        .unwrap_err()
        .into_fields()
        .unwrap();
    assert_eq!(fields[0].namespace().as_str(), "xs[0]");
    assert_eq!(fields[1].code(), "unknown");
    let raw =
        serde_json::value::RawValue::from_string(r#"{"extra":{"x":1,"x":2}}"#.into()).unwrap();
    assert!(matches!(
        v.check_serde(&raw).await,
        Err(Error::InvalidData { .. })
    ));
}

struct NoScope;
impl Rule for NoScope {
    async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
        Ok(field.sibling("b").is_none())
    }
}

#[tokio::test]
async fn collection_entries_do_not_inherit_an_earlier_frame() {
    let s = Schema::from_yaml(
        r#"
fields:
  a:
    fields:
      a: {rules: [{eq_field: b}]}
      b: {type: string}
  b:
    keys: {rules: isolated}
    values: {rules: isolated}
"#,
    )
    .unwrap();
    let v = Validator::with_schema(Config::new().rule("isolated", NoScope).unwrap().bind(s));
    let row = json!({"a":{"a":"x","b":"x"}, "b":{"s":"x"}});
    v.check_map(&row).await.unwrap();
    v.check_serde(&row).await.unwrap();
}
