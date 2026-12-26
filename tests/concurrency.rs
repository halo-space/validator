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

#[test]
fn schema_reentry_fails_promptly_and_allows_retry() {
    use std::sync::{Arc, OnceLock, Weak, atomic::AtomicBool, mpsc};

    struct Reenter {
        owner: Arc<OnceLock<Weak<Validator>>>,
        first: AtomicBool,
    }
    impl Rule for Reenter {
        fn validate_params(&self, _: &Field<'_>) -> Result<(), Error> {
            if self.first.swap(false, Relaxed) {
                self.owner.get().unwrap().upgrade().unwrap().prepare()?;
            }
            Ok(())
        }

        async fn check(&self, _: &Field<'_>) -> Result<bool, Error> {
            Ok(true)
        }
    }

    for capacity in [256, 0] {
        let owner = Arc::new(OnceLock::new());
        let rule = Reenter {
            owner: owner.clone(),
            first: AtomicBool::new(true),
        };
        let schema = Schema::from_json(r#"{"fields":{"x":{"rules":"custom"}}}"#).unwrap();
        let config = Config::new()
            .schema_cache(capacity)
            .rule("custom", rule)
            .unwrap();
        let v = Arc::new(Validator::with_schema(config.bind(schema)));
        owner.set(Arc::downgrade(&v)).unwrap();
        let (tx, rx) = mpsc::channel();
        // A scoped thread would block the test harness on a regression.
        let worker = thread::spawn(move || {
            let initial = v.prepare();
            let retry = v.prepare();
            let warm = v.prepare();
            tx.send((initial, retry, warm, v.stats())).unwrap();
        });
        let (initial, retry, warm, stats) = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("schema initialization stalled");
        worker.join().unwrap();
        assert!(
            matches!(initial, Err(Error::InvalidSchema {reason}) if reason.contains("recursive"))
        );
        retry.unwrap();
        warm.unwrap();
        assert_eq!(stats.schema_hits, u64::from(capacity > 0));
        assert_eq!(stats.schema_misses, if capacity > 0 { 2 } else { 3 });
    }
}

#[test]
fn failed_compiler_releases_waiters_and_does_not_publish_a_partial_tree() {
    use std::sync::{Arc, mpsc};

    struct FailOnce(AtomicUsize);
    impl Rule for FailOnce {
        fn validate_params(&self, _: &Field<'_>) -> Result<(), Error> {
            if self.0.fetch_add(1, Relaxed) == 0 {
                return Err(Error::InvalidSchema {
                    reason: "first attempt".into(),
                });
            }
            Ok(())
        }
        async fn check(&self, _: &Field<'_>) -> Result<bool, Error> {
            Ok(true)
        }
    }

    let schema = Schema::from_json(r#"{"fields":{"x":{"rules":"custom"}}}"#).unwrap();
    let v = Arc::new(
        Validator::with_schema(schema)
            .rule("custom", FailOnce(AtomicUsize::new(0)))
            .unwrap(),
    );
    let start = Arc::new(Barrier::new(8));
    let (tx, rx) = mpsc::channel();
    let workers: Vec<_> = (0..8)
        .map(|_| {
            let (v, start, tx) = (v.clone(), start.clone(), tx.clone());
            thread::spawn(move || {
                start.wait();
                tx.send(v.prepare()).unwrap();
            })
        })
        .collect();
    let mut failures = 0;
    for _ in &workers {
        if let Err(error) = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("compiler failed to wake waiters")
        {
            assert!(matches!(error, Error::InvalidSchema {reason} if reason == "first attempt"));
            failures += 1;
        }
    }
    for worker in workers {
        worker.join().unwrap();
    }
    assert_eq!(failures, 1);
    assert_eq!(v.stats().schema_misses, 2);
    assert_eq!(v.stats().schema_hits, 6);
}

#[test]
fn schema_panic_allows_retry_and_independent_preparation() {
    struct Delegate(Validator, AtomicUsize);
    impl Rule for Delegate {
        fn validate_params(&self, _: &Field<'_>) -> Result<(), Error> {
            if self.1.fetch_add(1, Relaxed) == 0 {
                panic!("preflight failed");
            }
            self.0.prepare()
        }

        async fn check(&self, _: &Field<'_>) -> Result<bool, Error> {
            Ok(true)
        }
    }
    let inner = Validator::with_schema(Schema::from_json(r#"{"fields":{}}"#).unwrap());
    let schema = Schema::from_json(r#"{"fields":{"x":{"rules":"custom"}}}"#).unwrap();
    let v = Validator::with_schema(schema)
        .rule("custom", Delegate(inner, AtomicUsize::new(0)))
        .unwrap();
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| v.prepare())).is_err());
    v.prepare().unwrap();
    v.prepare().unwrap();
    assert_eq!(v.stats().schema_misses, 2);
    assert_eq!(v.stats().schema_hits, 1);
}
