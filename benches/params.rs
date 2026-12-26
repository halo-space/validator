//! Compare compiled choices, error construction and sibling projection.
use halo::validator::prelude::*;
use std::{hint::black_box, time::Instant};

macro_rules! measure {
    ($case:expr, $calls:expr, $run:expr) => {{
        let calls = if cfg!(debug_assertions) { 1 } else { $calls };
        // Allow one scan and one index initialization before timing.
        for _ in 0..2 {
            let _ = black_box($run);
        }
        let start = Instant::now();
        for _ in 0..calls {
            let _ = black_box($run);
        }
        println!(
            "{} {:.1}",
            $case,
            start.elapsed().as_nanos() as f64 / f64::from(calls)
        );
    }};
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let v = Validator::new();
    let cold = Validator::from(Config::new().cache(0));
    for n in [8, 1024] {
        let list = (0..n)
            .map(|i| format!("Code{i}"))
            .collect::<Vec<_>>()
            .join(",");
        let expression = format!("oneofci({list})");
        let one = v.compile::<String>(&expression).unwrap();
        let none = v.compile::<String>(format!("noneofci({list})")).unwrap();
        let exact = v.compile::<String>(format!("oneof({list})")).unwrap();
        let first = "code0".to_owned();
        let last = format!("code{}", n - 1);
        let other = "unknown".to_owned();
        let calls = 2_000_000 / n;
        measure!(
            format!("oneofci/cold-first/{n}"),
            200_000 / n,
            cold.value(black_box(&first), &expression).await.unwrap()
        );
        measure!(
            format!("oneofci/cold-last/{n}"),
            200_000 / n,
            cold.value(black_box(&last), &expression).await.unwrap()
        );
        measure!(
            format!("oneofci/first/{n}"),
            100_000,
            one.check(black_box(&first)).await.unwrap()
        );
        measure!(
            format!("oneofci/last/{n}"),
            calls,
            one.check(black_box(&last)).await.unwrap()
        );
        measure!(
            format!("noneofci/pass/{n}"),
            calls,
            none.check(black_box(&other)).await.unwrap()
        );
        measure!(
            format!("oneofci/fail/{n}"),
            calls / 2,
            one.check(black_box(&other)).await.unwrap_err()
        );
        measure!(
            format!("oneof/fail/{n}"),
            calls / 2,
            exact.check(black_box(&other)).await.unwrap_err()
        );
    }
    #[cfg(feature = "format")]
    projection().await;
}

#[cfg(feature = "format")]
async fn projection() {
    use serde::Serialize;
    use serde_json::json;
    #[derive(Serialize)]
    struct Row {
        id: u32,
        text: String,
    }
    #[derive(Serialize)]
    struct Data {
        name: String,
        rows: Vec<Row>,
    }
    for n in [0, 1024] {
        let data = Data {
            name: "halo".into(),
            rows: (1..=n)
                .map(|id| Row {
                    id,
                    text: "x".repeat(4096),
                })
                .collect(),
        };
        for (label, rule) in [
            ("alpha", "alpha"),
            ("regex", r#"regex(pattern="^[a-z]+$")"#),
        ] {
            let fields = json!({"name":{"type":"string","rules":rule},"rows":{"type":"array","fields":{"id":{"type":"uint","rules":"required"}}}});
            let v = Validator::with_schema(
                Schema::from_json(json!({"fields":fields}).to_string()).unwrap(),
            );
            v.prepare().unwrap();
            measure!(
                format!("serde/{label}/{n}"),
                if n == 0 { 65536 } else { 128 },
                v.check_serde(black_box(&data)).await.unwrap()
            );
        }
    }
}
