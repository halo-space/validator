use halo::validator::prelude::*;
use serde::Serialize;
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;

fn invalid<T>(result: Result<T, Error>) {
    assert!(matches!(result, Err(Error::InvalidRuleExpression { .. })));
}

#[derive(Validate, Serialize)]
struct Label {
    #[validate(length(exact = 3, unit = "bytes"))]
    name: String,
}

#[tokio::test]
async fn bytes_agree_across_derive_compiled_and_schema_inputs() {
    let v = Validator::new();
    let expr = r#"length(exact=3,unit="bytes")"#;
    let plan = v.compile::<String>(expr).unwrap();
    let schema = Schema::from_yaml(
        "fields:\n  name:\n    type: string\n    rules: [{length: {unit: bytes, exact: 3}}]",
    )
    .unwrap();
    let schema = Validator::with_schema(schema);
    schema.prepare().unwrap();
    for name in ["", "a", "abc", "中", "é", "e\u{301}", "🇨🇳", "👨‍👩‍👧‍👦"] {
        let input = Label { name: name.into() };
        let data = json!({"name":name});
        let results = [
            v.validate(&input).await,
            v.value(&name, expr).await,
            plan.check(&input.name).await,
            schema.check_map(&data).await,
            schema.check_serde(&input).await,
        ];
        for result in results {
            if name.len() == 3 {
                result.unwrap();
            } else {
                let errors = result.unwrap_err().into_fields().unwrap();
                assert_eq!(errors[0].code(), "length");
                assert_eq!(errors[0].params().text("unit"), Some("bytes"));
            }
        }
    }
}

#[test]
fn explicit_units_reject_non_strings_and_bad_limits_at_preflight() {
    let v = Validator::new();
    for unit in ["chars", "bytes", "graphemes"] {
        let rule = format!("length(unit={unit},min=1)");
        invalid(v.compile::<Vec<u8>>(&rule));
        invalid(v.compile::<Option<&[u8]>>(&rule));
        invalid(v.compile::<[u32; 1]>(&rule));
        invalid(v.compile::<BTreeMap<u32, u32>>(&rule));
        invalid(v.compile::<i32>(&rule));
        invalid(v.compile::<std::net::IpAddr>(&rule));
    }
    for expr in [
        "length(unit=bytes)",
        "length(unit=byte,max=3)",
        "length(unit=BYTES,max=3)",
        "length(unit=bytes,min=-1)",
        "length(unit=chars,exact=-1)",
        "length(unit=bytes,max=-1)",
        "length(unit=bytes,max=170141183460469231731687303715884105728)",
        "length(unit=chars,max=1.5)",
        "length(unit=chars,exact=1,min=0)",
        "length(unit=bytes,min=3,max=2)",
        "length(unit=bytes,max=1,unit=chars)",
        "length(unit='',min=1)",
        "omitempty,length(unit=bad,min=1)",
        "required|length(unit=bad,max=2)",
    ] {
        invalid(v.compile::<Option<String>>(expr));
        invalid(v.compile::<Json>(expr));
    }
}

