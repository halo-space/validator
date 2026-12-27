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

#[tokio::test]
async fn insensitive_choices_keep_unicode_and_original_diagnostics() {
    let v = Validator::new();
    for expression in ["oneofci(K,x)", "oneofci(a,b,c,d,e,f,g,h,K)"] {
        for _ in 0..3 {
            v.value(&"k", expression).await.unwrap();
        }
    }
    for count in [8, 9, 1024] {
        let mut choices = ["Red", "RED", "K", "İ", "ΟΣ", "Straße", "Σ", "Red"]
            .map(String::from)
            .to_vec();
        choices.extend((8..count).map(|i| format!("Code{i}")));
        let args = choices.join(",");
        let one = v.compile::<String>(format!("oneofci({args})")).unwrap();
        let none = v.compile::<String>(format!("noneofci({args})")).unwrap();
        for input in [
            "Red", "RED", "red", "K", "k", "i", "i\u{307}", "ΟΣ", "ος", "οσ", "STRASSE", "straße",
            "σ", "ς", "code8", "CoDe1023", "absent",
        ] {
            let needle = input.to_lowercase();
            let expected = choices
                .iter()
                .any(|candidate| candidate.to_lowercase() == needle);
            let input = input.to_owned();
            let positive = one.check(&input).await;
            let negative = none.check(&input).await;
            assert_eq!(positive.is_ok(), expected, "{input} / {count}");
            assert_eq!(negative.is_ok(), !expected, "{input} / {count}");
            let error = if expected { negative } else { positive }.unwrap_err();
            assert_eq!(
                error.fields().unwrap()[0].params().list("values").unwrap(),
                choices
            );
        }
    }
}

