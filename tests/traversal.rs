use halo::validator::prelude::*;
use serde_json::json;

// Force suspension while a row, its path and the parent cursor are live.
struct Observe;

impl Rule for Observe {
    async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
        let path = field.namespace().as_str();
        tokio::task::yield_now().await;
        assert_eq!(field.struct_namespace().as_str(), path);
        assert_eq!(field.value().string().as_deref(), Some(path));
        Ok(false)
    }
}

#[tokio::test]
async fn resumes_siblings_after_projected_arrays_and_malformed_items() {
    let schema = Schema::from_yaml(
        r#"
fields:
  batches:
    type: array
    fields:
      a:
        type: array
        rules: [{unique: id}]
        fields:
          id: {type: int}
          inner:
            fields:
              name: {type: string, rules: [observe]}
          verify: {type: int, rules: [{eq_field: id}]}
      b:
        fields:
          active: {type: boolean, rules: [required]}
          name: {type: string, rules: [observe]}
      c:
        type: array
        fields: {}
  tail: {type: string, rules: [observe]}
"#,
    )
    .unwrap();
    let input = json!({
        "batches":[
            {"a":[null, {"id":1, "inner":{"name":"batches[0].a[1].inner.name"}, "verify":1}, 0,
                    {"id":2, "verify":1}], "b":{"active":false,"name":"batches[0].b.name"}, "c":[1,{},null]},
            {"a":[], "b":{"active":true}, "c":[]},
            {"a":[false], "b":{"name":"batches[2].b.name"}},
            {"a":[{"id":3,"verify":3}], "c":[{}]}
        ],
        "tail":"tail"
    });
    let expected = [
        ("batches[0].a[0]", "type"),
        ("batches[0].a[1].inner.name", "observe"),
        ("batches[0].a[2]", "type"),
        ("batches[0].a[3].verify", "eq_field"),
        ("batches[0].b.name", "observe"),
        ("batches[0].c[0]", "type"),
        ("batches[0].c[2]", "type"),
        ("batches[2].a[0]", "type"),
        ("batches[2].b.active", "required"),
        ("batches[2].b.name", "observe"),
        ("tail", "observe"),
    ];
    for fast in [false, true] {
        let config = Config::new()
            .fail_fast(fast)
            .rule("observe", Observe)
            .unwrap();
        let v = Validator::with_schema(config.bind(schema.clone()));
        for result in [v.check_map(&input).await, v.check_serde(&input).await] {
            let errors = result.unwrap_err().into_fields().unwrap();
            let paths: Vec<_> = errors
                .iter()
                .map(|e| {
                    assert_eq!(e.namespace(), e.struct_namespace());
                    assert_eq!(e.code(), e.reason());
                    (e.namespace().as_str(), e.rule())
                })
                .collect();
            assert_eq!(paths, if fast { &expected[..1] } else { &expected[..] });
        }
    }
}

#[tokio::test]
async fn deepest_scope_keeps_all_indices_and_restores_parent_path() {
    let mut fields = json!({"name":{"type":"string","rules":["required"]}});
    let mut data = json!({"name":""});
    for _ in 0..32 {
        fields = json!({"rows":{"type":"array","fields":fields}});
        data = json!({"rows":[data]});
    }
    fields["z"] = json!({"rules":["required"]});
    let schema = Schema::from_json(json!({"fields":fields}).to_string()).unwrap();
    let errors = Validator::with_schema(schema)
        .check_map(&data)
        .await
        .unwrap_err()
        .into_fields()
        .unwrap();
    assert_eq!(errors.len(), 2);
    assert_eq!(
        errors[0].namespace().as_str(),
        format!("{}name", "rows[0].".repeat(32))
    );
    assert_eq!(errors[1].namespace().as_str(), "z");
}

