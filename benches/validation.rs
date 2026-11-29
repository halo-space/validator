use criterion::{Criterion, criterion_group, criterion_main};
use halo::validator::prelude::*;
use serde_json::json;
use std::hint::black_box;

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

fn validation(c: &mut Criterion) {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let validator = Validator::new();
    c.bench_function("value/email", |bench| {
        bench.iter(|| runtime.block_on(validator.value(black_box(&"user@example.com"), "email")))
    });
    c.bench_function("value/required", |bench| {
        bench.iter(|| runtime.block_on(validator.value(black_box(&"value"), "required")))
    });

    let schema =
        Schema::from_yaml("fields:\n  email:\n    type: string\n    rules:\n      - email\n")
            .expect("benchmark schema must parse");
    let schema_validator = Validator::with_schema(schema);
    let data = json!({"email": "user@example.com"});
    c.bench_function("schema/check_map_cached", |bench| {
        bench.iter(|| runtime.block_on(schema_validator.check_map(black_box(&data))))
    });

    let alias_validator = Validator::new()
        .alias("contact", "email")
        .expect("benchmark alias must compile");
    c.bench_function("value/alias_cached", |bench| {
        bench.iter(|| {
            runtime.block_on(alias_validator.value(black_box(&"user@example.com"), "contact"))
        })
    });

    let payload = BenchPayload {
        item: BenchItem {
            name: "payload".to_owned(),
        },
        tags: vec!["alpha".to_owned(), "bravo".to_owned(), "charlie".to_owned()],
    };
    c.bench_function("struct/nested_and_dive", |bench| {
        bench.iter(|| runtime.block_on(validator.validate(black_box(&payload))))
    });

    let large_payload = BenchPayload {
        item: BenchItem {
            name: "payload".to_owned(),
        },
        tags: (0..64).map(|index| format!("tag-{index:02}")).collect(),
    };
    c.bench_function("struct/large_dive", |bench| {
        bench.iter(|| runtime.block_on(validator.validate(black_box(&large_payload))))
    });
}

criterion_group!(benches, validation);
criterion_main!(benches);