#[tokio::test]
async fn snapshots_survive_eviction_drop_and_copy_on_write() {
    let original = {
        let v = Validator::from(Config::new().cache(1))
            .alias("reserved", "noneofci(Root,ADMIN,Root)")
            .unwrap();
        let error = v.value(&"root", "reserved").await.unwrap_err();
        v.value(&"ok", "required").await.unwrap();
        error.into_fields().unwrap().remove(0)
    };
    let mut changed = original.params().clone();
    assert_eq!(&changed, original.params());
    assert_eq!(original.rule(), "reserved");
    assert_eq!(original.reason(), "noneofci");
    changed.insert_list("values", vec!["guest".into()]);
    changed.insert("name", "first");
    changed.insert_pairs("pairs", vec![("x".into(), "1".into())]);
    let mut next = changed.clone();
    next.insert("name", "second");
    let mut pairs = changed.clone();
    pairs.insert_pairs("pairs", vec![]);
    assert_eq!(next.text("name"), Some("second"));
    assert_eq!(changed.text("name"), Some("first"));
    assert_eq!(changed.pairs("pairs").unwrap()[0].0, "x");
    assert!(pairs.pairs("pairs").unwrap().is_empty());
    assert_eq!(changed.list("values").unwrap(), ["guest"]);
    assert_eq!(
        original.params().list("values").unwrap(),
        ["Root", "ADMIN", "Root"]
    );
    assert_eq!(original.params().iter().count(), 1);
    assert_eq!(format!("{:?}", Params::new()), "Params { values: {} }");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_choices_keep_separate_bound_indexes() {
    let v = std::sync::Arc::new(Validator::new());
    let mut tasks = Vec::new();
    for i in 0..16 {
        let v = v.clone();
        tasks.push(tokio::spawn(async move {
            let input = if i % 2 == 0 { "First" } else { "LAST" };
            let list = format!("oneofci(A,B,C,D,E,F,G,H,I,{input})");
            let other = if i % 2 == 0 { "last" } else { "first" };
            for _ in 0..16 {
                v.value(&input, &list).await.unwrap();
                let err = v.value(&other, &list).await.unwrap_err();
                assert_eq!(
                    err.fields().unwrap()[0]
                        .params()
                        .list("values")
                        .unwrap()
                        .last()
                        .unwrap(),
                    input
                );
            }
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }
}

#[tokio::test]
async fn insensitive_integer_choices_use_exact_signed_and_unsigned_candidates() {
    #[derive(Validate)]
    struct Codes {
        #[validate(oneofci(-2, 3))]
        signed: i32,
        #[validate(noneofci(1, 2))]
        unsigned: u64,
    }
    let v = Validator::new();
    v.validate(&Codes {
        signed: -2,
        unsigned: 3,
    })
    .await
    .unwrap();
    let errors = v
        .validate(&Codes {
            signed: 0,
            unsigned: 2,
        })
        .await
        .unwrap_err();
    let fields = errors.fields().unwrap();
    assert_eq!(fields.len(), 2);
    assert_eq!(fields[0].code(), "oneofci");
    assert_eq!(fields[1].code(), "noneofci");
    assert_eq!(fields[0].params().list("values").unwrap(), ["-2", "3"]);
    v.value(&i128::MIN, format!("oneofci({})", i128::MIN))
        .await
        .unwrap();
    let plan = v
        .compile::<u128>(format!("noneofci({})", u128::MAX))
        .unwrap();
    plan.check(&(u128::MAX - 1)).await.unwrap();
    assert!(plan.check(&u128::MAX).await.unwrap_err().is_failed());
    let schema = Schema::from_json(
        r#"{"fields":{
        "a":{"type":"int","rules":[{"oneofci":[-2,3]}]},
        "b":{"type":"uint","rules":"noneofci(1,2)"}
    }}"#,
    )
    .unwrap();
    let v = Validator::with_schema(schema);
    let ok = json!({"a":-2,"b":3});
    v.check_map(&ok).await.unwrap();
    v.check_serde(&ok).await.unwrap();
}

#[tokio::test]
async fn insensitive_choices_preflight_integer_candidates_before_skips() {
    let v = Validator::new();
    for rule in ["oneofci", "noneofci"] {
        let expr = format!("{rule}(1,nope)");
        assert_eq!(v.value(&"1", &expr).await.is_ok(), rule == "oneofci");
        assert!(matches!(
            v.compile::<i32>(&expr),
            Err(Error::InvalidRuleExpression { expression, .. }) if expression == rule
        ));
        assert!(matches!(
            v.value(&None::<u32>, format!("omitempty,{expr}")).await,
            Err(Error::InvalidRuleExpression { .. })
        ));
        let schema = Schema::from_json(
            json!({"fields":{"code":{"type":"uint","rules":format!("{rule}(1,-1)")}}}).to_string(),
        )
        .unwrap();
        assert!(matches!(
            Validator::with_schema(schema).prepare(),
            Err(Error::InvalidRuleExpression { .. })
        ));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn exact_choices_preserve_spelling_order_and_shared_dynamic_kinds() {
    let v = Validator::new();
    let list =
        "1,01,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32";
    let p = v
        .compile::<serde_json::Value>(format!("oneof({list})"))
        .unwrap();
    p.check(&json!(1)).await.unwrap();
    for _ in 0..3 {
        p.check(&json!("01")).await.unwrap();
        assert!(p.check(&json!("001")).await.unwrap_err().is_failed());
    }
    let list = (0..1024)
        .map(|i| format!("Code{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let args = format!("{list},重複,Code1,é,É");
    let one = v.compile::<String>(format!("oneof({args})")).unwrap();
    let none = v.compile::<String>(format!("noneof({args})")).unwrap();
    let mut tasks = Vec::new();
    for _ in 0..8 {
        let (one, none) = (one.clone(), none.clone());
        let args = args.clone();
        tasks.push(tokio::spawn(async move {
            for input in [
                "Code1023", "code1", "Code0", "重複", "É", "e\u{301}", "missing",
            ] {
                let found = args.split(',').any(|s| s == input);
                let a = one.check(&input.to_owned()).await;
                let b = none.check(&input.to_owned()).await;
                assert_eq!(a.is_ok(), found);
                assert_eq!(b.is_ok(), !found);
                let err = if found { b } else { a }.unwrap_err();
                assert_eq!(
                    err.fields().unwrap()[0]
                        .params()
                        .list("values")
                        .unwrap()
                        .join(","),
                    args
                );
            }
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }
}

#[tokio::test]
async fn bounded_text_counts_unicode_scalars_once() {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    struct Text(&'static str, AtomicUsize);
    impl Value for Text {
        fn kind(&self) -> Kind {
            Kind::String
        }
        fn required(&self) -> bool {
            true
        }
        fn len(&self) -> Option<usize> {
            self.1.fetch_add(1, Relaxed);
            Some(self.0.chars().count())
        }
    }
    let v = Validator::new();
    for rule in ["length(min=2,max=3)", "range(min=2,max=3)"] {
        for s in ["", "字", "字😀", "e\u{301}😀", "abcd"] {
            let input = Text(s, AtomicUsize::new(0));
            let expected = (2..=3).contains(&s.chars().count());
            assert_eq!(v.value(&input, rule).await.is_ok(), expected);
            assert_eq!(input.1.load(Relaxed), 1, "{rule} for {s:?}");
            assert_eq!(v.value(&s, rule).await.is_ok(), expected);
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn character_sets_match_scalar_scans_across_reuse_and_threads() {
    let v = Validator::from(Config::new().cache(1));
    let long: String = (0..4096)
        .map(|i| char::from_u32(0x4e00 + i).unwrap())
        .collect();
    for chars in [
        "",
        "好",
        "😀",
        "a",
        "a好",
        "ace",
        "éé😀",
        "0123456789abcdefZ",
        &long,
        &format!("A{long}😀"),
    ] {
        let yes = v
            .compile::<String>(format!("containsany(\"{chars}\")"))
            .unwrap();
        let no = v
            .compile::<String>(format!("excludesall(\"{chars}\")"))
            .unwrap();
        let mut tasks = Vec::new();
        for _ in 0..4 {
            let (yes, no, chars) = (yes.clone(), no.clone(), chars.to_owned());
            tasks.push(tokio::spawn(async move {
                for _ in 0..3 {
                    for text in [
                        "",
                        "a",
                        "A",
                        "Z",
                        "😀",
                        "e\u{301}",
                        "é",
                        "🫠",
                        "一",
                        "好",
                        "🦀".repeat(100).as_str(),
                        &format!("{}{}", "z".repeat(128), chars.chars().last().unwrap_or('!')),
                    ] {
                        let hit = text.chars().any(|c| chars.contains(c));
                        let value = text.to_owned();
                        let a = yes.check(&value).await;
                        let b = no.check(&value).await;
                        assert_eq!(a.is_ok(), hit, "{text:?}");
                        assert_eq!(b.is_ok(), !hit, "{text:?}");
                        let err = if hit { b } else { a }.unwrap_err();
                        assert_eq!(
                            err.fields().unwrap()[0].params().text("value"),
                            Some(chars.as_str())
                        );
                    }
                }
            }));
        }
        for task in tasks {
            task.await.unwrap();
        }
    }
}

#[tokio::test]
async fn text_rules_work_with_derive_and_dynamic_schema_types() {
    #[derive(Validate)]
    struct Record {
        #[validate(
            length(min = 2, max = 4),
            containsany(value = "🦀A"),
            excludesall(value = "xX")
        )]
        text: String,
    }
    let schema = Schema::from_json(
        r#"{"fields":{"text":{"rules":"length(min=2,max=4),containsany=🦀A,excludesall=xX"}}}"#,
    )
    .unwrap();
    let v = Validator::with_schema(schema);
    for (text, ok) in [
        ("A🦀", true),
        ("A", false),
        ("e\u{301}A", true),
        ("A🦀X", false),
        ("BBBB", false),
        ("ABCDE", false),
    ] {
        let data = json!({"text": text});
        for result in [
            v.validate(&Record { text: text.into() }).await,
            v.check_map(&data).await,
            v.check_serde(&data).await,
        ] {
            assert_eq!(result.is_ok(), ok, "{text}: {result:?}");
        }
    }
    for name in ["containsany", "excludesall"] {
        assert!(
            v.value(&42, format!("{name}=abc"))
                .await
                .unwrap_err()
                .is_failed()
        );
    }
}

#[tokio::test]
async fn case_plans_preserve_whole_string_unicode_mapping_and_original_params() {
    let v = Validator::new();
    let words = [
        "",
        "A",
        "a",
        "ß",
        "SS",
        "İ",
        "I",
        "i\u{307}",
        "K",
        "K",
        "Σ",
        "ΟΣ",
        "οσ",
        "ος",
        "ὈΔΥΣΣΕΎΣ",
        "ω",
        "𐐀",
        "É",
        "e\u{301}",
        "😊",
        "123",
    ];
    for expected in words {
        let eq = v
            .compile::<&str>(format!("eq_ignore_case='{expected}'"))
            .unwrap();
        let ne = v
            .compile::<&str>(format!("ne_ignore_case='{expected}'"))
            .unwrap();
        for actual in words {
            let same = actual.to_lowercase() == expected.to_lowercase();
            let result = eq.check(&actual).await;
            assert_eq!(result.is_ok(), same, "{actual} vs {expected}");
            assert_eq!(ne.check(&actual).await.is_ok(), !same);
            if let Err(Error::Failed(errors)) = result {
                assert_eq!(errors[0].params().text("value"), Some(expected));
            }
        }
        assert_eq!(
            v.value(&expected, "lowercase").await.is_ok(),
            !expected.is_empty() && expected == expected.to_lowercase()
        );
        assert_eq!(
            v.value(&expected, "uppercase").await.is_ok(),
            !expected.is_empty() && expected == expected.to_uppercase()
        );
    }
}

#[cfg(feature = "format")]
#[tokio::test]
async fn numeric_coordinates_and_checksums_keep_their_boundaries() {
    let v = Validator::new();
    for (rule, limit) in [("latitude", 90_f64), ("longitude", 180_f64)] {
        for n in [limit, -limit, limit.next_down(), -0.0, f64::MIN_POSITIVE] {
            v.value(&n, rule).await.unwrap();
        }
        for n in [
            limit.next_up(),
            -limit.next_up(),
            f64::NAN,
            f64::NEG_INFINITY,
            f64::INFINITY,
        ] {
            assert!(v.value(&n, rule).await.is_err());
        }
        assert!(v.value(&i128::MIN, rule).await.is_err());
        assert!(v.value(&u128::MAX, rule).await.is_err());
    }
    let checksum = v.compile::<u128>("luhn_checksum").unwrap();
    for n in (0..1000).chain([79927398713, 10000000116, u128::MAX]) {
        assert_eq!(
            checksum.check(&n).await.is_ok(),
            v.value(&n.to_string(), "luhn_checksum").await.is_ok(),
            "{n}"
        );
    }
    assert!(v.value(&-79927398713_i64, "luhn_checksum").await.is_err());
    for input in ["4624 7482 3324 9780", "4624748233249780"] {
        v.value(&input, "credit_card").await.unwrap();
    }
    for input in [
        "46 24748233249780",
        "4624 7482 3324 9780 ",
        "00000000000000000000",
    ] {
        assert!(v.value(&input, "credit_card").await.is_err());
    }
}

#[cfg(feature = "format")]
#[tokio::test]
async fn publication_identifiers_bound_lengths_and_keep_separator_limits() {
    let v = Validator::new();
    for (rule, valid, invalid) in [
        ("isbn10", "3-401 01319-X", "3-401 01319- X"),
        ("isbn13", "978 4-87311-368-5", "978 4-87311-368- 5"),
        ("isbn", "340101319X", "340101319x"),
        ("isbn", "9784873113685", "978487311368X"),
        ("issn", "1050-124X", "1050-124x"),
    ] {
        v.value(&valid, rule).await.unwrap();
        assert!(v.value(&invalid, rule).await.is_err());
    }
    for text in [
        "97848731136851",
        "----340101319X",
        "978487311368😀",
        "9784873113685-----",
    ] {
        assert!(v.value(&text, "isbn").await.is_err());
    }
}

#[tokio::test]
async fn utf8_length_bounds_match_scalar_counts_on_all_input_routes() {
    let v = Validator::new();
    let negative = format!("lt={}", i128::MIN);
    // The same literal is a valid signed number but never a valid length.
    assert!(v.value(&0i128, &negative).await.unwrap_err().is_failed());
    for s in [
        "",
        "a",
        "é",
        "汉",
        "😀",
        "e\u{301}",
        "aé汉😀",
        &"汉😀".repeat(4096),
    ] {
        let n = s.chars().count();
        for (rule, pass) in [
            (format!("min={n}"), true),
            (format!("max={n}"), true),
            (format!("length(exact={n})"), true),
            (format!("range(min={n},max={n})"), true),
            (format!("gt={n}"), false),
            (format!("lt={n}"), false),
            (format!("gte={}", n + 1), false),
            (format!("lte={}", n + 1), true),
            (format!("gt={}", i128::MAX), false),
            ("lt=0".to_owned(), false),
            (negative.clone(), false),
            ("min=3".to_owned(), n >= 3),
            ("max=64".to_owned(), n <= 64),
        ] {
            let fields = json!({"fields":{"text":{"type":"string","rules":rule}}});
            let schema = Validator::with_schema(Schema::from_json(fields.to_string()).unwrap());
            let input = json!({"text":s});
            for result in [
                v.value(&s, &rule).await,
                v.value(&s.to_owned(), &rule).await,
                v.value(&Some(s), &rule).await,
                v.value(&input["text"], &rule).await,
                schema.check_map(&input).await,
                schema.check_serde(&input).await,
            ] {
                if rule == negative {
                    assert!(
                        matches!(result, Err(Error::InvalidRuleExpression { .. })),
                        "{result:?}"
                    );
                    continue;
                }
                assert_eq!(result.is_ok(), pass, "{rule} for {n} scalars: {result:?}");
                if let Err(err) = result {
                    assert!(err.fields().is_some(), "{err:?}");
                }
            }
        }
    }
}