#[tokio::test]
async fn rebasing_nested_aliases_keeps_codes_parameters_and_display_names() {
    #[derive(Validate)]
    struct Item {
        #[validate(alias = "title")]
        name: String,
    }
    #[derive(Validate)]
    struct Group {
        #[validate(dive(nested))]
        items: Vec<Item>,
    }
    #[derive(Validate)]
    struct Payload {
        #[validate(nested)]
        group: Group,
    }
    let v = Validator::new().alias("title", "required,min=3").unwrap();
    let data = Payload {
        group: Group {
            items: vec![
                Item {
                    name: String::new(),
                },
                Item { name: "a".into() },
            ],
        },
    };
    let errors = v.validate(&data).await.unwrap_err().into_fields().unwrap();
    assert_eq!(errors.len(), 3);
    for (e, (row, reason)) in errors.iter().zip([(0, "required"), (0, "min"), (1, "min")]) {
        assert_eq!(
            e.namespace().as_str(),
            format!("Payload.group.items[{row}].name")
        );
        assert_eq!(e.namespace(), e.struct_namespace());
        assert_eq!((e.field(), e.struct_field()), ("name", "name"));
        assert_eq!((e.rule(), e.code(), e.reason()), ("title", reason, reason));
        if reason == "min" {
            assert_eq!(e.params().iter().next().unwrap().1.to_string(), "3");
        }
        assert_eq!(&e.clone(), e);
    }
}

#[tokio::test]
async fn independent_unique_projections_preserve_declared_types_and_missing_keys() {
    let schema = Schema::from_yaml(
        r#"
fields:
  rows:
    type: array
    rules: [{unique: [tenant, profile.code]}, {unique: id}]
    fields:
      tenant: {type: uint}
      id: {type: int}
      profile:
        fields:
          code: {type: string}
      copy: {type: string, rules: [{eq_field: profile.code}]}
"#,
    )
    .unwrap();
    let v = Validator::with_schema(schema);
    let data = json!({"rows":[
        {"tenant":u64::MAX,"id":1,"profile":{"code":"A"},"copy":"A"},
        {"tenant":u64::MAX,"id":2,"profile":{"code":"A"},"copy":"B"},
        {"tenant":-1,"id":2,"profile":{"code":"C"},"copy":"C"},
        {"tenant":-1,"id":3,"profile":{"code":"C"},"copy":"C"}
    ]});
    for result in [v.check_map(&data).await, v.check_serde(&data).await] {
        let errors = result.unwrap_err().into_fields().unwrap();
        let actual: Vec<_> = errors
            .iter()
            .map(|e| (e.namespace().as_str(), e.rule()))
            .collect();
        assert_eq!(
            actual,
            [
                ("rows", "unique"),
                ("rows", "unique"),
                ("rows[1].copy", "eq_field"),
                ("rows[2].tenant", "type"),
                ("rows[3].tenant", "type")
            ]
        );
    }
    let data = json!({"rows":[{"tenant":1,"id":1},{"tenant":1,"id":2,"profile":{"code":null}}]});
    let errors = v.check_map(&data).await.unwrap_err().into_fields().unwrap();
    assert_eq!(errors[0].rule(), "unique");
}

#[tokio::test]
async fn wide_scopes_resume_at_the_next_unvisited_field() {
    let mut fields = json!({});
    let mut data = json!({});
    let mut expected = Vec::new();
    for i in 0..256 {
        let name = format!("f{i:03}");
        match i % 4 {
            0 => {
                fields[&name] = json!({"type":"array","fields":{"id":{"rules":"required"}}});
                data[&name] = json!([{"id":1}, {}]);
                expected.push(format!("{name}[1].id"));
            }
            1 => {
                fields[&name] = json!({"type":"array","fields":{}});
                data[&name] = json!([]);
            }
            2 => {
                fields[&name] = json!({"fields":{"n":{"rules":"required"}}});
                data[&name] = json!({});
                expected.push(format!("{name}.n"));
            }
            _ => {
                fields[&name] = json!({"rules":"required"});
                expected.push(name);
            }
        }
    }
    let schema = Schema::from_json(json!({"fields":fields}).to_string()).unwrap();
    for fast in [false, true] {
        let v = Validator::with_schema(Config::new().fail_fast(fast).bind(schema.clone()));
        for result in [v.check_map(&data).await, v.check_serde(&data).await] {
            let errors = result.unwrap_err().into_fields().unwrap();
            let actual: Vec<_> = errors.iter().map(|e| e.namespace().as_str()).collect();
            assert_eq!(actual, if fast { &expected[..1] } else { &expected[..] });
        }
    }
}
