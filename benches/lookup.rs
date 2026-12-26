//! Lookup costs for skipped map paths, typed integer sets and wide schema rows.
use halo::validator::prelude::*;
use serde_json::json;
use std::{collections::BTreeMap, hint::black_box, time::Instant};

#[derive(Validate)]
struct Data {
    #[validate(dive(keys(required), values(required)))]
    entries: BTreeMap<String, String>,
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    macro_rules! measure {
        ($name:expr, $calls:expr, $body:expr) => {{
            $body;
            let count = if cfg!(debug_assertions) { 1 } else { $calls };
            let start = Instant::now();
            for _ in 0..count {
                $body;
            }
            println!(
                "{} {:.1}",
                $name,
                start.elapsed().as_nanos() as f64 / count as f64
            );
        }};
    }
    let v = Validator::new();
    for n in [256, 2048] {
        let data = Data {
            entries: (0..n).map(|i| (format!("k{i:04}"), "x".into())).collect(),
        };
        let mut paths = data
            .entries
            .keys()
            .map(|k| format!("entries[\"{k}\"]"))
            .collect::<Vec<_>>();
        measure!(
            format!("map/keys/{n}"),
            32,
            v.except(&data, black_box(&paths)).await.unwrap()
        );
        paths.insert(0, "entries".into());
        measure!(
            format!("map/both/{n}"),
            4,
            v.except(&data, black_box(&paths)).await.unwrap()
        );
    }
    for n in [1u32, 16, 1024] {
        let list = (0..n).map(|i| i.to_string()).collect::<Vec<_>>().join(" ");
        let one = v.compile::<u32>(format!("oneof={list}")).unwrap();
        let none = v.compile::<u32>(format!("noneof={list}")).unwrap();
        let count = 4_000_000 / n;
        measure!(
            format!("oneof/first/{n}"),
            count,
            one.check(black_box(&0)).await.unwrap()
        );
        measure!(
            format!("oneof/last/{n}"),
            count,
            one.check(black_box(&(n - 1))).await.unwrap()
        );
        measure!(
            format!("noneof/{n}"),
            count,
            none.check(black_box(&n)).await.unwrap()
        );
    }
    for n in [16, 4096] {
        let mut fields = json!({});
        let mut data = json!({});
        for i in 0..n {
            let name = format!("f{i:04}");
            fields[&name] = json!({"type":"string","rules":"required"});
            data[name] = json!(if i == 0 { "" } else { "ok" });
        }
        let schema = Schema::from_json(json!({"fields":fields}).to_string()).unwrap();
        for fast in [true, false] {
            let v = Validator::with_schema(Config::new().fail_fast(fast).bind(schema.clone()));
            v.prepare().unwrap();
            let err = v.check_map(&data).await.unwrap_err();
            assert_eq!(err.fields().unwrap()[0].namespace().as_str(), "f0000");
            let mode = if fast { "first" } else { "all" };
            measure!(
                format!("schema/{mode}/{n}"),
                262144 / n,
                drop(black_box(v.check_map(black_box(&data)).await.unwrap_err()))
            );
        }
    }
}
