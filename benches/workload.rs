use halo::validator::prelude::*;
use serde::Serialize;
use std::{hint::black_box, time::Instant};

#[derive(Serialize, Validate)]
struct Import {
    #[validate(dive(nested))]
    rows: Vec<Row>,
}

#[derive(Serialize, Validate)]
struct Row {
    #[validate(nested)]
    address: Address,
    #[validate(dive(nested))]
    lines: Vec<Line>,
}

#[derive(Serialize, Validate)]
struct Address {
    #[validate(required)]
    city: String,
}

#[derive(Serialize, Validate)]
struct Line {
    #[validate(required)]
    sku: String,
}

const SCHEMA: &str = r#"
fields:
  rows:
    type: array
    fields:
      address:
        fields:
          city: {type: string, rules: [required]}
      lines:
        type: array
        fields:
          sku: {type: string, rules: [required]}
"#;

fn sample(invalid: bool) -> Import {
    let text = |s: &str| if invalid { String::new() } else { s.to_owned() };
    Import {
        rows: (0..128)
            .map(|_| Row {
                address: Address {
                    city: text("Shanghai"),
                },
                lines: (0..3).map(|_| Line { sku: text("ABC") }).collect(),
            })
            .collect(),
    }
}

async fn measure<F: Future<Output = Result<(), Error>>>(
    name: &str,
    expected: usize,
    check: impl Fn() -> F,
) {
    match check().await {
        Ok(()) => assert_eq!(expected, 0),
        Err(err) => assert_eq!(err.fields().unwrap().len(), expected),
    }
    let calls = if cfg!(debug_assertions) { 1 } else { 128 };
    let start = Instant::now();
    for _ in 0..calls {
        drop(black_box(check().await));
    }
    println!("{name} {}", start.elapsed().as_nanos() / calls);
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    println!("case ns/import");
    for (case, invalid, fast, count) in [
        ("valid", false, false, 0),
        ("all", true, false, 512),
        ("first", true, true, 1),
    ] {
        let payload = sample(invalid);
        let data = serde_json::to_value(&payload).unwrap();
        let v = Validator::with_schema(
            Config::new()
                .fail_fast(fast)
                .bind(Schema::from_yaml(SCHEMA).unwrap()),
        );
        measure(&format!("struct/{case}"), count, || {
            v.validate(black_box(&payload))
        })
        .await;
        measure(&format!("map/{case}"), count, || {
            v.check_map(black_box(&data))
        })
        .await;
        measure(&format!("serde/{case}"), count, || {
            v.check_serde(black_box(&payload))
        })
        .await;
    }

    let data = serde_json::json!({"rows": (1..=1024).map(|id|serde_json::json!({"id":id})).collect::<Vec<_>>()});
    for (case, rules) in [("flat", "[]"), ("projected", "[{unique: id}]")] {
        let schema = Schema::from_yaml(format!("fields:\n  rows:\n    type: array\n    rules: {rules}\n    fields:\n      id: {{type: int, rules: [required]}}")).unwrap();
        let validator = Validator::with_schema(schema);
        measure(&format!("map/{case}"), 0, || {
            validator.check_map(black_box(&data))
        })
        .await;
    }
}
