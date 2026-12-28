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
    #[cfg(feature = "network")]
    native_ip_budgets().await;
    context_budgets().await;
    path_budgets().await;
    schema_budgets();
    entry_budgets().await;
    check_lookup_budgets().await;
    text_budgets().await;
    length_budgets().await;
    execution_budgets().await;
    branch_budgets().await;
    serde_budgets().await;
    parameter_budgets().await;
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

async fn check_lookup_budgets() {
    const N: usize = 2048;
    let v = Validator::new();
    let labels = Labels {
        entries: (0..N).map(|i| (format!("k{i:04}"), "x".into())).collect(),
    };
    let mut paths = vec!["entries".to_owned()];
    paths.extend(labels.entries.keys().map(|k| format!("entries[\"{k}\"]")));
    v.except(&labels, &paths).await.unwrap();
    ALLOC.store(0, Relaxed);
    BYTES.store(0, Relaxed);
    v.except(&labels, &paths).await.unwrap();
    let map = (ALLOC.load(Relaxed), BYTES.load(Relaxed));

    let values = (0..1024)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(" ");
    let one = v.compile::<u32>(format!("oneof={values}")).unwrap();
    let none = v.compile::<u32>(format!("noneof={values}")).unwrap();
    ALLOC.store(0, Relaxed);
    BYTES.store(0, Relaxed);
    one.check(&1023).await.unwrap();
    none.check(&1024).await.unwrap();
    let choices = (ALLOC.load(Relaxed), BYTES.load(Relaxed));

    let mut fields = json!({});
    let mut input = json!({});
    for i in 0..4096 {
        let name = format!("f{i:04}");
        fields[&name] = json!({"type":"string", "rules":"required"});
        input[name] = json!(if i == 0 { "" } else { "ok" });
    }
    fields["a"] = json!({"type":"string","rules":"eq_field=f0001,eq_field=f0002,eq_field=f0003,eq_field=f0004,eq_field=f4095"});
    input["a"] = json!("ok");
    let schema = Schema::from_json(json!({"fields":fields}).to_string()).unwrap();
    let v = Validator::with_schema(Config::new().fail_fast(true).bind(schema));
    v.prepare().unwrap();
    v.check_map(&input).await.unwrap_err();
    ALLOC.store(0, Relaxed);
    BYTES.store(0, Relaxed);
    let err = v.check_map(&input).await.unwrap_err();
    let wide = (ALLOC.load(Relaxed), BYTES.load(Relaxed));
    assert_eq!(err.fields().unwrap()[0].namespace().as_str(), "f0000");
    eprintln!("lookup allocations/bytes: map={map:?} choices={choices:?} wide={wide:?}");
    assert!(map.0 < 96, "{map:?}");
    assert_eq!(choices.0, 0);
    assert!(wide.1 < 8192, "{wide:?}");
}

