use halo::validator::prelude::*;
use serde_json::{Value as Json, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::Relaxed},
};

#[derive(Default)]
struct Calls {
    preflight: AtomicUsize,
    checks: AtomicUsize,
}

struct Observed(Arc<Calls>);

impl Rule for Observed {
    fn validate_params(&self, _: &Field<'_>) -> Result<(), Error> {
        self.0.preflight.fetch_add(1, Relaxed);
        Ok(())
    }

    async fn check(&self, f: &Field<'_>) -> Result<bool, Error> {
        tokio::task::yield_now().await;
        self.0.checks.fetch_add(1, Relaxed);
        Ok(f.value().required())
    }
}

#[tokio::test]
async fn compiled_handles_survive_eviction_and_share_only_configuration() {
    let calls = Arc::new(Calls::default());
    let v = Validator::from(Config::new().cache(1))
        .rule("observed", Observed(calls.clone()))
        .unwrap()
        .alias("title", "observed,length(min=2)")
        .unwrap();
    let plan: Compiled<String> = v.compile("title").unwrap();
    assert_eq!(calls.preflight.load(Relaxed), 1);
    assert_eq!(calls.checks.load(Relaxed), 0);
    v.compile::<u32>("min=2").unwrap();
    let before = v.stats();
    plan.check(&"valid".to_owned()).await.unwrap();
    assert_eq!(v.stats(), before);
    drop(v);
    let copy = plan.clone();
    let ok = tokio::spawn(async move { copy.check(&"valid".to_owned()).await });
    let e = plan.check(&String::new()).await.unwrap_err();
    ok.await.unwrap().unwrap();
    let fields = e.fields().unwrap();
    assert_eq!(fields.len(), 2);
    assert_eq!(fields[0].namespace().as_str(), "$value");
    assert_eq!(fields[0].rule(), "title");
    assert_eq!(fields[1].reason(), "length");
    assert_eq!(fields[1].params().text("min"), Some("2"));
    assert_eq!(calls.preflight.load(Relaxed), 1);
    assert_eq!(calls.checks.load(Relaxed), 3);
}

#[test]
fn startup_rejects_bad_rules_even_in_skippable_branches() {
    let v = Validator::new().alias("bad", "required|gte=abc").unwrap();
    assert!(matches!(
        v.compile::<String>("missing"),
        Err(Error::UnknownRule { .. })
    ));
    assert!(matches!(
        v.compile::<String>("eq_field=other"),
        Err(Error::MissingFieldContext { .. })
    ));
    for expr in [
        "bad",
        "omitempty,min=-1",
        "range(min=10,max=1)",
        "required(a=1)",
    ] {
        assert!(
            matches!(
                v.compile::<Option<u32>>(expr),
                Err(Error::InvalidRuleExpression { .. })
            ),
            "{expr}"
        );
    }
    // The expression cache is shared across types, semantic checks are per input type.
    v.compile::<i32>("min=-1").unwrap();
    assert!(v.compile::<u32>("min=-1").is_err());
    #[cfg(feature = "format")]
    assert!(matches!(
        v.compile::<String>("regex=["),
        Err(Error::InvalidRuleExpression { .. })
    ));
}

#[tokio::test]
async fn dynamic_preflight_follows_input_and_handles_do_not_need_cache() {
    let v = Validator::from(Config::new().cache(0));
    let plan = v.compile::<Json>("min=2").unwrap();
    plan.check(&json!("ok")).await.unwrap();
    assert!(plan.check(&json!(1)).await.unwrap_err().is_failed());
    assert!(matches!(
        plan.check(&json!(false)).await,
        Err(Error::InvalidRuleExpression { .. })
    ));
    assert_eq!(v.stats().compiled_misses, 1);
    assert_eq!(v.stats().compiled_hits, 0);
    plan.check(&json!(2.0)).await.unwrap();
}

