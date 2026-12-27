//! Repeated checks of bound text rules. Times are nanoseconds per check.
use halo::validator::i18n;
use halo::validator::prelude::*;
use std::{hint::black_box, time::Instant};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let v = Validator::from(Config::new().cache(1024));
    let errors = v
        .value(&"", "required")
        .await
        .unwrap_err()
        .into_fields()
        .unwrap();
    for (label, text) in [
        ("normal", "{field} failed {rule} ({kind})".to_owned()),
        ("literal", "a".repeat(32768) + "{rule}"),
        ("braces", "{".repeat(32768) + "{rule}"),
    ] {
        let catalog = i18n::new().use_locale(i18n::Locale::new("test").rule("required", text));
        let translator = catalog.locale("test");
        let rounds = if cfg!(debug_assertions) { 1 } else { 4096 };
        black_box(translator.render(&errors));
        let start = Instant::now();
        for _ in 0..rounds {
            black_box(translator.render(&errors));
        }
        println!(
            "template/{label} {:.1}",
            start.elapsed().as_nanos() as f64 / f64::from(rounds)
        );
    }
    #[cfg(feature = "format")]
    for n in [1, 256, 257] {
        let rules = (0..n).map(|i| format!(r#"regex(pattern="^(ok|option{i})$")"#));
        let plans = rules
            .map(|rule| v.compile::<String>(rule).unwrap())
            .collect::<Vec<_>>();
        measure(
            &format!("regex/{n}"),
            &plans,
            &"ok".to_owned(),
            if n == 1 { 200_000 } else { 24 },
        )
        .await;
    }
    let large = "a".repeat(1 << 20);
    let min = v.compile::<String>("min=3").unwrap();
    measure("ascii/min/1MiB", &[min], &large, 1000).await;
    let exact = v.compile::<String>("length(exact=262144)").unwrap();
    measure(
        "unicode/exact/262144",
        &[exact],
        &"汉😀".repeat(131072),
        300,
    )
    .await;
    for n in [8, 262144] {
        let text = "测".repeat(n);
        for (label, rule) in [
            ("min", "min=1"),
            ("length", "length(min=1,max=300000)"),
            ("range", "range(min=1,max=300000)"),
        ] {
            let plan = v.compile::<String>(rule).unwrap();
            measure(
                &format!("{label}/{n}"),
                &[plan],
                &text,
                if n == 8 { 200_000 } else { 400 },
            )
            .await;
        }
    }
    for n in [1, 4, 64, 4096] {
        let chars: String = (0..n)
            .map(|i| char::from_u32(0x4e00 + i).unwrap())
            .collect();
        let hit = chars.chars().last().unwrap();
        let yes = v.compile::<String>(format!("containsany={chars}")).unwrap();
        let no = v.compile::<String>(format!("excludesall={chars}")).unwrap();
        let long = "z".repeat(16384);
        let calls = if n > 64 { 8 } else { 200 };
        if n == 4096 {
            measure(
                "unicode/4096",
                std::slice::from_ref(&no),
                &"🦀".repeat(16384),
                calls,
            )
            .await;
        }
        measure(&format!("absent/{n}"), &[no], &long, calls).await;
        measure(
            &format!("first/{n}"),
            std::slice::from_ref(&yes),
            &format!("{hit}abc"),
            20_000,
        )
        .await;
        measure(&format!("last/{n}"), &[yes], &format!("{long}{hit}"), calls).await;
    }
    let no = v.compile::<String>("excludesall=ABC123").unwrap();
    measure("short/ascii", &[no], &"hello!".to_owned(), 200_000).await;
    let no = v.compile::<String>("excludesall=0123456789abcdef").unwrap();
    measure("long/ascii", &[no], &"z".repeat(16384), 200).await;
}

async fn measure(label: &str, plans: &[Compiled<String>], input: &String, rounds: usize) {
    let rounds = if cfg!(debug_assertions) { 1 } else { rounds };
    for _ in 0..2 {
        for p in plans {
            p.check(input).await.unwrap();
        }
    }
    let start = Instant::now();
    for _ in 0..rounds {
        for p in plans {
            p.check(black_box(input)).await.unwrap();
        }
    }
    println!(
        "{label} {:.1}",
        start.elapsed().as_nanos() as f64 / (plans.len() * rounds) as f64
    );
}
