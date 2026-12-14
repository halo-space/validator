use halo::validator::prelude::*;
use serde_json::json;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};
static ALLOC: AtomicUsize = AtomicUsize::new(0);
struct Counts;
// SAFETY: all allocation operations forward the original pointer, layout and size to System.
unsafe impl GlobalAlloc for Counts {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        ALLOC.fetch_add(1, Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        ALLOC.fetch_add(1, Relaxed);
        unsafe { System.realloc(p, l, size) }
    }
}
#[global_allocator]
static GLOBAL: Counts = Counts;
#[derive(Validate)]
struct Batch {
    #[validate(dive(required, length(min = 1)))]
    ids: Vec<String>,
}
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

#[derive(Validate)]
struct Labels {
    #[validate(dive(keys(required), values(required)))]
    entries: std::collections::BTreeMap<String, String>,
}

// Isolate the counter in a single-test binary and count only warm execution.
// Budgets leave headroom for platform and standard-library differences.
#[tokio::test(flavor = "current_thread")]
async fn warm_collection_allocations_and_spec_lookups_are_bounded() {
    const N: usize = 1024;
    let v = Validator::new();
    let batch = Batch {
        ids: vec!["hello".into(); N],
    };
    v.validate(&batch).await.unwrap();
    assert_eq!((v.stats().spec_hits, v.stats().spec_misses), (0, 2));
    ALLOC.store(0, Relaxed);
    v.validate(&batch).await.unwrap();
    let dive = ALLOC.load(Relaxed);
    assert_eq!((v.stats().spec_hits, v.stats().spec_misses), (2, 2));
    assert!(dive < 64, "dive allocated {dive} times");

    let labels = Labels {
        entries: (0..N)
            .map(|i| (format!("line\n{i}"), "hello".into()))
            .collect(),
    };
    v.validate(&labels).await.unwrap();
    ALLOC.store(0, Relaxed);
    v.validate(&labels).await.unwrap();
    let map = ALLOC.load(Relaxed);
    assert!(map < 64, "map allocated {map} times");

    let table = Table {
        rows: (0..N)
            .map(|_| Row {
                name: "hello".into(),
            })
            .collect(),
    };
    v.validate(&table).await.unwrap();
    ALLOC.store(0, Relaxed);
    v.validate(&table).await.unwrap();
    let nested = ALLOC.load(Relaxed);
    assert!(nested < 64, "nested allocated {nested} times");

    let schema = Schema::from_yaml(
        r#"
fields:
  rows:
    type: array
    fields:
      name: {type: string, rules: [required, {length: {min: 1}}]}
"#,
    )
    .unwrap();
    let bound = Validator::with_schema(schema);
    let data = json!({"rows":vec![json!({"name":"hello"});N]});
    bound.check_map(&data).await.unwrap();
    ALLOC.store(0, Relaxed);
    bound.check_map(&data).await.unwrap();
    let schema = ALLOC.load(Relaxed);
    assert!(schema < 64, "schema allocated {schema} times");

    let schema = Schema::from_yaml(
        "fields:\n  rows:\n    type: array\n    rules: [{unique: id}]\n    fields:\n      id: {type: int, rules: [required]}",
    ).unwrap();
    let bound = Validator::with_schema(schema);
    let data = json!({"rows": (1..=N).map(|id| json!({"id": id})).collect::<Vec<_>>()});
    bound.check_map(&data).await.unwrap();
    ALLOC.store(0, Relaxed);
    bound.check_map(&data).await.unwrap();
    let projected = ALLOC.load(Relaxed);
    assert!(projected < 64, "schema unique allocated {projected} times");
}