#[tokio::test]
async fn prepare_checks_schema_and_warms_enabled_cache() {
    assert!(matches!(
        Validator::new().prepare(),
        Err(Error::MissingSchema)
    ));
    let broken = Schema::from_yaml("fields:\n  age: {type: uint, rules: [{min: -1}]}").unwrap();
    assert!(matches!(
        Validator::with_schema(broken).prepare(),
        Err(Error::InvalidRuleExpression { .. })
    ));
    let schema =
        Schema::from_yaml("fields:\n  enabled: {type: boolean, rules: [observed]}").unwrap();
    for capacity in [0, 1] {
        let calls = Arc::new(Calls::default());
        let config = Config::new().schema_cache(capacity);
        let v = Validator::with_schema(config.bind(schema.clone()));
        assert!(matches!(v.prepare(), Err(Error::UnknownRule { .. })));
        let v = v.rule("observed", Observed(calls.clone())).unwrap();
        v.prepare().unwrap();
        assert_eq!(calls.preflight.load(Relaxed), 1);
        assert_eq!(calls.checks.load(Relaxed), 0);
        let data = json!({"enabled":false});
        v.check_map(&data).await.unwrap();
        v.check_serde(&data).await.unwrap();
        assert_eq!(
            calls.preflight.load(Relaxed),
            if capacity == 0 { 3 } else { 1 }
        );
        assert_eq!(calls.checks.load(Relaxed), 2);
        assert_eq!(v.stats().schema_hits, if capacity == 0 { 0 } else { 2 });
    }
}

#[tokio::test]
async fn repeated_aliases_preflight_and_execute_each_custom_occurrence() {
    let calls = Arc::new(Calls::default());
    let v = Validator::new()
        .rule("observed", Observed(calls.clone()))
        .unwrap()
        .alias("leaf", "observed,min=2")
        .unwrap()
        .alias("pair", "leaf,leaf")
        .unwrap()
        .alias("outer", "pair,required")
        .unwrap();
    for _ in 0..3 {
        let errors = v
            .value(&"", "outer")
            .await
            .unwrap_err()
            .into_fields()
            .unwrap();
        assert_eq!(
            errors
                .iter()
                .map(|e| (e.rule(), e.reason()))
                .collect::<Vec<_>>(),
            [
                ("outer", "observed"),
                ("outer", "min"),
                ("outer", "observed"),
                ("outer", "min"),
                ("outer", "required")
            ]
        );
    }
    assert_eq!(calls.preflight.load(Relaxed), 6);
    assert_eq!(calls.checks.load(Relaxed), 6);
}

#[tokio::test]
async fn alias_branches_keep_omit_and_alternative_boundaries() {
    for fast in [false, true] {
        let v = Validator::from(Config::new().fail_fast(fast))
            .alias("maybe", "omitempty,min=3")
            .unwrap()
            .alias("outer", "maybe,required")
            .unwrap()
            .alias("branch", "min=3|eq=ok")
            .unwrap()
            .alias("choice", "branch,required")
            .unwrap();
        v.value(&"", "outer,required").await.unwrap();
        v.value(&"", "maybe|required,required").await.unwrap();
        v.value(&"ok", "choice").await.unwrap();
        v.value(&"x", "choice|required").await.unwrap();
        let err = v.value(&"x", "choice").await.unwrap_err();
        let first = &err.fields().unwrap()[0];
        assert_eq!((first.rule(), first.reason()), ("choice", "min|eq"));
    }
}

#[tokio::test]
async fn dynamic_dive_preflights_each_selected_element_before_short_circuiting() {
    #[derive(Validate)]
    struct Rows {
        #[validate(dive(omitempty, eq = "oops"))]
        items: Vec<Json>,
        #[validate(dive(keys(required), values(omitempty, alias = "broken")))]
        entries: std::collections::BTreeMap<String, Json>,
    }
    for fast in [false, true] {
        let v = Validator::from(Config::new().fail_fast(fast))
            .alias("broken", "required|eq=oops")
            .unwrap();
        let rows = Rows {
            items: vec![json!("oops"), json!(0)],
            entries: [("x".into(), json!(false))].into(),
        };
        v.partial(&rows, ["items[0]"]).await.unwrap();
        for path in ["items", "items[1]", r#"entries["x"]"#] {
            assert!(
                matches!(
                    v.partial(&rows, [path]).await,
                    Err(Error::InvalidRuleExpression { .. })
                ),
                "{path}"
            );
        }
    }
}

