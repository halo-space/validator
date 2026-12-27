//! Lookup costs for skipped map paths, typed integer sets and wide schema rows.
use halo::validator::prelude::*;
use serde_json::json;
use std::{
    collections::{BTreeMap, HashMap},
    hint::black_box,
    time::Instant,
};

#[derive(Validate)]
struct Data {
    #[validate(dive(keys(required), values(required)))]
    entries: BTreeMap<String, String>,
}

#[derive(Validate)]
struct Hashed {
    #[validate(dive(keys(required), values(min = 1)))]
    entries: HashMap<String, u64>,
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
    let batch = Hashed {
        entries: (0..100_000).map(|i| (format!("k{i}"), 1)).collect(),
    };
    // Fix iteration ranks so randomized hashing doesn't move the early exit.
    let paths = [1, 2].map(|i| {
        let key = batch
            .entries
            .keys()
            .nth(i * batch.entries.len() / 3)
            .unwrap();
        format!(r#"entries["{key}"]"#)
    });
    measure!(
        "hash/2/100000",
        128,
        v.partial(&batch, black_box(&paths)).await.unwrap()
    );
    for count in [8, 9, 64] {
        let paths: Vec<_> = (0..count).map(|i| format!(r#"entries["k{i}"]"#)).collect();
        measure!(
            format!("hash/{count}/100000"),
            16,
            v.partial(&batch, black_box(&paths)).await.unwrap()
        );
    }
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
    for n in [10, 1000] {
        let fields = (0..n)
            .map(|i| {
                (
                    format!("f{i}"),
                    json!({"type":"string","rules":"required,min=2"}),
                )
            })
            .collect::<serde_json::Map<_, _>>();
        let text = json!({"fields":fields}).to_string();
        measure!(
            format!("schema/parse/{n}"),
            20_000 / n,
            drop(black_box(Schema::from_json(black_box(&text)).unwrap()))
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
    #[derive(Validate)]
    struct Batch {
        #[validate(dive(keys(required), values(min = 1)))]
        m: BTreeMap<String, u64>,
    }
    for n in [100usize, 10000, 100000] {
        let b = Batch {
            m: (0..n).map(|i| (format!("key{i:06}"), 1)).collect(),
        };
        measure!(
            format!("partial one map/{n}"),
            10000,
            v.partial(black_box(&b), [r#"m["key000000"]"#])
                .await
                .unwrap()
        );
    }
    for n in [64, 1024, 4096] {
        for k in [4, 5] {
            let mut fields = json!({});
            let mut obj = json!({});
            for j in 0..n {
                let name = format!("f{j:05}");
                fields[&name] = json!({"type":"int"});
                obj[&name] = json!(1);
            }
            let rules = (0..k)
                .map(|j| format!("eq_field=f{j:05}"))
                .collect::<Vec<_>>()
                .join(",");
            fields["a"] = json!({"type":"int","rules":rules});
            obj["a"] = json!(1);
            let v = Validator::with_schema(
                Schema::from_json(json!({"fields":fields}).to_string()).unwrap(),
            );
            v.prepare().unwrap();
            measure!(
                format!("siblings {k}/{n}"),
                150000 / n,
                v.check_map(black_box(&obj)).await.unwrap()
            );
        }
    }
    #[cfg(feature = "format")]
    {
        let plan = v.compile::<String>("isbn").unwrap();
        for n in [14, 1024, 1048576] {
            let input = "1".repeat(n);
            measure!(
                format!("bad isbn/{n}"),
                10000,
                drop(plan.check(black_box(&input)).await.unwrap_err())
            );
        }
    }
}
