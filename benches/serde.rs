//! End-to-end serialization and validation. Reuse the input and compiled schema.
use halo::validator::prelude::*;
use serde::Serialize;
use serde_json::json;
use std::{hint::black_box, time::Instant};

#[derive(Serialize)]
struct Payload {
    name: String,
    rows: Vec<Row>,
}

#[derive(Serialize)]
struct Row {
    id: u32,
    text: String,
    enabled: bool,
}

async fn measure<T: Serialize + Sync>(case: &str, value: &T, schema: &Validator, calls: u32) {
    schema.prepare().unwrap();
    schema.check_serde(value).await.unwrap();
    let n = if cfg!(debug_assertions) { 1 } else { calls };
    let start = Instant::now();
    for _ in 0..n {
        schema.check_serde(black_box(value)).await.unwrap();
    }
    println!(
        "{case} {:.1}",
        start.elapsed().as_nanos() as f64 / f64::from(n)
    );
}

fn validator(fields: serde_json::Value) -> Validator {
    Validator::with_schema(Schema::from_json(json!({"fields":fields}).to_string()).unwrap())
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    #[derive(Serialize)]
    struct Floats<T> {
        x: Vec<T>,
    }
    let array = validator(json!({"x":{"type":"array","rules":"min=1"}}));
    measure(
        "array/f32",
        &Floats {
            x: vec![1.25_f32; 100_000],
        },
        &array,
        16,
    )
    .await;
    measure(
        "array/f64",
        &Floats {
            x: vec![1.25_f64; 100_000],
        },
        &array,
        16,
    )
    .await;

    let simple = validator(json!({"name":{"type":"string","rules":"required"}}));
    let mut map = json!({"name":"halo"});
    measure("map/small", &map, &simple, 65536).await;
    for i in 0..4096 {
        map[format!("extra{i:04}")] = json!("x");
    }
    measure("map/extra", &map, &simple, 64).await;
    let payload = Payload {
        name: "halo".into(),
        rows: (1..=1024)
            .map(|id| Row {
                id,
                text: "x".repeat(64),
                enabled: false,
            })
            .collect(),
    };
    measure("rows/unused", &payload, &simple, 128).await;
    let id = json!({"type":"uint","rules":"required"});
    for (case, children) in [
        ("partial", json!({"id":id})),
        (
            "full",
            json!({"id":id,"text":{"type":"string","rules":"required"},"enabled":{"type":"boolean","rules":"required"}}),
        ),
    ] {
        let scoped = validator(
            json!({"name":{"type":"string","rules":"required"},"rows":{"type":"array","fields":children}}),
        );
        measure(&format!("rows/{case}"), &payload, &scoped, 128).await;
    }
    let dynamic = serde_json::to_value(&payload).unwrap();
    let keep =
        validator(json!({"name":{"type":"string"},"rows":{"type":"array","rules":"required"}}));
    measure("map/retained", &dynamic, &keep, 128).await;
}
