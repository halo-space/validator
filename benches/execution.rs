//! Sparse selection, built-in dispatch and case conversion on warm plans.
use halo::validator::prelude::*;
use std::{hint::black_box, mem::size_of_val, time::Instant};

#[derive(Validate)]
struct Batch {
    #[validate(dive(min = 1))]
    ids: Vec<u64>,
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let v = Validator::new();
    let plan = v.compile::<&str>("min=1").unwrap();
    println!("check/bytes {}", size_of_val(&plan.check(&"x")));
    for n in [100, 10_000, 100_000] {
        let batch = Batch { ids: vec![1; n] };
        let last = format!("ids[{}]", n - 1);
        for (label, paths) in [
            ("first", vec!["ids[0]"]),
            ("last", vec![last.as_str()]),
            ("sparse", vec![last.as_str(), "ids[2]", "ids[10]", "ids[0]"]),
        ] {
            v.partial(&batch, &paths).await.unwrap();
            let mut calls = 1;
            loop {
                let start = Instant::now();
                for _ in 0..calls {
                    v.partial(black_box(&batch), black_box(&paths))
                        .await
                        .unwrap();
                }
                let elapsed = start.elapsed();
                if cfg!(debug_assertions) || elapsed.as_millis() >= 15 {
                    println!(
                        "{label}/{n} {:.1}",
                        elapsed.as_nanos() as f64 / calls as f64
                    );
                    break;
                }
                calls *= 2;
            }
        }
    }
    let batch = Batch { ids: vec![1; 1024] };
    let dense = (0..1024).map(|i| format!("ids[{i}]")).collect::<Vec<_>>();
    println!(
        "partial/bytes {}",
        size_of_val(&v.partial(&batch, ["ids[0]"]))
    );
    for label in ["full", "parent", "dense", "except"] {
        let rounds = if cfg!(debug_assertions) { 1 } else { 150 };
        let start = Instant::now();
        for _ in 0..rounds {
            let batch = black_box(&batch);
            match label {
                "full" => v.validate(batch).await,
                "parent" => v.partial(batch, ["ids"]).await,
                "dense" => v.partial(batch, &dense).await,
                _ => v.except(batch, ["ids[17]"]).await,
            }
            .unwrap();
        }
        println!(
            "{label}/1024 {:.1}",
            start.elapsed().as_nanos() as f64 / rounds as f64
        );
    }
    for (label, rule, input) in [
        ("min", "min=1", "hello"),
        ("ascii", "ascii", "hello"),
        ("lower", "lowercase", "hello"),
        ("upper", "uppercase", "HELLO"),
        ("eq", "eq_ignore_case=Hello", "hello"),
        ("unicode", "eq_ignore_case=ΚΌΣΜΟΣ", "κόσμος"),
        #[cfg(feature = "format")]
        ("email", "email", "team@example.org"),
        #[cfg(feature = "format")]
        ("latitude", "latitude", "31.229"),
        #[cfg(feature = "format")]
        ("luhn", "luhn_checksum", "79927398713"),
        #[cfg(feature = "network")]
        ("ip", "ip", "127.0.0.1"),
    ] {
        measure(&v, label, rule, input, 150_000).await;
    }
    #[cfg(feature = "network")]
    {
        use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
        let v6: Ipv6Addr = "2001:db8:1234:5678:9abc:def0:abcd:1234".parse().unwrap();
        measure(
            &v,
            "ipv4/native",
            "ipv4",
            Ipv4Addr::new(192, 0, 2, 1),
            150_000,
        )
        .await;
        measure(&v, "ipv6/native", "ipv6", v6, 150_000).await;
        measure(&v, "ip/native", "ip", IpAddr::V6(v6), 150_000).await;
        measure(&v, "ipv6/text", "ipv6", v6.to_string(), 150_000).await;
    }
    measure(&v, "lower/256k", "lowercase", "a".repeat(262144), 500).await;
    measure(&v, "upper/256k", "uppercase", "A".repeat(262144), 500).await;
}

async fn measure<T: Value>(v: &Validator, label: &str, rule: &str, input: T, rounds: usize) {
    let plan = v.compile::<T>(rule).unwrap();
    plan.check(&input).await.unwrap();
    let rounds = if cfg!(debug_assertions) { 1 } else { rounds };
    let start = Instant::now();
    for _ in 0..rounds {
        plan.check(black_box(&input)).await.unwrap();
    }
    println!(
        "{label} {:.1}",
        start.elapsed().as_nanos() as f64 / rounds as f64
    );
}
