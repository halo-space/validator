//! End-to-end serialization and validation. Reuse the input and compiled schema.
use halo::validator::prelude::*;
use serde::{Serialize, Serializer, ser::SerializeMap};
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

struct Keys;

impl Serialize for Keys {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(10_000))?;
        for i in 0..10_000 {
            map.serialize_entry(&(f64::from(i) + 0.25), &1)?;
        }
        map.end()
    }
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
    struct Data<T> {
        x: T,
    }
    let array = validator(json!({"x":{"type":"array","rules":"min=1"}}));
    measure(
        "array/f32",
        &Data {
            x: vec![1.25_f32; 100_000],
        },
        &array,
        16,
    )
    .await;
    measure(
        "array/f64",
        &Data {
            x: vec![1.25_f64; 100_000],
        },
        &array,
        16,
    )
    .await;

    #[derive(Serialize)]
    struct Batch {
        rows: Vec<f32>,
        note: &'static str,
    }
    let batch = Batch {
        rows: vec![1.25; 100_000],
        note: "ok",
    };
    for (name, rule) in [
        ("array/sibling/none", "required"),
        ("array/sibling/presence", "required_with=rows"),
        ("array/sibling/length", "required_if(rows=100000)"),
    ] {
        let schema = validator(json!({
            "rows":{"type":"array","rules":"min=1"},
            "note":{"type":"string","rules":rule}
        }));
        measure(name, &batch, &schema, 16).await;
    }
    let dynamic = validator(json!({"x":{"rules":"min=1"}}));
    measure(
        "array/f32/dynamic",
        &Data {
            x: vec![1.25_f32; 100_000],
        },
        &dynamic,
        16,
    )
    .await;
    let keyed = validator(json!({"x":{"type":"object","rules":"min=1"}}));
    measure("map/f64/10000", &Data { x: Keys }, &keyed, 32).await;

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
