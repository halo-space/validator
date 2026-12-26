use halo::validator::prelude::*;
use std::{
    sync::{
        Barrier,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    thread,
    time::Duration,
};

static PREFLIGHT: AtomicUsize = AtomicUsize::new(0);
struct Observe;

impl Rule for Observe {
    fn validate_params(&self, _: &Field<'_>) -> Result<(), Error> {
        PREFLIGHT.fetch_add(1, Relaxed);
        // Simulate a slow schema compilation, only in this test.
        thread::sleep(Duration::from_millis(15));
        Ok(())
    }
    async fn check(&self, _: &Field<'_>) -> Result<bool, Error> {
        Ok(true)
    }
}

#[test]
fn startup_and_concurrent_data_share_schema_compilation() {
    let schema = Schema::from_yaml("fields:\n  v: {type: string, rules: [observe]}").unwrap();
    let v = Validator::with_schema(schema)
        .rule("observe", Observe)
        .unwrap();
    for pass in ["cold", "warm"] {
        PREFLIGHT.store(0, Relaxed);
        let start = Barrier::new(8);
        thread::scope(|s| {
            for index in 0..8 {
                let start = &start;
                let v = &v;
                s.spawn(move || {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .build()
                        .unwrap();
                    let data = serde_json::json!({"v":"test"});
                    start.wait();
                    match index % 3 {
                        0 => v.prepare().unwrap(),
                        1 => runtime.block_on(v.check_map(&data)).unwrap(),
                        _ => runtime.block_on(v.check_serde(&data)).unwrap(),
                    }
                });
            }
        });
        assert_eq!(PREFLIGHT.load(Relaxed), usize::from(pass == "cold"));
        assert_eq!(v.stats().schema_misses, 1);
        assert_eq!(v.stats().schema_hits, if pass == "cold" { 7 } else { 15 });
    }
}

#[test]
fn concurrent_eviction_preserves_type_checks_and_live_handles() {
    let v = Validator::from(Config::new().cache(3));
    let plan = v.compile::<i32>("min=-1").unwrap();
    let start = Barrier::new(8);
    thread::scope(|s| {
        for worker in 0..8 {
            let (v, plan, start) = (&v, &plan, &start);
            s.spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .build()
                    .unwrap();
                start.wait();
                rt.block_on(async {
                    for i in 0..256 {
                        let n = (worker + i) % 17;
                        let rule = format!("eq={n}");
                        v.value(&n, &rule).await.unwrap();
                        assert!(v.value(&(n + 1), &rule).await.unwrap_err().is_failed());
                        assert!(matches!(
                            v.value(&1u32, "min=-1").await,
                            Err(Error::InvalidRuleExpression { .. })
                        ));
                        plan.check(&0).await.unwrap();
                    }
                });
            });
        }
    });
    let stats = v.stats();
    assert_eq!(stats.compiled_hits + stats.compiled_misses, 1 + 8 * 256 * 3);
}

#[tokio::test]
async fn retained_plan_does_not_resurrect_an_evicted_rule() {
    let v = Validator::from(Config::new().cache(1));
    let plan = v.compile::<u32>("min=1").unwrap();
    v.value(&5u32, "min=1").await.unwrap();
    v.value(&5u32, "max=8").await.unwrap();
    v.value(&5u32, "min=1").await.unwrap();
    assert_eq!((v.stats().compiled_hits, v.stats().compiled_misses), (1, 3));
    plan.check(&5u32).await.unwrap();
}

#[test]
fn warmed_hit_counts_survive_worker_exit_and_sharing() {
    #[derive(Validate)]
    struct Row {
        #[validate(required)]
        enabled: bool,
    }

    const WORKERS: usize = 40;
    const CALLS: usize = 64;
    let v = Validator::new();
    let row = Row { enabled: false };
    let run = || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        rt.block_on(async {
            for _ in 0..CALLS {
                v.value(&5u32, "min=1").await.unwrap();
                v.validate(&row).await.unwrap();
            }
        });
    };
    run();
    let start = Barrier::new(WORKERS);
    thread::scope(|scope| {
        for _ in 0..WORKERS {
            scope.spawn(|| {
                start.wait();
                run();
            });
        }
    });
    let stats = v.stats();
    let hits = ((WORKERS + 1) * CALLS - 1) as u64;
    assert_eq!((stats.compiled_hits, stats.compiled_misses), (hits, 1));
    assert_eq!((stats.spec_hits, stats.spec_misses), (hits, 1));
    assert_eq!((stats.expression_hits, stats.expression_misses), (0, 1));
}

#[cfg(feature = "format")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn regex_plans_keep_their_pattern_after_eviction_and_drop() {
    for capacity in [0, 1, 512] {
        let v = Validator::from(Config::new().cache(capacity))
            .alias("letters", r#"regex(pattern="^[a-z]+$")"#)
            .unwrap();
        let a = v.compile::<String>("letters").unwrap();
        let b = v.compile::<String>(r#"regex(pattern="^[0-9]+$")"#).unwrap();
        let both = v
            .compile::<String>(r#"letters|regex(pattern="^[0-9]+$")"#)
            .unwrap();
        for _ in 0..2 {
            assert!(
                matches!(v.compile::<String>(r#"omitempty,regex(pattern="[")"#), Err(Error::InvalidRuleExpression { expression, .. }) if expression.contains('['))
            );
        }
        drop(v);
        let mut tasks = Vec::new();
        for _ in 0..8 {
            let (a, b, both) = (a.clone(), b.clone(), both.clone());
            tasks.push(tokio::spawn(async move {
                for (s, alpha, digits) in [
                    ("hello", true, false),
                    ("123", false, true),
                    ("mix123", false, false),
                ] {
                    let input = s.to_owned();
                    assert_eq!(a.check(&input).await.is_ok(), alpha);
                    assert_eq!(b.check(&input).await.is_ok(), digits);
                    assert_eq!(both.check(&input).await.is_ok(), alpha || digits);
                }
            }));
        }
        for task in tasks {
            task.await.unwrap();
        }
    }
}
