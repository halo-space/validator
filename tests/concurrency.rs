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
fn concurrent_schema_compilation_runs_once() {
    let schema = Schema::from_yaml("fields:\n  v: {type: string, rules: [observe]}").unwrap();
    let v = Validator::with_schema(schema)
        .rule("observe", Observe)
        .unwrap();
    for pass in ["cold", "warm"] {
        PREFLIGHT.store(0, Relaxed);
        let start = Barrier::new(8);
        thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .build()
                        .unwrap();
                    let data = serde_json::json!({"v":"test"});
                    start.wait();
                    runtime.block_on(v.check_map(&data)).unwrap();
                });
            }
        });
        assert_eq!(PREFLIGHT.load(Relaxed), usize::from(pass == "cold"));
        assert_eq!(v.stats().schema_misses, 1);
        assert_eq!(v.stats().schema_hits, if pass == "cold" { 7 } else { 15 });
    }
}
