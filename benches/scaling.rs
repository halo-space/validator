//! Warm construction, selector cardinality and schema projection costs.
use halo::validator::prelude::*;
use serde_json::json;
use std::{hint::black_box, time::Instant};

#[derive(Validate)]
struct Row {
    #[validate(required, length(min = 1))]
    name: String,
}

#[derive(Validate)]
struct Table {
    #[validate(dive(nested))]
    rows: Vec<Row>,
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    macro_rules! measure {
        ($case:expr, $count:expr, $operation:expr) => {{
            $operation;
            let calls = if cfg!(debug_assertions) { 1 } else { $count };
            let start = Instant::now();
            for _ in 0..calls {
                $operation;
            }
            println!("{} {}", $case, start.elapsed().as_nanos() / calls);
        }};
    }
    let v = Validator::new();
    measure!("new", 4096, black_box(Validator::new()));
    measure!(
        "new/value",
        4096,
        Validator::new()
            .value(black_box(&"x"), "required")
            .await
            .unwrap()
    );
    measure!(
        "reuse/value",
        65536,
        v.value(black_box(&"x"), "required").await.unwrap()
    );
    let data = Table {
        rows: (0..1024).map(|_| Row { name: "abc".into() }).collect(),
    };
    measure!("validate", 128, v.validate(black_box(&data)).await.unwrap());
    measure!(
        "filter",
        128,
        v.filter(black_box(&data), |_| true).await.unwrap()
    );
    measure!(
        "parent",
        128,
        v.partial(black_box(&data), ["rows"]).await.unwrap()
    );
    for n in [1, 128, 1024] {
        let paths: Vec<_> = (0..n).map(|i| format!("rows[{i}].name")).collect();
        measure!(
            format!("partial/{n}"),
            32,
            v.partial(black_box(&data), &paths).await.unwrap()
        );
        measure!(
            format!("except/{n}"),
            32,
            v.except(black_box(&data), &paths).await.unwrap()
        );
    }
    let duplicates = json!({"rows":vec![json!({"email":"same"});8192]});
    let unique =
        json!({"rows":(0..8192).map(|i|json!({"email":i.to_string()})).collect::<Vec<_>>()});
    for width in [1, 32] {
        let mut fields = json!({"email":{"type":"string"}});
        for i in 1..width {
            fields[format!("extra{i}")] = json!({"type":"string"});
        }
        let schema=Schema::from_json(json!({"fields":{"rows":{"type":"array","rules":[{"unique":"email"}],"fields":fields}}}).to_string()).unwrap();
        let v = Validator::with_schema(Config::new().fail_fast(true).bind(schema));
        v.prepare().unwrap();
        let error = v.check_map(&duplicates).await.unwrap_err();
        assert_eq!(error.fields().unwrap()[0].rule(), "unique");
        measure!(
            format!("duplicate/{width}"),
            64,
            v.check_map(black_box(&duplicates)).await.unwrap_err()
        );
        measure!(
            format!("unique/{width}"),
            32,
            v.check_map(black_box(&unique)).await.unwrap()
        );
    }
    // Each child forces the parent cursor to resume at the next sibling.
    for width in [64, 256, 1024, 2048] {
        let mut fields = json!({});
        let mut object = json!({});
        for i in 0..width {
            let key = format!("f{i:04}");
            fields[&key] = json!({"fields":{"n":{"type":"int","rules":"min=0"}}});
            object[&key] = json!({"n":1});
        }
        let schema = Schema::from_json(json!({"fields":fields}).to_string()).unwrap();
        let v = Validator::with_schema(schema);
        measure!(
            format!("wide/{width}"),
            16384 / width,
            v.check_map(black_box(&object)).await.unwrap()
        );
    }
}
