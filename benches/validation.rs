use criterion::{Criterion, criterion_group, criterion_main};
use halo::validator::prelude::*;
use serde_json::json;
use std::hint::black_box;
use std::sync::Arc;

#[derive(Validate)]
struct BenchItem {
    #[validate(required, length(min = 3))]
    name: String,
}

#[derive(Validate)]
struct BenchPayload {
    #[validate(nested)]
    item: BenchItem,
    #[validate(dive(required, length(min = 3)))]
    tags: Vec<String>,
}

#[derive(Validate)]
struct Batch {
    #[validate(dive(nested))]
    rows: Vec<BenchItem>,
}

fn validation(c: &mut Criterion) {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let validator = Validator::new();
    #[cfg(feature = "format")]
    c.bench_function("value/email", |bench| {
        bench.iter(|| {
            runtime
                .block_on(validator.value(black_box(&"user@example.com"), "email"))
                .unwrap()
        })
    });
    c.bench_function("value/required", |bench| {
        bench.iter(|| {
            runtime
                .block_on(validator.value(black_box(&"value"), "required"))
                .unwrap()
        })
    });

    let compiled = validator.compile::<&str>("required").unwrap();
    c.bench_function("value/required_compiled", |bench| {
        bench.iter(|| {
            runtime
                .block_on(compiled.check(black_box(&"value")))
                .unwrap()
        })
    });

    #[cfg(feature = "format")]
    {
        let schema =
            Schema::from_yaml("fields:\n  email:\n    type: string\n    rules:\n      - email\n")
                .expect("benchmark schema must parse");
        let schema_validator = Validator::with_schema(schema);
        let data = json!({"email": "user@example.com"});
        c.bench_function("schema/check_map_cached", |bench| {
            bench.iter(|| {
                runtime
                    .block_on(schema_validator.check_map(black_box(&data)))
                    .unwrap()
            })
        });

        let alias_validator = Validator::new()
            .alias("contact", "email")
            .expect("benchmark alias must compile");
        c.bench_function("value/alias_cached", |bench| {
            bench.iter(|| {
                runtime
                    .block_on(alias_validator.value(black_box(&"user@example.com"), "contact"))
                    .unwrap()
            })
        });
    }
    let payload = BenchPayload {
        item: BenchItem {
            name: "payload".to_owned(),
        },
        tags: vec!["alpha".to_owned(), "bravo".to_owned(), "charlie".to_owned()],
    };
    c.bench_function("struct/nested_and_dive", |bench| {
        bench.iter(|| {
            runtime
                .block_on(validator.validate(black_box(&payload)))
                .unwrap()
        })
    });

    let large_payload = BenchPayload {
        item: BenchItem {
            name: "payload".to_owned(),
        },
        tags: (0..64).map(|index| format!("tag-{index:02}")).collect(),
    };
    c.bench_function("struct/large_dive", |bench| {
        bench.iter(|| {
            runtime
                .block_on(validator.validate(black_box(&large_payload)))
                .unwrap()
        })
    });
    let batch = Batch {
        rows: (0..1024)
            .map(|_| BenchItem {
                name: "hello".into(),
            })
            .collect(),
    };
    runtime.block_on(validator.validate(&batch)).unwrap();
    c.bench_function("struct/1024/nested", |bench| {
        bench.iter(|| {
            runtime
                .block_on(validator.validate(black_box(&batch)))
                .unwrap()
        })
    });
    let data = json!({"items": (1..=1024).map(|id| json!({"id": id})).collect::<Vec<_>>()});
    for (case, rules) in [("plain", "[]"), ("unique", "[{unique: id}]")] {
        let schema = Schema::from_yaml(format!("fields:\n  items:\n    type: array\n    rules: {rules}\n    fields:\n      id: {{type: int, rules: [required]}}")).unwrap();
        let bound = Validator::with_schema(schema);
        runtime.block_on(bound.check_map(&data)).unwrap();
        c.bench_function(&format!("schema/1024/{case}"), |bench| {
            bench.iter(|| runtime.block_on(bound.check_map(black_box(&data))).unwrap())
        });
    }

    let shared = Arc::new(validator);
    c.bench_function("value/shared_32x32", |bench| {
        bench.iter(|| {
            runtime.block_on(async {
                let mut tasks = tokio::task::JoinSet::new();
                for _ in 0..32 {
                    let validator = Arc::clone(&shared);
                    tasks.spawn(async move {
                        for _ in 0..32 {
                            validator
                                .value(black_box(&"value"), "required")
                                .await
                                .unwrap();
                        }
                    });
                }
                tasks.join_all().await;
            })
        })
    });
}

criterion_group!(benches, validation);
criterion_main!(benches);
