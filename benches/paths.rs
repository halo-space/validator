//! Explicit array items, flattened keys and paths observed by extensions.
use halo::validator::prelude::*;
use serde::Serialize;
use std::{collections::BTreeMap, hint::black_box, time::Instant};

#[derive(Serialize)]
struct Row {
    id: u64,
    extra: String,
}

#[derive(Validate)]
struct Flat {
    #[serde(flatten)]
    #[validate(dive(keys(required), values(required)))]
    labels: BTreeMap<String, String>,
}

#[derive(Validate)]
struct Outer {
    #[serde(flatten)]
    #[validate(nested)]
    inner: Flat,
}

#[derive(Validate)]
struct Item {
    #[serde(rename = "wireID")]
    #[validate(reject)]
    id: u64,
}

#[derive(Validate)]
struct Request {
    #[validate(dive(nested))]
    rows: Vec<Item>,
}

struct Reject(bool);
impl Rule for Reject {
    async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
        if self.0 {
            black_box(field.namespace());
        }
        Ok(false)
    }
}

async fn measure(
    name: &str,
    calls: u32,
    failures: usize,
    check: impl AsyncFn() -> Result<(), Error>,
) {
    match check().await {
        Ok(()) => assert_eq!(failures, 0),
        Err(error) => assert_eq!(error.fields().unwrap().len(), failures),
    }
    let calls = if cfg!(debug_assertions) { 1 } else { calls };
    let mut times = [0; if cfg!(debug_assertions) { 1 } else { 7 }];
    for time in &mut times {
        let start = Instant::now();
        for _ in 0..calls {
            drop(black_box(check().await));
        }
        *time = start.elapsed().as_nanos() / u128::from(calls);
    }
    times.sort_unstable();
    println!("{name} {}", times[times.as_slice().len() / 2]);
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    #[derive(Serialize)]
    struct Batch {
        rows: Vec<Row>,
    }
    let data = Batch {
        rows: (0..2000)
            .map(|id| Row {
                id,
                extra: "x".repeat(4096),
            })
            .collect(),
    };
    let json = serde_json::to_value(&data).unwrap();
    println!("case ns/call");
    for (label, rows) in [
        (
            "fields",
            r#"{"type":"array","fields":{"id":{"type":"uint","rules":"min=0"}}}"#,
        ),
        (
            "items",
            r#"{"items":{"fields":{"id":{"type":"uint","rules":"min=0"}}}}"#,
        ),
    ] {
        let schema = Schema::from_json(format!(r#"{{"fields":{{"rows":{rows}}}}}"#)).unwrap();
        let v = Validator::with_schema(schema);
        measure(&format!("serde/{label}"), 12, 0, async || {
            v.check_serde(black_box(&data)).await
        })
        .await;
        measure(&format!("json/{label}"), 24, 0, async || {
            v.check_map(black_box(&json)).await
        })
        .await;
    }
    let v = Validator::new();
    let input = Outer {
        inner: Flat {
            labels: (0..20_000)
                .map(|i| (format!("k{i:05}"), "x".to_owned()))
                .collect(),
        },
    };
    measure("flat/single", 4, 0, async || {
        v.partial(&input.inner, [r#"labels["k01234"]"#]).await
    })
    .await;
    measure("flat/nested", 4, 0, async || {
        v.partial(&input, [r#"inner.labels["k01234"]"#]).await
    })
    .await;

    let input = Request {
        rows: (0..2000).map(|id| Item { id }).collect(),
    };
    for (name, read) in [("errors/silent", false), ("errors/path", true)] {
        let v = Validator::new().rule("reject", Reject(read)).unwrap();
        measure(name, 8, input.rows.len(), async || {
            v.validate(black_box(&input)).await
        })
        .await;
    }
}
