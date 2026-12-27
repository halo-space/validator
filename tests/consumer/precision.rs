use halo::validator::prelude::*;
use serde::Serialize;
use serde_json::{Value as Json, json};

#[tokio::test]
async fn json_wide_integers_compare_and_project_exactly() {
    let v = Validator::new();
    for (a, b) in [
        ("18446744073709551616", "18446744073709551617"),
        ("-9223372036854775810", "-9223372036854775809"),
        (
            "340282366920938463463374607431768211454",
            "340282366920938463463374607431768211455",
        ),
    ] {
        let data: Json = serde_json::from_str(&format!("[{a},{b}]")).unwrap();
        v.value(&data, "unique").await.unwrap();
        v.value(&data[1], format!("gt={a},eq={b}")).await.unwrap();
        assert!(matches!(
            v.value(&data[1], format!("eq={a}")).await,
            Err(Error::Failed(_))
        ));
        let schema = Schema::from_json(
            r#"{"fields":{"rows":{"type":"array","fields":{"id":{}},"rules":"unique(id)"}}}"#,
        )
        .unwrap();
        let scoped = Validator::with_schema(schema);
        let rows = json!({"rows":[{"id":data[0]},{"id":data[1]}]});
        scoped.check_map(&rows).await.unwrap();
        scoped.check_serde(&rows).await.unwrap();
        assert!(matches!(
            scoped
                .check_map(&json!({"rows":[{"id":data[0]},{"id":data[0]}]}))
                .await,
            Err(Error::Failed(_))
        ));
    }
}

#[tokio::test]
async fn json_wide_declared_integer_fields_keep_their_sign_and_precision() {
    let schema = Schema::from_json(
        r#"{"fields":{
        "min":{"type":"int","rules":[{"eq":-170141183460469231731687303715884105728}]},
        "max":{"type":"uint","rules":[{"eq":340282366920938463463374607431768211455}]},
        "lower":{"type":"uint"},"upper":{"type":"uint","rules":"gt_field=lower"}
    }}"#,
    )
    .unwrap();
    let v = Validator::with_schema(schema);
    v.prepare().unwrap();
    #[derive(Serialize)]
    struct Limits {
        min: i128,
        max: u128,
        lower: u128,
        upper: u128,
    }
    let data = Limits {
        min: i128::MIN,
        max: u128::MAX,
        lower: u64::MAX.into(),
        upper: u128::from(u64::MAX) + 1,
    };
    v.check_serde(&data).await.unwrap();
    v.check_map(&serde_json::to_value(&data).unwrap())
        .await
        .unwrap();
}

#[tokio::test]
async fn json_out_of_range_is_invalid_input_even_with_omitempty() {
    let v = Validator::new();
    let schema = Validator::with_schema(
        Schema::from_json(r#"{"fields":{"x":{"rules":"omitempty,max=1"}}}"#).unwrap(),
    );
    for text in [
        "1e400",
        "-1e400",
        "340282366920938463463374607431768211456",
        "-170141183460469231731687303715884105729",
    ] {
        let x: Json = serde_json::from_str(text).unwrap();
        for result in [
            v.value(&x, "required").await,
            v.value(&x, "omitempty,max=1").await,
            v.value(&json!([x]), "unique").await,
            schema.check_map(&json!({"x":x})).await,
        ] {
            assert!(
                matches!(result, Err(Error::InvalidData { .. })),
                "{text}: {result:?}"
            );
        }
    }
}

#[tokio::test]
async fn json_number_families_and_composite_keys_remain_exact() {
    let first = u128::from(u64::MAX) + 1;
    assert_eq!(json!(first).float(), None);
    assert_eq!(json!(12).float(), Some(12.0));
    assert_eq!(json!(0.5).float(), Some(0.5));
    for n in [u128::from(u64::MAX), first, u128::MAX] {
        let value = json!(n);
        assert_eq!(value.number(), Some(Number::Uint(n)));
        assert_eq!(Some(value).number(), Some(Number::Uint(n)));
    }
    assert_eq!(json!(i128::MIN).number(), Some(Number::Int(i128::MIN)));
    let schema = Schema::from_json(r#"{"fields":{"rows":{"type":"array","fields":{"id":{},"group":{"type":"string"}},"rules":"unique(group,id)"}}}"#).unwrap();
    let v = Validator::with_schema(schema);
    let rows = |id: Json| json!({"rows":[{"id":first,"group":"a"},{"id":id,"group":"a"}]});
    v.check_map(&rows(json!(first + 1))).await.unwrap();
    assert!(matches!(
        v.check_map(&rows(json!(first))).await,
        Err(Error::Failed(_))
    ));
    let overflow: Json = serde_json::from_str("1e400").unwrap();
    assert!(matches!(
        v.check_map(&rows(overflow)).await,
        Err(Error::InvalidData { .. })
    ));
}

#[tokio::test]
async fn arbitrary_precision_rejects_overflow_inside_unselected_arrays() {
    let v = Validator::with_schema(Schema::from_json(r#"{"fields":{}}"#).unwrap());
    for n in ["1e400", "340282366920938463463374607431768211456"] {
        let value: Json = serde_json::from_str(&format!(r#"{{"ignored":[{{"n":{n}}}]}}"#)).unwrap();
        assert!(matches!(
            v.check_serde(&value).await,
            Err(Error::InvalidData { .. })
        ));
    }
    v.check_serde(&json!({"ignored":[u128::MAX, i128::MIN]}))
        .await
        .unwrap();
}

#[tokio::test]
async fn json_out_of_range_precedes_object_type_errors_at_root_and_in_arrays() {
    let schema = Schema::from_json(r#"{"fields":{"rows":{"type":"array","fields":{}}}}"#).unwrap();
    for fast in [false, true] {
        let v = Validator::with_schema(Config::new().fail_fast(fast).bind(schema.clone()));
        for text in [
            "1e400",
            "-1e400",
            "340282366920938463463374607431768211456",
            "-170141183460469231731687303715884105729",
        ] {
            let n: Json = serde_json::from_str(text).unwrap();
            for data in [json!({"rows":[{},n]}), n] {
                for result in [v.check_map(&data).await, v.check_serde(&data).await] {
                    assert!(
                        matches!(result, Err(Error::InvalidData { .. })),
                        "{data}: {result:?}"
                    );
                }
            }
        }
        for data in [json!(42), json!({"rows":[{},42]})] {
            let err = v.check_map(&data).await.unwrap_err();
            assert_eq!(err.fields().unwrap()[0].rule(), "type");
        }
    }
}

#[tokio::test]
async fn json_invalid_condition_target_keeps_its_input_error() {
    let v = Validator::with_schema(
        Schema::from_json(r#"{"fields":{"a":{"rules":"required_if(z=1)"},"z":{}}}"#).unwrap(),
    );
    let data: Json = serde_json::from_str(r#"{"z":1e999}"#).unwrap();
    assert!(matches!(
        v.check_map(&data).await,
        Err(Error::InvalidData { .. })
    ));
}

#[tokio::test]
async fn selected_fields_reject_invalid_json_dependencies() {
    #[derive(Validate)]
    struct Invoice {
        amount: Json,
        #[validate(required_without("amount"))]
        reason: String,
    }
    let v = Validator::new();
    for raw in ["1e400", "340282366920938463463374607431768211456"] {
        let invoice = Invoice {
            amount: serde_json::from_str(raw).unwrap(),
            reason: String::new(),
        };
        for result in [
            v.validate(&invoice).await,
            v.partial(&invoice, ["reason"]).await,
        ] {
            assert!(matches!(result, Err(Error::InvalidData { .. })));
        }
    }
}