#[tokio::test]
async fn dive_preflight_precedes_checks_without_repeating_static_or_dynamic_work() {
    #[derive(Validate)]
    struct Rows {
        #[validate(dive(observed, eq = "oops"))]
        items: Vec<Json>,
        #[validate(dive(observed))]
        strings: Vec<String>,
    }
    let calls = Arc::new(Calls::default());
    let v = Validator::from(Config::new().fail_fast(true))
        .rule("observed", Observed(calls.clone()))
        .unwrap();
    let mut rows = Rows {
        items: vec![json!(0)],
        strings: vec!["s".into(); 3],
    };
    assert!(matches!(
        v.validate(&rows).await,
        Err(Error::InvalidRuleExpression { .. })
    ));
    assert_eq!(calls.checks.load(Relaxed), 0);
    calls.preflight.store(0, Relaxed);
    rows.items = vec![json!("oops"); 2];
    v.validate(&rows).await.unwrap();
    // One type preflight per collection and one concrete preflight per dynamic item.
    assert_eq!(calls.preflight.load(Relaxed), 4);
    assert_eq!(calls.checks.load(Relaxed), 5);
}

#[tokio::test]
async fn nested_dive_preflights_only_the_current_dynamic_item() {
    #[derive(Validate)]
    struct Matrix {
        #[validate(dive(dive(omitempty, oneofci("x", "y"))))]
        cells: Vec<Vec<Json>>,
    }
    let v = Validator::new();
    let matrix = Matrix {
        cells: vec![vec![json!("X"), json!(null)], vec![json!(0)]],
    };
    v.partial(&matrix, ["cells[0]"]).await.unwrap();
    assert!(matches!(
        v.validate(&matrix).await,
        Err(Error::InvalidRuleExpression { expression, .. }) if expression == "oneofci"
    ));
}

#[tokio::test]
async fn schema_comparisons_require_bounds_during_binding() {
    for rule in ["gt", "gte", "lt", "lte"] {
        for expr in [
            rule.to_owned(),
            format!("required|{rule}"),
            "outer".to_owned(),
        ] {
            let schema =
                Schema::from_json(json!({"fields":{"x":{"rules":expr}}}).to_string()).unwrap();
            let config = Config::new()
                .alias("inner", format!("omitempty,{rule}"))
                .unwrap()
                .alias("outer", "required|inner")
                .unwrap();
            let v = Validator::with_schema(config.bind(schema));
            for result in [
                v.prepare(),
                v.check_map(&json!({})).await,
                v.check_serde(&json!({"x":1})).await,
            ] {
                assert!(
                    matches!(result, Err(Error::InvalidRuleExpression {ref expression,ref reason})
                    if expression == rule && reason.contains("value")),
                    "{expr}: {result:?}"
                );
            }
        }
        Validator::new()
            .compile::<std::time::SystemTime>(rule)
            .unwrap();
    }

    let schema =
        Schema::from_yaml("fields:\n  rows:\n    type: array\n    fields:\n      x: {rules: gt}")
            .unwrap();
    assert!(matches!(
        Validator::with_schema(schema).prepare(),
        Err(Error::InvalidRuleExpression { .. })
    ));
    let schema = Schema::from_json(r#"{"fields":{"x":{"rules":"gt=0,lte=10"}}}"#).unwrap();
    let v = Validator::with_schema(schema);
    v.prepare().unwrap();
    v.check_map(&json!({"x":5})).await.unwrap();
    assert!(v.check_map(&json!({"x":0})).await.unwrap_err().is_failed());
}
