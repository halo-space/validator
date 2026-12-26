// Downstream serde_json settings must remain under the consumer's control.
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Input {
    Decimal(f64),
    Empty(()),
}

#[test]
fn untagged_decimal_keeps_default_serde_behavior() {
    let value: Input = serde_json::from_str("0.1").unwrap();
    assert!(matches!(value, Input::Decimal(0.1)));
}

#[test]
fn ordinary_json_numbers_keep_their_accessors() {
    use halo::validator::prelude::*;
    use serde_json::json;
    let integer = json!(12);
    assert_eq!(integer.int(), Some(12));
    assert_eq!(integer.uint(), Some(12));
    assert_eq!(integer.float(), Some(12.0));
    assert_eq!(integer.number(), Some(Number::Int(12)));
    assert_eq!(
        json!(u64::MAX).number(),
        Some(Number::Uint(u64::MAX.into()))
    );
    assert_eq!(json!(0.5).number(), Some(Number::Float(0.5)));
}

#[tokio::test]
async fn ignored_integers_keep_the_consumers_json_range() {
    use halo::validator::prelude::*;
    #[derive(serde::Serialize)]
    struct Data {
        name: &'static str,
        extra: u128,
    }
    let schema = Schema::from_json(r#"{"fields":{"name":{"rules":"required"}}}"#).unwrap();
    let v = Validator::with_schema(schema);
    v.check_serde(&Data {
        name: "ok",
        extra: u64::MAX.into(),
    })
    .await
    .unwrap();
    assert!(matches!(
        v.check_serde(&Data {
            name: "ok",
            extra: u128::MAX
        })
        .await,
        Err(Error::InvalidData { .. })
    ));
}
