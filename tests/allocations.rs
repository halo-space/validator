use halo::validator::prelude::*;
use serde_json::json;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};
static ALLOC: AtomicUsize = AtomicUsize::new(0);
static BYTES: AtomicUsize = AtomicUsize::new(0);
struct Counts;
// SAFETY: all allocation operations forward the original pointer, layout and size to System.
unsafe impl GlobalAlloc for Counts {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        ALLOC.fetch_add(1, Relaxed);
        BYTES.fetch_add(l.size(), Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        ALLOC.fetch_add(1, Relaxed);
        BYTES.fetch_add(size, Relaxed);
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
    ALLOC.store(0, Relaxed);
    drop(std::hint::black_box(Validator::new()));
    let init = ALLOC.load(Relaxed);
    assert!(init < 16, "warm construction allocated {init} times");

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

    let paths = (0..N)
        .map(|i| format!("rows[{i}].name"))
        .collect::<Vec<_>>();
    v.filter(&table, |_| true).await.unwrap();
    ALLOC.store(0, Relaxed);
    v.filter(&table, |_| true).await.unwrap();
    let filter = ALLOC.load(Relaxed);
    assert!(filter < 32, "filter allocated {filter} times");
    ALLOC.store(0, Relaxed);
    v.partial(&table, &paths).await.unwrap();
    let partial = ALLOC.load(Relaxed);
    assert!(partial < 96, "partial allocated {partial} times");
    ALLOC.store(0, Relaxed);
    v.except(&table, &paths).await.unwrap();
    let except = ALLOC.load(Relaxed);
    assert!(except < 96, "except allocated {except} times");
    eprintln!("allocations: init={init} filter={filter} partial={partial} except={except}");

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

    // Count requested bytes as well as allocation calls: a single eager
    // reservation for the entire input would otherwise pass this test.
    let duplicates = json!({"rows":vec![json!({"email":"same","tenant":1});8192]});
    for key in [json!("email"), json!(["tenant", "email"])] {
        let mut fields = json!({"email":{"type":"string"},"tenant":{"type":"uint"}});
        for i in 2..32 {
            fields[format!("extra{i}")] = json!({"type":"string"});
        }
        let schema = Schema::from_json(
            json!({"fields":{"rows":{
                "type":"array","rules":[{"unique":key}],"fields":fields
            }}})
            .to_string(),
        )
        .unwrap();
        let v = Validator::with_schema(Config::new().fail_fast(true).bind(schema));
        v.prepare().unwrap();
        v.check_map(&duplicates).await.unwrap_err();
        BYTES.store(0, Relaxed);
        let error = v.check_map(&duplicates).await.unwrap_err();
        let bytes = BYTES.load(Relaxed);
        assert_eq!(error.fields().unwrap()[0].rule(), "unique");
        assert!(bytes < 16 * 1024, "early duplicate requested {bytes} bytes");
        eprintln!("duplicate {key}: {bytes} bytes");
    }

    let nested = Validator::with_schema(
        Schema::from_yaml(
            r#"
fields:
  rows:
    type: array
    fields:
      address:
        fields:
          city: {type: string, rules: [required]}
      lines:
        type: array
        fields:
          sku: {type: string, rules: [required]}
"#,
        )
        .unwrap(),
    );
    let success =
        json!({"rows": vec![json!({"address":{"city":"ok"}, "lines":[{"sku":"ok"}]}); N]});
    nested.check_map(&success).await.unwrap();
    ALLOC.store(0, Relaxed);
    nested.check_map(&success).await.unwrap();
    let successful = ALLOC.load(Relaxed);

    let invalid = json!({"rows": vec![json!({"address":{"city":""}, "lines":[{"sku":""}]}); N]});
    ALLOC.store(0, Relaxed);
    let errors = nested
        .check_map(&invalid)
        .await
        .unwrap_err()
        .into_fields()
        .unwrap();
    let failed = ALLOC.load(Relaxed);
    assert_eq!(errors.len(), 2 * N);
    assert_eq!(
        errors.last().unwrap().namespace().as_str(),
        "rows[1023].lines[0].sku"
    );
    eprintln!("nested schema allocations: valid={successful} invalid={failed}");
    assert!(
        successful < 64,
        "nested objects allocated {successful} times"
    );
    assert!(
        failed < 4 * errors.len() + 64,
        "error collection allocated {failed} times"
    );

    // 1,024 successful leaf checks must not allocate a future per alias.
    let mut validator = Validator::new();
    let mut previous = "required".to_string();
    for i in 0..10 {
        let name = format!("layer{i}");
        validator = validator
            .alias(&name, format!("{previous},{previous}"))
            .unwrap();
        previous = name;
    }
    validator.value(&1u32, &previous).await.unwrap();
    validator.value(&1u32, &previous).await.unwrap();
    ALLOC.store(0, Relaxed);
    validator.value(&1u32, &previous).await.unwrap();
    let alias = ALLOC.load(Relaxed);
    assert!(alias < 8, "alias allocated {alias} times");
}