#[tokio::test]
async fn explicit_units_respect_dynamic_kinds_absence_and_early_stops() {
    let v = Validator::new();
    let rule = "length(max=1,unit=bytes)";
    let plan = v.compile::<Json>(rule).unwrap();
    plan.check(&Json::Null).await.unwrap();
    plan.check(&json!("a")).await.unwrap();
    for data in [json!([]), json!({}), json!(1), json!(true)] {
        invalid(plan.check(&data).await);
    }
    assert!(matches!(
        plan.check(&json!("中")).await,
        Err(Error::Failed(_))
    ));
    plan.check(&json!("")).await.unwrap();
    let schema = Validator::with_schema(
        Schema::from_json(r#"{"fields":{"a":{"rules":"length(min=1,unit=chars)"}}}"#).unwrap(),
    );
    schema.prepare().unwrap();
    schema.check_map(&json!({"a":"中"})).await.unwrap();
    invalid(schema.check_serde(&json!({"a":[1]})).await);

    #[derive(Validate)]
    struct Bad {
        #[validate(omitempty, length(max = 3, unit = "bytes"))]
        missing: Option<Vec<u8>>,
        #[validate(dive(length(min = 1, unit = "chars")))]
        rows: Vec<i32>,
    }
    let bad = Bad {
        missing: None,
        rows: vec![],
    };
    for key in ["missing", "rows"] {
        invalid(v.partial(&bad, [key]).await);
    }
    let v = v.alias("bad", "length(unit=wrong,min=1)").unwrap();
    invalid(v.value(&None::<String>, "omitempty,required|bad").await);
    for ty in ["object", "array", "int", "boolean"] {
        let schema =
            Schema::from_json(json!({"fields":{"names":{"type":ty,"rules":rule}}}).to_string())
                .unwrap();
        invalid(Validator::with_schema(schema).prepare());
    }
}

#[tokio::test]
async fn nested_alias_and_dive_keep_units_and_paths() {
    #[derive(Validate)]
    struct Input {
        #[validate(nested)]
        title: Label,
        #[validate(dive(brief))]
        names: Vec<Option<String>>,
        #[validate(dive(
            keys(length(min = 2, unit = "bytes")),
            values(length(max = 1, unit = "chars"))
        ))]
        tags: BTreeMap<String, String>,
    }
    let v = Validator::new()
        .alias("brief", "length(min=1,max=3,unit=bytes)")
        .unwrap();
    let data = Input {
        title: Label { name: "中".into() },
        names: vec![
            None,
            Some("中".into()),
            Some("🚀".into()),
            Some(String::new()),
        ],
        tags: BTreeMap::from([("中".into(), "字".into()), ("x".into(), "hi".into())]),
    };
    let errors = v.validate(&data).await.unwrap_err().into_fields().unwrap();
    assert_eq!(errors.len(), 4);
    assert_eq!(errors[0].rule(), "brief");
    assert_eq!(errors[0].reason(), "length");
    assert_eq!(errors[0].struct_namespace().as_str(), "Input.names[2]");
    assert_eq!(errors[1].struct_namespace().as_str(), "Input.names[3]");
    assert_eq!(
        errors
            .iter()
            .map(|e| e.params().text("unit").unwrap())
            .collect::<Vec<_>>(),
        ["bytes", "bytes", "bytes", "chars"]
    );
    v.partial(&data, ["title", "names[1]"]).await.unwrap();
    v.value(&"中", "length(max=1,unit=bytes)|length(exact=1,unit=chars)")
        .await
        .unwrap();
}

#[tokio::test]
async fn bounds_and_legacy_rules_keep_their_domains() {
    let v = Validator::new();
    let text = "👨‍👩‍👧‍👦";
    v.value(&text, "length(exact=7),min=7,max=7,range(min=7,max=7)")
        .await
        .unwrap();
    v.value(
        &text,
        "length(exact=7,unit=chars),length(unit=bytes,min=25,max=25)",
    )
    .await
    .unwrap();
    v.value(&vec![text], "length(exact=1)").await.unwrap();
    v.value(&-2_i32, "length(min=-3,max=-1)").await.unwrap();
    for unit in ["chars", "bytes"] {
        v.value(&"", format!("length(exact=0,unit={unit})"))
            .await
            .unwrap();
        v.value(&text, format!("length(max={},unit={unit})", i128::MAX))
            .await
            .unwrap();
        assert!(matches!(
            v.value(&text, format!("length(min={},unit={unit})", i128::MAX))
                .await,
            Err(Error::Failed(_))
        ));
        invalid(v.compile::<String>(format!(
            "length(min={},max={},unit={unit})",
            i128::MAX,
            i128::MAX - 1
        )));
    }
}

#[tokio::test]
async fn messages_expose_explicit_units_and_keep_default_wording() {
    use halo::validator::i18n;
    let v = Validator::new();
    let errors = v
        .validate(&Label {
            name: "hello".into(),
        })
        .await
        .unwrap_err()
        .into_fields()
        .unwrap();
    assert_eq!(
        i18n::en().render(&errors)[0].text,
        "name length in UTF-8 bytes must be exactly 3"
    );
    assert_eq!(
        i18n::zh_cn().render(&errors)[0].text,
        "name的 UTF-8 字节数必须等于3"
    );
    for (expr, en, zh) in [
        ("length(max=1)", "length must be at most 1", "长度不能大于1"),
        (
            "length(max=1,unit=chars)",
            "Unicode scalar values must be at most 1",
            "Unicode 标量值数量不能大于1",
        ),
        (
            "length(min=8,unit=bytes)",
            "UTF-8 bytes must be at least 8",
            "UTF-8 字节数不能小于8",
        ),
        (
            "length(min=1,max=2,unit=bytes)",
            "UTF-8 bytes must be between 1 and 2",
            "UTF-8 字节数必须在1到2之间",
        ),
        #[cfg(feature = "graphemes")]
        (
            "length(exact=1,unit=graphemes)",
            "grapheme clusters must be exactly 1",
            "字素簇数量必须等于1",
        ),
    ] {
        let err = v
            .value(&"abc", expr)
            .await
            .unwrap_err()
            .into_fields()
            .unwrap();
        assert!(i18n::en().render(&err)[0].text.ends_with(en));
        assert!(i18n::zh_cn().render(&err)[0].text.ends_with(zh));
    }
}

