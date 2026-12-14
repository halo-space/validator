use halo::validator::prelude::*;
use serde::Serialize;
use serde_json::json;

#[derive(Validate, Serialize)]
struct Node {
    #[validate(required)]
    label: String,
    #[validate(dive(nested))]
    children: Vec<Node>,
}

fn tree(levels: usize) -> Node {
    let leaf = Node {
        label: "leaf".into(),
        children: vec![],
    };
    (0..levels).fold(leaf, |node, _| Node {
        label: "parent".into(),
        children: vec![node],
    })
}

fn depth_error(result: Result<(), Error>) {
    assert!(
        matches!(result,Err(Error::InvalidData{ref reason}) if reason.contains("depth")),
        "{result:?}"
    );
}

#[tokio::test]
async fn recursion_budget_is_per_branch_and_resets_for_each_run() {
    let v = Validator::from(Config::new().depth(1).cache(0));
    let mut root = tree(1);
    root.children.extend((0..64).map(|_| tree(0)));
    v.validate(&root).await.unwrap();
    root.children[0] = tree(1);
    depth_error(v.validate(&root).await);
    depth_error(v.partial(&root, ["children[0].children[0].label"]).await);
    depth_error(v.except(&root, ["label"]).await);
    depth_error(v.filter(&root, |_| true).await);
    v.partial(&root, ["children[1].label"]).await.unwrap();
    v.except(&root, ["children[0]"]).await.unwrap();
    v.filter(&root, |p| p.as_str() != "children[0]")
        .await
        .unwrap();
    v.validate(&tree(1)).await.unwrap();
}

#[tokio::test]
async fn only_present_children_consume_the_root_budget() {
    #[derive(Validate)]
    struct Root {
        #[validate(nested)]
        child: Option<Node>,
    }
    let v = Validator::from(Config::new().depth(0));
    v.validate(&Root { child: None }).await.unwrap();
    v.validate(&tree(0)).await.unwrap();
    depth_error(
        v.validate(&Root {
            child: Some(tree(0)),
        })
        .await,
    );
}

#[tokio::test]
async fn default_and_hard_limit_stop_recursive_trees() {
    for config in [Config::new(), Config::new().depth(usize::MAX)] {
        let v = Validator::from(config);
        v.validate(&tree(32)).await.unwrap();
        depth_error(v.validate(&tree(33)).await);
        depth_error(v.validate(&tree(256)).await);
    }
}

fn schema_text(depth: usize, ty: &str) -> String {
    let mut fields = r#"{"label":{"type":"string","rules":["required"]}}"#.to_owned();
    for _ in 0..depth {
        fields = format!(r#"{{"child":{{"type":"{ty}","fields":{fields}}}}}"#);
    }
    format!(r#"{{"fields":{fields}}}"#)
}

#[tokio::test]
async fn schema_limits_cover_arrays_before_preflight_or_serialization() {
    for ty in ["object", "array"] {
        for capacity in [0, 1] {
            let schema = Schema::from_json(schema_text(2, ty)).unwrap();
            let bound = |depth| {
                Validator::with_schema(
                    Config::new()
                        .depth(depth)
                        .cache(capacity)
                        .bind(schema.clone()),
                )
            };
            let v = bound(1);
            assert!(
                matches!(v.prepare(), Err(Error::InvalidSchema { reason }) if reason.contains("depth") && reason.ends_with("at 'child.child'"))
            );
            assert!(matches!(
                v.check_map(&json!({})).await,
                Err(Error::InvalidSchema { .. })
            ));
            assert!(matches!(
                v.check_serde(&f64::NAN).await,
                Err(Error::InvalidSchema { .. })
            ));
            let v = bound(2);
            v.prepare().unwrap();
            let data = if ty == "array" {
                json!({"child":[{"child":[{"label":"ok"}]}]})
            } else {
                json!({"child":{"child":{"label":"ok"}}})
            };
            v.check_map(&data).await.unwrap();
            v.check_serde(&data).await.unwrap();
        }
    }
}

#[tokio::test]
async fn deep_schema_is_rejected_before_validation() {
    for ty in ["object", "array"] {
        let schema = Schema::from_json(schema_text(32, ty)).unwrap();
        let v = Validator::with_schema(schema);
        v.prepare().unwrap();
        let mut data = json!({"label":"ok"});
        for _ in 0..32 {
            data = if ty == "array" {
                json!({"child":[data]})
            } else {
                json!({"child":data})
            };
        }
        v.check_map(&data).await.unwrap();
        v.check_serde(&data).await.unwrap();
        assert!(matches!(
            Schema::from_json(schema_text(33, ty)),
            Err(Error::InvalidSchema { reason }) if reason.contains(&vec!["child"; 33].join("."))
        ));
        assert!(matches!(
            Schema::from_yaml(schema_text(40, ty)),
            Err(Error::InvalidSchema { .. })
        ));
    }
}

#[tokio::test]
async fn serde_limits_apply_before_ignoring_undeclared_fields() {
    let v = Validator::with_schema(Schema::from_json(r#"{"fields":{}}"#).unwrap());
    v.check_serde(&tree(32)).await.unwrap();
    depth_error(v.check_serde(&tree(256)).await);
}

#[test]
fn very_deep_input_stops_in_both_parsers() {
    let source = schema_text(2048, "object");
    assert!(matches!(
        Schema::from_json(&source),
        Err(Error::InvalidSchema { .. })
    ));
    assert!(matches!(
        Schema::from_yaml(&source),
        Err(Error::InvalidSchema { .. })
    ));
}

#[tokio::test]
async fn serde_stops_a_recursive_serializer_before_stack_exhaustion() {
    struct Loop;
    impl Serialize for Loop {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.serialize_some(self)
        }
    }
    let v = Validator::with_schema(Schema::from_json(r#"{"fields":{}}"#).unwrap());
    depth_error(v.check_serde(&Loop).await);
}

#[tokio::test]
async fn depth_diagnostics_keep_the_full_path_in_every_selection_mode() {
    #[derive(Validate)]
    struct Root {
        #[validate(dive(keys(required), values(nested)))]
        groups: std::collections::BTreeMap<String, Node>,
    }

    let root = Root {
        groups: [(String::from("a.\"b"), tree(2))].into(),
    };
    let path = r#"groups["a.\"b"].children[0].children[0]"#;
    for fast in [false, true] {
        let v = Validator::from(Config::new().depth(2).fail_fast(fast));
        for result in [
            v.validate(&root).await,
            v.partial(&root, [path]).await,
            v.except(&root, [r#"groups["a.\"b"].label"#]).await,
            v.filter(&root, |_| true).await,
        ] {
            let Err(Error::InvalidData { reason }) = result else {
                panic!("expected depth error, got {result:?}")
            };
            assert!(reason.ends_with(&format!("at '{path}'")), "{reason}");
        }
    }
}

#[tokio::test]
async fn recursive_optional_rows_reuse_storage_without_losing_indices() {
    #[derive(Validate)]
    struct Branch {
        #[validate(dive(nested))]
        children: Vec<Option<Branch>>,
    }
    let root = Branch {
        children: vec![
            None,
            Some(Branch {
                children: vec![None, Some(Branch { children: vec![] })],
            }),
        ],
    };
    Validator::new().validate(&root).await.unwrap();
    let limited = Validator::from(Config::new().depth(1));
    assert!(matches!(
        limited.validate(&root).await,
        Err(Error::InvalidData { reason }) if reason.contains("children[1].children[1]")
    ));
}
