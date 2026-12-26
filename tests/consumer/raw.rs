use halo::validator::prelude::*;
use serde::Serialize;
use serde_json::json;

#[tokio::test]
async fn json_raw_rejects_duplicates_at_every_level() {
    use serde_json::value::RawValue;
    #[derive(Serialize)]
    struct Envelope<'a> {
        name: &'static str,
        payload: [&'a RawValue; 1],
    }
    let v = Validator::with_schema(
        Schema::from_json(r#"{"fields":{"name":{"rules":"required"}}}"#).unwrap(),
    );
    for text in [
        r#"{"name":"","name":"ok"}"#,
        r#"{"name":"ok","name":""}"#,
        r#"{"name":"ok","items":[{"a":1,"\u0061":2}]}"#,
    ] {
        let raw = RawValue::from_string(text.into()).unwrap();
        for result in [
            v.check_serde(&raw).await,
            v.check_serde(&Envelope {
                name: "ok",
                payload: [&raw],
            })
            .await,
        ] {
            assert!(
                matches!(result, Err(Error::InvalidData{ref reason}) if reason.contains("duplicate")),
                "{result:?}"
            );
        }
    }
    let raw = RawValue::from_string(r#"{"name":"ok","items":[{"a":1},{"a":2}]}"#.into()).unwrap();
    v.check_serde(&raw).await.unwrap();
    v.check_serde(&Envelope {
        name: "ok",
        payload: [&raw],
    })
    .await
    .unwrap();
    v.check_serde(&json!({"name":"ok","$serde_json::private::RawValue":"plain text"}))
        .await
        .unwrap();
}

#[tokio::test]
async fn json_raw_shares_the_outer_serialization_depth_budget() {
    use serde_json::value::RawValue;
    let v = Validator::with_schema(Schema::from_json(r#"{"fields":{}}"#).unwrap());
    #[derive(Serialize)]
    struct Container<'a> {
        data: Option<[&'a RawValue; 1]>,
    }
    let input = |depth| {
        RawValue::from_string(format!("{}0{}", "[".repeat(depth), "]".repeat(depth))).unwrap()
    };
    v.check_serde(&Container {
        data: Some([&input(10)]),
    })
    .await
    .unwrap();
    assert!(matches!(
        v.check_serde(&Container {data: Some([&input(124)])}).await,
        Err(Error::InvalidData { reason }) if reason.contains("depth")
    ));
}