#[cfg(not(feature = "graphemes"))]
#[tokio::test]
async fn missing_graphemes_feature_is_a_configuration_error() {
    fn unavailable<T>(result: Result<T, Error>) {
        let Err(Error::InvalidRuleExpression { reason, .. }) = result else {
            panic!("the feature must be checked before validation");
        };
        assert!(reason.contains("graphemes") && reason.contains("feature"));
    }
    let rule = "length(max=1,unit=graphemes)";
    let v = Validator::new().alias("short", rule).unwrap();
    unavailable(v.compile::<String>(rule));
    unavailable(v.value(&None::<String>, "omitempty,short").await);
    let schema = Schema::from_json(json!({"fields":{"name":{"rules":rule}}}).to_string()).unwrap();
    unavailable(Validator::with_schema(schema).prepare());
}

#[cfg(feature = "graphemes")]
#[tokio::test]
async fn unicode_boundaries_agree_across_units_and_check_modes() {
    let v = Validator::new();
    for (text, bytes, chars, clusters) in [
        ("", 0, 0, 0),
        ("中", 3, 1, 1),
        ("é", 2, 1, 1),
        ("e\u{301}", 3, 2, 1),
        ("\r\n", 2, 2, 1),
        ("🇨🇳", 8, 2, 1),
        ("👍🏽", 8, 2, 1),
        ("👨‍👩‍👧‍👦", 25, 7, 1),
        ("e\u{301}🇨🇳a", 12, 5, 3),
    ] {
        for (unit, n) in [("chars", chars), ("bytes", bytes), ("graphemes", clusters)] {
            for bounds in [
                format!("exact={n}"),
                format!("min={n},max={n}"),
                format!("min={n}"),
                format!("max={n}"),
                format!("max={}", i128::MAX),
            ] {
                v.value(&text, format!("length(unit={unit},{bounds})"))
                    .await
                    .unwrap();
            }
            for bounds in [
                format!("exact={}", n + 1),
                format!("min={}", n + 1),
                format!("min={}", i128::MAX),
            ] {
                assert!(matches!(
                    v.value(&text, format!("length(unit={unit},{bounds})"))
                        .await,
                    Err(Error::Failed(_))
                ));
            }
            if n != 0 {
                assert!(matches!(
                    v.value(&text, format!("length(unit={unit},max={})", n - 1))
                        .await,
                    Err(Error::Failed(_))
                ));
            }
        }
    }
}

#[cfg(feature = "graphemes")]
#[tokio::test]
async fn graphemes_agree_on_array_items_and_reused_plans() {
    #[derive(Validate, Serialize)]
    struct Input {
        #[validate(dive(length(exact = 1, unit = "graphemes")))]
        names: Vec<String>,
    }
    let schema = Schema::from_json(
        r#"{"fields":{"names":{"type":"array","items":{
        "type":"string","rules":[{"length":{"exact":1,"unit":"graphemes"}}]
    }}}}"#,
    )
    .unwrap();
    let v = Validator::with_schema(schema)
        .alias("one", "length(unit=graphemes,exact=1)")
        .unwrap();
    v.prepare().unwrap();
    let plan = v.compile::<String>("one").unwrap();
    let mut input = Input {
        names: vec!["👨‍👩‍👧‍👦".into(), "e\u{301}".into()],
    };
    v.validate(&input).await.unwrap();
    v.check_map(&json!(input)).await.unwrap();
    v.check_serde(&input).await.unwrap();
    input.names[1].push('a');
    let (ok, bad) = tokio::join!(plan.check(&input.names[0]), plan.check(&input.names[1]));
    ok.unwrap();
    assert!(matches!(bad, Err(Error::Failed(_))));
    for result in [
        v.validate(&input).await,
        v.check_map(&json!(input)).await,
        v.check_serde(&input).await,
    ] {
        let errors = result.unwrap_err().into_fields().unwrap();
        assert_eq!(errors.len(), 1);
        assert!(errors[0].struct_namespace().as_str().ends_with("names[1]"));
        assert_eq!(errors[0].params().text("unit"), Some("graphemes"));
    }
}

#[tokio::test]
async fn custom_value_only_uses_the_exposed_text_for_explicit_units() {
    struct Text;
    impl Value for Text {
        fn kind(&self) -> Kind {
            Kind::String
        }
        fn required(&self) -> bool {
            true
        }
        fn string(&self) -> Option<std::borrow::Cow<'_, str>> {
            Some("é".into())
        }
        fn len(&self) -> Option<usize> {
            Some(42)
        }
    }
    let v = Validator::new();
    v.value(
        &Text,
        "length(exact=42),length(exact=1,unit=chars),length(exact=2,unit=bytes)",
    )
    .await
    .unwrap();
    assert!(matches!(
        v.value(&Text, "length(exact=1)").await,
        Err(Error::Failed(_))
    ));
}
