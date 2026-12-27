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

const DECIMAL_TIE: f32 = 2_097_152.0 + 0.25;

#[tokio::test]
async fn json_f32_value_uses_the_wire_decimal_for_comparisons() {
    #[derive(Validate, serde::Serialize)]
    struct Rate {
        #[validate(eq = "2097152.2")]
        n: f32,
    }
    // Both neighboring decimal spellings round to the same binary f32.
    // Rust Display and the JSON encoder choose different spellings here.
    let input = Rate { n: DECIMAL_TIE };
    let wire = serde_json::to_string(&input).unwrap();
    assert_eq!(wire, r#"{"n":2097152.2}"#);
    let v = Validator::with_schema(
        Schema::from_json(r#"{"fields":{"n":{"type":"float","rules":"eq=2097152.2"}}}"#).unwrap(),
    );
    v.validate(&input).await.unwrap();
    v.check_map(&serde_json::from_str(&wire).unwrap())
        .await
        .unwrap();
    v.check_serde(&input).await.unwrap();
}

async fn check_float_keys<T: serde::Serialize + Copy + Sync>(numbers: &[T], invalid: &[T]) {
    use serde::ser::{Serialize, SerializeMap, Serializer};

    struct Pair<T>(T, Option<String>);
    impl<T: Serialize> Serialize for Pair<T> {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut map = serializer.serialize_map(None)?;
            map.serialize_entry(&self.0, &true)?;
            if let Some(key) = &self.1 {
                map.serialize_entry(key, &false)?;
            }
            map.end()
        }
    }

    let empty = Validator::with_schema(Schema::from_json(r#"{"fields":{}}"#).unwrap());
    for &n in invalid {
        assert!(matches!(
            empty.check_serde(&Pair(n, None)).await,
            Err(Error::InvalidData { .. })
        ));
    }
    for &n in numbers {
        let key = serde_json::to_string(&n).unwrap();
        let input = Pair(n, None);
        let data = serde_json::from_str(&serde_json::to_string(&input).unwrap()).unwrap();
        let schema = json!({"fields":{(key.clone()):{"rules":"required"}}});
        let v = Validator::with_schema(Schema::from_json(schema.to_string()).unwrap());
        v.check_map(&data).await.unwrap();
        v.check_serde(&input).await.unwrap();
        for validator in [&v, &empty] {
            assert!(
                matches!(
                    validator.check_serde(&Pair(n, Some(key.clone()))).await,
                    Err(Error::InvalidData {reason}) if reason.contains("duplicate")
                ),
                "{key}"
            );
        }
    }
}

#[tokio::test]
async fn json_f32_keys_match_wire_names_and_detect_duplicates() {
    check_float_keys(
        &[
            1e-6_f32,
            1e13,
            -0.0,
            DECIMAL_TIE,
            f32::from_bits(1),
            f32::MIN,
            f32::MIN_POSITIVE,
            f32::MAX,
        ],
        &[f32::NAN, f32::INFINITY, f32::NEG_INFINITY],
    )
    .await;
}

#[tokio::test]
async fn json_f64_keys_match_wire_names_and_detect_duplicates() {
    check_float_keys(
        &[
            0.0_f64,
            -0.0,
            1e-6,
            1e16,
            3e23,
            -1.0123221e-27,
            f64::from_bits(1),
            f64::MIN_POSITIVE,
            f64::MIN,
            f64::MAX,
        ],
        &[f64::NAN, f64::INFINITY, f64::NEG_INFINITY],
    )
    .await;
}

#[tokio::test]
async fn json_equal_decimals_match_across_float_widths() {
    #[derive(serde::Serialize)]
    struct Pair {
        left: f32,
        right: f64,
    }
    let v = Validator::with_schema(
        Schema::from_json(
            r#"{"fields":{"left":{"type":"float","rules":"eq_field=right"},"right":{"type":"float"}}}"#,
        )
        .unwrap(),
    );

    // The workspace enables arbitrary_precision. Run these pairs in the
    // isolated default consumer too, where JSON parsing differs by one ULP.
    for left in [
        3e23_f32,
        -1.0123221e-27,
        -1.2762222e30,
        DECIMAL_TIE,
        -0.0,
        f32::from_bits(1),
        f32::MIN,
        f32::MAX,
    ] {
        let decimal = serde_json::to_string(&left).unwrap();
        let right = decimal.parse::<f64>().unwrap();
        let pair = Pair { left, right };
        let wire = serde_json::to_string(&pair).unwrap();
        v.check_map(&serde_json::from_str(&wire).unwrap())
            .await
            .unwrap();
        v.check_serde(&pair).await.unwrap();

        // Keep exact comparisons. A neighboring f64 must still fail.
        let next = Pair {
            left,
            right: right.next_up(),
        };
        let error = v.check_serde(&next).await.unwrap_err();
        assert_eq!(error.fields().unwrap()[0].rule(), "eq_field");
    }
}

#[tokio::test]
async fn json_numeric_bounds_match_decimal_rules_without_tolerance() {
    #[derive(serde::Serialize)]
    struct Input {
        n: f64,
    }
    // Use literal JSON. Passing the schema through json! would round the
    // parameter before Schema::from_json could see its original spelling.
    for decimal in ["3e23", "-1.0123221e-27", "-1.2762222e30"] {
        let n = decimal.parse::<f64>().unwrap();
        for (rule, below, above) in [
            ("eq", false, false),
            ("min", false, true),
            ("max", true, false),
        ] {
            for rules in [
                format!(r#"[{{"{rule}":{decimal}}}]"#),
                format!(r#""{rule}={decimal}""#),
            ] {
                let schema = Schema::from_json(format!(
                    r#"{{"fields":{{"n":{{"type":"float","rules":{rules}}}}}}}"#
                ))
                .unwrap();
                let v = Validator::with_schema(schema);
                for (value, pass) in [(n.next_down(), below), (n, true), (n.next_up(), above)] {
                    for result in [
                        v.check_serde(&Input { n: value }).await,
                        v.check_map(&json!({"n":value})).await,
                    ] {
                        if pass {
                            result.unwrap();
                        } else {
                            assert_eq!(result.unwrap_err().fields().unwrap()[0].rule(), rule);
                        }
                    }
                }
            }
        }
    }
}
