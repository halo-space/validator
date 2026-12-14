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
