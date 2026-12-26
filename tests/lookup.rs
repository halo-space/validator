use halo::validator::prelude::*;
use serde_json::json;
use std::{
    collections::BTreeMap,
    fmt,
    sync::atomic::{AtomicUsize, Ordering},
};

#[tokio::test]
async fn skipped_map_is_scanned_once_and_unknowns_keep_input_order() {
    static CALLS: AtomicUsize = AtomicUsize::new(0);

    #[derive(PartialEq, Eq, PartialOrd, Ord)]
    struct Key(u32);
    impl fmt::Display for Key {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            CALLS.fetch_add(1, Ordering::Relaxed);
            write!(f, "{}", self.0)
        }
    }
    impl Value for Key {
        fn kind(&self) -> Kind {
            Kind::Other
        }
        fn required(&self) -> bool {
            true
        }
    }

    #[derive(Validate)]
    struct Data {
        #[validate(dive(keys(required), values(required)))]
        entries: BTreeMap<Key, String>,
    }
    let value = Data {
        entries: (0..128).map(|i| (Key(i), String::new())).collect(),
    };
    let v = Validator::new();
    let mut paths = (0..128)
        .rev()
        .map(|i| format!("entries[\"{i}\"]"))
        .collect::<Vec<_>>();
    paths.push("entries".into());
    v.except(&value, &paths).await.unwrap();
    assert_eq!(CALLS.load(Ordering::Relaxed), 128);
    CALLS.store(0, Ordering::Relaxed);
    v.except(&value, ["entries", r#"entries["1"]"#, r#"entries["0"]"#])
        .await
        .unwrap();
    assert_eq!(CALLS.load(Ordering::Relaxed), 2);
    paths.insert(4, r#"entries["999"]"#.into());
    paths.push(r#"entries["-1"]"#.into());
    assert!(
        matches!(v.except(&value, paths).await, Err(Error::UnknownField {field}) if field == r#"entries["999"]"#)
    );
}

#[tokio::test]
async fn overlapping_maps_keep_escaped_keys_and_nested_branches_separate() {
    #[derive(Validate)]
    struct Inner {
        #[validate(dive(keys(required), values(required)))]
        items: BTreeMap<String, String>,
    }
    #[derive(Validate)]
    struct Outer {
        #[validate(dive(keys(required), values(nested)))]
        items: BTreeMap<String, Inner>,
    }
    let inner = |key: &str| Inner {
        items: BTreeMap::from([(key.into(), String::new()), ("x".into(), String::new())]),
    };
    let value = Outer {
        items: BTreeMap::from([("α.\"\\".into(), inner("a.b]")), ("α".into(), inner("b"))]),
    };
    let mut paths = vec![
        "items",
        r#"items["α.\"\\"]"#,
        r#"items["α.\"\\"].items["x"]"#,
        r#"items["α.\"\\"].items["a.b]"]"#,
        r#"items["α"].items["x"]"#,
        r#"items["α"].items["b"]"#,
    ];
    let v = Validator::new();
    v.except(&value, &paths).await.unwrap();
    paths.reverse();
    v.except(&value, &paths).await.unwrap();
    paths.rotate_left(1);
    v.except(&value, &paths).await.unwrap();
    for bad in [
        r#"items["α"].items["a.b]"]"#,
        r#"items["α"].items["x"].unknown"#,
        r#"items["α"].items["x"]bad"#,
    ] {
        paths.push(bad);
        assert!(
            matches!(v.except(&value,&paths).await,Err(Error::UnknownField{field}) if field == bad)
        );
        paths.pop();
    }
}

#[tokio::test]
async fn integer_sets_keep_original_parameters_and_separate_numeric_kinds() {
    let v = Validator::new();
    for (rule, rejected) in [("oneof", 9), ("noneof", 2)] {
        let plan = v.compile::<i128>(format!("{rule}=3 02 2 -1 3")).unwrap();
        let err = plan.check(&rejected).await.unwrap_err();
        let field = &err.fields().unwrap()[0];
        assert_eq!(
            field.params().list("values").unwrap(),
            ["3", "02", "2", "-1", "3"]
        );
        assert_eq!(field.rule(), rule);
    }
    let min = format!("oneof={}", i128::MIN);
    let max = format!("oneof={}", u128::MAX);
    for _ in 0..2 {
        v.value(&i128::MIN, &min).await.unwrap();
        assert!(matches!(
            v.value(&1_u128, &min).await,
            Err(Error::InvalidRuleExpression { .. })
        ));
        v.value(&u128::MAX, &max).await.unwrap();
        assert!(matches!(
            v.value(&1_i128, &max).await,
            Err(Error::InvalidRuleExpression { .. })
        ));
        v.value(&u128::MAX.to_string(), &max).await.unwrap();
    }
    for expr in [
        "oneof=1 bad worse",
        "noneof=1 bad worse",
        "required|oneof=1 bad worse",
    ] {
        assert!(
            matches!(v.compile::<u32>(expr),Err(Error::InvalidRuleExpression{reason,..}) if reason.contains("'bad'"))
        );
    }
}

struct Siblings;
impl Rule for Siblings {
    async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
        let first = field.sibling("a").unwrap();
        tokio::task::yield_now().await;
        assert!(field.sibling("not_declared").is_none());
        for key in ["b", "c", "d", "e", "f", "g", "a"] {
            if field.sibling(key).unwrap().int() != first.int() {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

#[tokio::test]
async fn wide_rows_borrow_future_siblings_and_reset_between_items() {
    let schema = Schema::from_yaml(
        r#"
fields:
  rows:
    type: array
    fields:
      a: {type: int, rules: [siblings, {eq_field: nested.id}]}
      b: {type: int}
      c: {type: int}
      d: {type: int}
      e: {type: int}
      f: {type: int}
      g: {type: int}
      nested:
        fields:
          id: {type: int}
"#,
    )
    .unwrap();
    let row = |n| json!({"a":n,"b":n,"c":n,"d":n,"e":n,"f":n,"g":n,"nested":{"id":n}});
    for fast in [true, false] {
        let config = Config::new()
            .fail_fast(fast)
            .rule("siblings", Siblings)
            .unwrap();
        let v = Validator::with_schema(config.bind(schema.clone()));
        let mut data = json!({"rows":[row(1),row(2),row(3)]});
        v.check_map(&data).await.unwrap();
        data["rows"][1]["g"] = json!(1);
        data["rows"][2]["nested"]["id"] = json!(2);
        let err = v.check_map(&data).await.unwrap_err();
        let fields = err.fields().unwrap();
        assert_eq!(fields.len(), if fast { 1 } else { 2 });
        assert_eq!(fields[0].namespace().as_str(), "rows[1].a");
        assert_eq!(fields[0].rule(), "siblings");
        if !fast {
            assert_eq!(fields[1].rule(), "eq_field");
        }
    }
}