async fn serde_budgets() {
    #[derive(serde::Serialize)]
    struct Payload {
        name: String,
        rows: Vec<Row>,
    }
    #[derive(serde::Serialize)]
    struct Row {
        id: u32,
        text: String,
        enabled: bool,
    }
    async fn counts(v: &Validator, input: &(impl serde::Serialize + Sync)) -> (usize, usize) {
        v.check_serde(input).await.unwrap();
        ALLOC.store(0, Relaxed);
        BYTES.store(0, Relaxed);
        v.check_serde(input).await.unwrap();
        (ALLOC.load(Relaxed), BYTES.load(Relaxed))
    }
    let validator = |fields| {
        Validator::with_schema(Schema::from_json(json!({"fields":fields}).to_string()).unwrap())
    };
    #[derive(serde::Serialize)]
    struct Floats<T> {
        x: Vec<T>,
    }
    let counted = validator(json!({"x":{"type":"array","rules":"min=1"}}));
    let tiny = counts(
        &counted,
        &Floats {
            x: vec![1.25_f32; 8],
        },
    )
    .await;
    let large = counts(
        &counted,
        &Floats {
            x: vec![1.25_f32; 100_000],
        },
    )
    .await;
    assert!(
        large.0 <= tiny.0 + 1 && large.1 <= tiny.1 + 64,
        "{tiny:?} -> {large:?}"
    );
    assert!(large.1 < 4096, "{large:?}");
    #[derive(serde::Serialize)]
    struct Referenced {
        rows: Vec<f32>,
        note: &'static str,
    }
    let batch = Referenced {
        rows: vec![1.25; 100_000],
        note: "ok",
    };
    for rule in [
        "required_with=rows",
        "required_if(rows=100000)",
        "required|present",
    ] {
        let v = validator(json!({
            "rows":{"type":"array","rules":"min=1"},
            "note":{"type":"string","rules":rule}
        }))
        .alias("present", "required_with=rows")
        .unwrap();
        let cost = counts(&v, &batch).await;
        assert!(cost.1 < 4096, "{rule}: {cost:?}");
    }
    // A dynamic field must still materialize its values. Keep measuring the
    // decimal conversion cost independently from the count-only path.
    let array = validator(json!({"x":{"rules":"min=1"}}));
    let narrow = counts(
        &array,
        &Floats {
            x: vec![1.25_f32; 4096],
        },
    )
    .await;
    let wide = counts(
        &array,
        &Floats {
            x: vec![1.25_f64; 4096],
        },
    )
    .await;
    // Compare against the same JSON representation, including any storage
    // required by serde_json's arbitrary_precision feature.
    assert!(
        narrow.0 <= wide.0 + 4 && narrow.1 <= wide.1 + 512,
        "f32={narrow:?} f64={wide:?}"
    );

    struct Keys(bool);
    impl serde::Serialize for Keys {
        fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            use serde::ser::SerializeMap;
            let mut map = s.serialize_map(Some(4096))?;
            for n in 0..4096 {
                if self.0 {
                    map.serialize_entry(&(n as f32 + 0.25), &true)?;
                } else {
                    map.serialize_entry(&(n as f64 + 0.25), &true)?;
                }
            }
            map.end()
        }
    }
    let ignored = validator(json!({}));
    let narrow_keys = counts(&ignored, &Keys(true)).await;
    let wide_keys = counts(&ignored, &Keys(false)).await;
    // Both encoders allocate just the final key. f64 reserves 24 bytes
    // per spelling instead of serde_json::to_string's 128-byte buffer.
    assert!(
        wide_keys.0 <= narrow_keys.0 + 1 && wide_keys.1 <= narrow_keys.1 + 4096 * 24,
        "{narrow_keys:?} vs {wide_keys:?}"
    );
    assert!(wide_keys.1 < 400_000, "{wide_keys:?}");

    let simple = validator(json!({"name":{"type":"string","rules":"required"}}));
    let mut map = json!({"name":"halo"});
    for i in 0..4096 {
        map[format!("extra{i:04}")] = json!("x");
    }
    let mut payload = Payload {
        name: "halo".into(),
        rows: (1..=1024)
            .map(|id| Row {
                id,
                text: "x".repeat(64),
                enabled: false,
            })
            .collect(),
    };
    let partial = validator(
        json!({"name":{"type":"string","rules":"required"},"rows":{"type":"array","fields":{"id":{"type":"uint","rules":"required"}}}}),
    );
    let keep = validator(json!({"name":{"type":"string"},"rows":{"rules":"required"}}));
    let extra = counts(&simple, &map).await;
    let unused = counts(&simple, &payload).await;
    let selected = counts(&partial, &payload).await;
    let items = validator(json!({
        "name":{"type":"string","rules":"required"},
        "rows":{"rules":"min=1","items":{"fields":{"id":{"type":"uint","rules":"required"}}}}
    }));
    let projected = counts(&items, &payload).await;
    assert!(
        projected.0 <= selected.0 + 4 && projected.1 <= selected.1 + 1024,
        "fields={selected:?} items.fields={projected:?}"
    );
    let retained = counts(&keep, &serde_json::to_value(&payload).unwrap()).await;
    eprintln!(
        "serde calls/bytes: extra={extra:?} unused={unused:?} selected={selected:?} retained={retained:?}"
    );
    assert!(unused.0 < 16 && unused.1 < 4096, "{unused:?}");
    assert!(extra.0 < 5000 && extra.1 < 600000, "{extra:?}");
    // Dev builds unify serde_json/arbitrary_precision, so every retained
    // integer also owns its decimal text. A larger discarded string must
    // add no allocations or bytes to either projection.
    // One JSON object per row plus the root. With preserve_order enabled
    // serde_json also allocates a separate key index for each object.
    let mut object = serde_json::Map::new();
    let key = String::from("id");
    ALLOC.store(0, Relaxed);
    object.insert(key, serde_json::Value::Null);
    let index_cost = ALLOC.load(Relaxed).saturating_sub(1) * (payload.rows.len() + 1);
    assert!(selected.0 < 3300 + index_cost, "{selected:?}");
    assert!(retained.0 < 10000 + index_cost, "{retained:?}");
    #[cfg(feature = "format")]
    let regex = {
        let v = validator(json!({
            "name":{"type":"string","rules":"slug"},
            "rows":{"type":"array","fields":{"id":{"type":"uint","rules":"required"}}}
        }))
        .alias("slug", r#"regex(pattern="^[a-z]+$")"#)
        .unwrap();
        let before = counts(&v, &payload).await;
        (v, before)
    };
    let compare = validator(json!({
        "name":{"type":"string","rules":"match_name"},
        "copy":{"type":"string"},
        "rows":{"type":"array","fields":{"id":{"type":"uint"}}}
    }))
    .alias("match_name", "eq_field=copy|required")
    .unwrap();
    let small = counts(&compare, &payload).await;
    for row in &mut payload.rows {
        row.text = "y".repeat(4096);
    }
    let large = counts(&compare, &payload).await;
    eprintln!("cross-field projection calls/bytes: {small:?} -> {large:?}");
    assert_eq!(large, small);
    assert_eq!(counts(&simple, &payload).await, unused);
    assert_eq!(counts(&partial, &payload).await, selected);
    #[cfg(feature = "format")]
    {
        let after = counts(&regex.0, &payload).await;
        eprintln!("regex projection calls/bytes: {:?} -> {after:?}", regex.1);
        assert_eq!(after, regex.1);
    }
}

async fn parameter_budgets() {
    let v = Validator::new();
    let list = (0..1024)
        .map(|i| format!("Code{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let one = v.compile::<String>(format!("oneofci({list})")).unwrap();
    let none = v.compile::<String>(format!("noneofci({list})")).unwrap();
    let exact = v.compile::<String>(format!("oneof({list})")).unwrap();
    let last = String::from("code1023");
    let other = String::from("unknown");
    let reset = || {
        ALLOC.store(0, Relaxed);
        BYTES.store(0, Relaxed);
    };
    let counts = || (ALLOC.load(Relaxed), BYTES.load(Relaxed));
    reset();
    one.check(&last).await.unwrap();
    none.check(&other).await.unwrap();
    let first = counts();
    assert!(first.0 <= 2 && first.1 < 1024, "{first:?}");
    // Reuse builds the two indexes once. Measure subsequent warm lookups.
    one.check(&last).await.unwrap();
    none.check(&other).await.unwrap();
    reset();
    one.check(&last).await.unwrap();
    let hit = counts();
    reset();
    none.check(&other).await.unwrap();
    let reject_list = counts();
    reset();
    let error = exact.check(&other).await.unwrap_err();
    let failure = counts();
    reset();
    let snapshot = std::hint::black_box(error.fields().unwrap()[0].params().clone());
    let cloned = counts();
    reset();
    one.check(&other).await.unwrap_err();
    let miss = counts();
    eprintln!(
        "params calls/bytes: oneofci={hit:?} noneofci={reject_list:?} oneof/fail={failure:?} clone={cloned:?} oneofci/fail={miss:?}"
    );
    assert_eq!(snapshot.list("values").unwrap().len(), 1024);
    assert_eq!(cloned, (0, 0));
    assert_eq!(hit, (0, 0));
    assert_eq!(reject_list, (0, 0));
    assert!(failure.0 < 12 && failure.1 < 4096, "{failure:?}");
    assert!(miss.0 < 12 && miss.1 < 4096, "{miss:?}");

    // The miss above scanned once. Indexing on reuse needs only a single
    // buffer of positions, not a second copy of the strings.
    let last = String::from("Code1023");
    reset();
    exact.check(&last).await.unwrap();
    let build = counts();
    reset();
    exact.check(&last).await.unwrap();
    let reused = counts();
    eprintln!("exact index calls/bytes: build={build:?} reused={reused:?}");
    assert_eq!(build.0, 1);
    assert!(build.1 <= 1024 * size_of::<usize>());
    assert_eq!(reused, (0, 0));
}

async fn branch_budgets() {
    let v = Validator::new()
        .alias("big", "min=100")
        .unwrap()
        .alias("multiple", "big,big,max=10")
        .unwrap();
    for expr in ["big|required", "multiple|required"] {
        let plan = v.compile::<String>(expr).unwrap();
        let input = "halo".to_owned();
        plan.check(&input).await.unwrap();
        ALLOC.store(0, Relaxed);
        BYTES.store(0, Relaxed);
        for _ in 0..1024 {
            plan.check(&input).await.unwrap();
        }
        let counts = (ALLOC.load(Relaxed), BYTES.load(Relaxed));
        eprintln!("{expr} calls/bytes: {counts:?}");
        assert_eq!(counts, (0, 0));
    }
}

async fn length_budgets() {
    let v = Validator::new();
    let input = "👨‍👩‍👧‍👦".repeat(256);
    for expr in [
        "length(exact=1792)",
        "length(exact=1792,unit=chars)",
        "length(exact=6400,unit=bytes)",
        #[cfg(feature = "graphemes")]
        "length(exact=256,unit=graphemes)",
    ] {
        let plan = v.compile::<String>(expr).unwrap();
        plan.check(&input).await.unwrap();
        ALLOC.store(0, Relaxed);
        BYTES.store(0, Relaxed);
        for _ in 0..32 {
            plan.check(&input).await.unwrap();
        }
        assert_eq!((ALLOC.load(Relaxed), BYTES.load(Relaxed)), (0, 0), "{expr}");
    }
}

async fn text_budgets() {
    let v = Validator::from(Config::new().cache(1));
    let chars: String = (0..4096)
        .map(|i| char::from_u32(0x4e00 + i).unwrap())
        .collect();
    let contains = v.compile::<String>(format!("containsany={chars}")).unwrap();
    let excludes = v.compile::<String>(format!("excludesall={chars}")).unwrap();
    let absent = "z".repeat(1024);
    let last = format!("{absent}{}", chars.chars().last().unwrap());
    #[cfg(feature = "format")]
    let patterns = (0..257)
        .map(|i| {
            v.compile::<String>(format!(r#"regex(pattern="^(z+|item{i})$")"#))
                .unwrap()
        })
        .collect::<Vec<_>>();
    drop(v);
    for round in 0..3 {
        ALLOC.store(0, Relaxed);
        contains.check(&last).await.unwrap();
        excludes.check(&absent).await.unwrap();
        let characters = ALLOC.load(Relaxed);
        #[cfg(feature = "format")]
        {
            ALLOC.store(0, Relaxed);
            for p in &patterns {
                p.check(&absent).await.unwrap();
            }
            let regex = ALLOC.load(Relaxed);
            if round == 2 {
                eprintln!("warm regex rotation allocated {regex} times");
                assert!(regex < 8, "warm regex rotation allocated {regex} times");
            }
        }
        if round == 2 {
            assert_eq!(characters, 0, "warm character sets");
        }
    }
}

async fn execution_budgets() {
    let v = Validator::new();
    let lower = "abc-19".repeat(4096);
    let upper = lower.to_ascii_uppercase();
    for (rule, input) in [
        ("ascii", "abc"),
        ("lowercase", lower.as_str()),
        ("uppercase", upper.as_str()),
        ("eq_ignore_case=AbC", "aBc"),
        ("ne_ignore_case=AbC", "xyz"),
        #[cfg(feature = "format")]
        ("email", "john@example.org"),
        #[cfg(feature = "format")]
        ("duration", "-1h30m0.125s"),
        #[cfg(feature = "network")]
        ("uuid7", "017f22e2-79b0-7cc3-98c4-dc0c0c07398f"),
        #[cfg(feature = "format")]
        ("latitude", "3.12"),
        #[cfg(feature = "format")]
        ("longitude", "-143.123"),
        #[cfg(feature = "format")]
        ("luhn_checksum", "79927398713"),
        #[cfg(feature = "format")]
        ("isbn", "978-4-87311-368-5"),
        #[cfg(feature = "format")]
        ("isbn10", "3 401 01319 X"),
        #[cfg(feature = "format")]
        ("isbn13", "9784873113685"),
        #[cfg(feature = "format")]
        ("issn", "1050-124X"),
        #[cfg(feature = "network")]
        ("ip", "127.0.0.1"),
    ] {
        let plan = v.compile::<&str>(rule).unwrap();
        plan.check(&input).await.unwrap();
        ALLOC.store(0, Relaxed);
        BYTES.store(0, Relaxed);
        for _ in 0..32 {
            plan.check(&input).await.unwrap();
        }
        let counts = (ALLOC.load(Relaxed), BYTES.load(Relaxed));
        assert_eq!(counts, (0, 0), "{rule}");
    }
    #[cfg(feature = "format")]
    {
        let plan = v.compile::<String>("isbn").unwrap();
        let oversized = "1".repeat(1024 * 1024);
        BYTES.store(0, Relaxed);
        plan.check(&oversized).await.unwrap_err();
        let bytes = BYTES.load(Relaxed);
        assert!(bytes < 4096, "{bytes}");
    }
}

#[cfg(feature = "network")]
async fn native_ip_budgets() {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    async fn check<T: Value>(value: T, rule: &str) {
        let plan = Validator::new().compile::<T>(rule).unwrap();
        plan.check(&value).await.unwrap();
        ALLOC.store(0, Relaxed);
        BYTES.store(0, Relaxed);
        for _ in 0..32 {
            plan.check(&value).await.unwrap();
        }
        let cost = (ALLOC.load(Relaxed), BYTES.load(Relaxed));
        assert_eq!(cost, (0, 0), "{rule}");
    }
    check(Ipv4Addr::LOCALHOST, "ipv4,ip").await;
    check(Ipv6Addr::LOCALHOST, "ipv6,ip").await;
    check(IpAddr::V4(Ipv4Addr::LOCALHOST), "ip,ipv4").await;
    check(Some(IpAddr::V6(Ipv6Addr::LOCALHOST)), "ip,ipv6").await;
}

fn schema_budgets() {
    const N: usize = 1000;
    let fields = (0..N)
        .map(|i| {
            (
                format!("f{i}"),
                json!({"type":"string","rules":"required,min=2"}),
            )
        })
        .collect::<serde_json::Map<_, _>>();
    let text = json!({"fields":fields}).to_string();
    ALLOC.store(0, Relaxed);
    BYTES.store(0, Relaxed);
    let schema = Schema::from_json(&text).unwrap();
    let cost = (ALLOC.load(Relaxed), BYTES.load(Relaxed));
    assert!(cost.0 < 20 * N, "schema parse: {cost:?}");
    drop(std::hint::black_box(schema));
}

async fn entry_budgets() {
    let validator = Validator::with_schema(Schema::from_yaml(
        "fields: {xs: {items: {type: int, rules: gt=0}}, labels: {keys: {rules: required}, values: {type: string, rules: ascii}}}"
    ).unwrap());
    let labels = (0..2048)
        .map(|i| (i.to_string(), json!("ok")))
        .collect::<serde_json::Map<_, _>>();
    let input = json!({"xs":vec![1;2048],"labels":labels});
    validator.check_map(&input).await.unwrap();
    ALLOC.store(0, Relaxed);
    validator.check_map(&input).await.unwrap();
    let calls = ALLOC.load(Relaxed);
    assert!(calls < 64, "schema entries allocated {calls} times");
}

async fn context_budgets() {
    use std::sync::Arc;

    let tenant = Arc::new(42_u64);
    let validator = Validator::new();
    let plan = validator.compile::<i64>("min=1").unwrap();
    validator.value(&1_i64, "min=1").await.unwrap();
    plan.check(&1).await.unwrap();

    ALLOC.store(0, Relaxed);
    for _ in 0..32 {
        let request = validator.with_context(Arc::clone(&tenant));
        assert_eq!(*request.context::<u64>().unwrap(), 42);
        request.value(&1_i64, "min=1").await.unwrap();
        plan.with_context(Arc::clone(&tenant))
            .check(&1)
            .await
            .unwrap();
    }
    let calls = ALLOC.load(Relaxed);
    assert_eq!(
        calls, 0,
        "binding a request and running warm built-in rules"
    );
    assert_eq!(Arc::strong_count(&tenant), 1);
}

async fn path_budgets() {
    struct Reject(bool);
    impl Rule for Reject {
        async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
            if self.0 {
                std::hint::black_box((field.namespace(), field.struct_namespace(), field.field()));
            }
            Ok(false)
        }
    }
    #[derive(Validate)]
    struct Item {
        #[serde(rename = "wireID")]
        #[validate(reject)]
        id: u32,
    }
    #[derive(Validate)]
    struct Input {
        #[validate(dive(nested))]
        items: Vec<Item>,
    }
    let input = Input {
        items: (0..256).map(|id| Item { id }).collect(),
    };
    let measure = async |read| {
        let v = Validator::new().rule("reject", Reject(read)).unwrap();
        v.validate(&input).await.unwrap_err();
        ALLOC.store(0, Relaxed);
        BYTES.store(0, Relaxed);
        let errors = v.validate(&input).await.unwrap_err().into_fields().unwrap();
        let cost = (ALLOC.load(Relaxed), BYTES.load(Relaxed));
        assert_eq!(errors.len(), 256);
        assert_eq!(errors[255].namespace().as_str(), "items[255].wireID");
        cost
    };
    let silent = measure(false).await;
    let read = measure(true).await;
    assert!(
        read.0 <= silent.0 + 4 && read.1 <= silent.1 + 512,
        "silent={silent:?} read={read:?}"
    );
}
