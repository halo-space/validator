use halo::validator::prelude::*;
use serde::{Serialize, Serializer, ser::SerializeMap};
use serde_json::{Value as Json, json, value::RawValue};
use std::sync::atomic::{AtomicUsize, Ordering};

fn schema(fields: Json) -> Schema {
    Schema::from_json(json!({"fields": fields}).to_string()).unwrap()
}

#[tokio::test]
async fn arrays_keep_positions_and_unique_uses_declared_nested_paths() {
    let s = schema(json!({
        "rows":{"type":"array","rules":"ids","fields":{
            "inner":{"fields":{"id":{"type":"uint","rules":"required"}}}
        }}
    }));
    let v = Validator::with_schema(s)
        .alias("ids", "min=2,unique(inner.id)")
        .unwrap();
    let mut data = json!({"rows":[
        {"inner":{"id":1,"other":"one"}},
        {"inner":{"id":2,"other":"two"}}
    ]});
    v.check_serde(&data).await.unwrap();
    data["rows"][1]["inner"]["id"] = json!(1);
    let err = v.check_serde(&data).await.unwrap_err();
    assert_eq!(err.fields().unwrap()[0].reason(), "unique");
    data["rows"] = json!([{"inner":{"id":1}},false,{"inner":{"other":true}}]);
    let err = v.check_serde(&data).await.unwrap_err();
    let fields = err.fields().unwrap();
    assert_eq!(
        fields,
        v.check_map(&data).await.unwrap_err().fields().unwrap()
    );
    assert_eq!(fields[0].namespace().as_str(), "rows[1]");
    assert_eq!(fields[1].namespace().as_str(), "rows[2].inner.id");
}

#[tokio::test]
async fn object_presence_and_length_include_undeclared_members() {
    let v = Validator::with_schema(schema(json!({
        "profile":{"rules":"omitempty","fields":{"name":{"rules":"required"}}},
        "meta":{"rules":"length(exact=2)","fields":{}}
    })));
    let data = json!({"profile":{"other":true},"meta":{"x":1,"y":2}});
    let err = v.check_serde(&data).await.unwrap_err();
    assert_eq!(err.fields().unwrap().len(), 1);
    assert_eq!(
        err.fields().unwrap()[0].namespace().as_str(),
        "profile.name"
    );
}

struct Observe;
impl Rule for Observe {
    async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
        let other = field.sibling("rows").unwrap();
        tokio::task::yield_now().await;
        let row = other.array_items().unwrap().next().unwrap();
        Ok(row.len() == Some(2)
            && row
                .map_values()
                .unwrap()
                .any(|x| x.string().as_deref() == Some("visible")))
    }
}

#[tokio::test]
async fn extensions_and_field_rules_can_still_see_complete_siblings() {
    let v = Validator::with_schema(schema(json!({
        "rows":{"type":"array","fields":{"id":{"type":"int"}}},
        "other":{"rules":"inspect_alias"}
    })))
    .rule("inspect", Observe)
    .unwrap()
    .alias("inspect_alias", "inspect")
    .unwrap();
    v.check_serde(&json!({"rows":[{"id":1,"extra":"visible"}],"other":true}))
        .await
        .unwrap();
    let v = Validator::with_schema(schema(json!({
        "profile":{"fields":{"name":{"type":"string"}}},
        "other":{"rules":[{"required_if":{"profile":"2"}}]}
    })));
    let data = json!({"profile":{"name":"x","extra":true}});
    assert_eq!(
        v.check_serde(&data).await.unwrap_err().fields(),
        v.check_map(&data).await.unwrap_err().fields()
    );
}

struct Count(AtomicUsize);
impl Serialize for Count {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        assert_eq!(self.0.fetch_add(1, Ordering::Relaxed), 0);
        s.serialize_str("name")
    }
}

#[tokio::test]
async fn both_kept_and_discarded_values_are_serialized_once() {
    #[derive(Serialize)]
    struct Data {
        name: Count,
        extra: Option<Vec<Count>>,
    }
    let data = Data {
        name: Count(0.into()),
        extra: Some(vec![Count(0.into())]),
    };
    let v = Validator::with_schema(schema(json!({"name":{"rules":"required"}})));
    v.check_serde(&data).await.unwrap();
    assert_eq!(data.name.0.load(Ordering::Relaxed), 1);
    assert_eq!(data.extra.unwrap()[0].0.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn hidden_errors_precede_validation_even_in_fail_fast_mode() {
    #[derive(Serialize)]
    struct Data<T> {
        name: &'static str,
        rows: Vec<T>,
    }
    struct Collision;
    impl Serialize for Collision {
        fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            let mut m = s.serialize_map(Some(usize::MAX))?;
            m.serialize_entry(&1u8, "one")?;
            m.serialize_entry("1", "again")?;
            m.end()
        }
    }
    let s = schema(json!({"name":{"rules":"required"}}));
    let v = Validator::with_schema(Config::new().fail_fast(true).bind(s));
    let raw = RawValue::from_string(r#"{"extra":[{"x":1,"x":2}]}"#.to_owned()).unwrap();
    for result in [
        v.check_serde(&Data {
            name: "",
            rows: vec![Collision],
        })
        .await,
        v.check_serde(&Data {
            name: "",
            rows: vec![raw],
        })
        .await,
        v.check_serde(&Data {
            name: "",
            rows: vec![f32::NAN],
        })
        .await,
        v.check_serde(&Data {
            name: "",
            rows: vec![f64::NEG_INFINITY],
        })
        .await,
    ] {
        assert!(
            matches!(result, Err(Error::InvalidData { .. })),
            "{result:?}"
        );
    }
}

#[tokio::test]
async fn variants_wrappers_and_raw_json_follow_the_same_schema() {
    #[derive(Serialize)]
    enum Event {
        Single(Option<String>),
        Pair(u32, u32),
        Named { name: String, extra: u8 },
    }
    let v = Validator::with_schema(schema(json!({
        "Single":{"type":"string","rules":"min=3"},
        "Pair":{"type":"array","rules":"length(exact=3)"},
        "Named":{"fields":{"name":{"rules":"required"}}}
    })));
    for event in [
        Event::Single(Some("x".into())),
        Event::Pair(1, 2),
        Event::Named {
            name: String::new(),
            extra: 3,
        },
    ] {
        let data = serde_json::to_value(&event).unwrap();
        let raw = RawValue::from_string(data.to_string()).unwrap();
        let expected = v.check_map(&data).await.unwrap_err();
        assert_eq!(expected.fields().unwrap().len(), 1);
        for result in [v.check_serde(&event).await, v.check_serde(&raw).await] {
            assert_eq!(result.unwrap_err().fields(), expected.fields());
        }
    }
}

#[tokio::test]
async fn projected_numbers_are_checked_before_rules_even_in_raw_json() {
    let discarded = Validator::with_schema(schema(json!({"name":{"rules":"required"}})));
    let early = Validator::with_schema(
        Config::new()
            .fail_fast(true)
            .bind(schema(json!({"a":{"rules":"required"},"z":{}}))),
    );
    for number in [
        "1e400",
        "-1e400",
        "340282366920938463463374607431768211456",
        "-170141183460469231731687303715884105729",
    ] {
        let text = format!(r#"{{"name":"ok","z":{number}}}"#);
        let data: Json = serde_json::from_str(&text).unwrap();
        let raw = RawValue::from_string(text).unwrap();
        let nested =
            RawValue::from_string(format!(r#"{{"name":"ok","extra":[{{"n":{number}}}]}}"#))
                .unwrap();
        assert!(matches!(
            discarded.check_serde(&nested).await,
            Err(Error::InvalidData { .. })
        ));
        for v in [&discarded, &early] {
            for result in [v.check_serde(&data).await, v.check_serde(&raw).await] {
                assert!(
                    matches!(result, Err(Error::InvalidData { .. })),
                    "{number}: {result:?}"
                );
            }
        }
    }
    for number in [
        i128::MIN.to_string(),
        u128::MAX.to_string(),
        "1.25e200".into(),
    ] {
        let text = format!(r#"{{"name":"ok","extra":[{{"n":{number}}}]}}"#);
        let raw = RawValue::from_string(text).unwrap();
        discarded.check_serde(&raw).await.unwrap();
    }
}

#[tokio::test]
async fn config_extensions_in_alternatives_preserve_sibling_data() {
    // With format disabled a user can give an extension the same name as a
    // built-in. Projection must follow the actual binding, not the spelling.
    let name = if cfg!(feature = "format") {
        "inspect"
    } else {
        "regex"
    };
    let config = Config::new()
        .rule(name, Observe)
        .unwrap()
        .alias("inspect_alias", format!("eq=false|{name}"))
        .unwrap();
    let v = Validator::with_schema(config.bind(schema(json!({
        "rows":{"type":"array","fields":{"id":{"type":"int"}}},
        "other":{"type":"boolean","rules":"inspect_alias"}
    }))));
    v.check_serde(&json!({"rows":[{"id":1,"extra":"visible"}],"other":true}))
        .await
        .unwrap();
}

#[tokio::test]
async fn sibling_dependencies_keep_direct_nested_and_literal_object_targets() {
    for (rule, confirm) in [
        ("isdefault|eq_field=profile", json!({"id":1})),
        ("isdefault|eq_field=profile.inner", json!({"id":1})),
        ("required_if(meta.info=2)", Json::Null),
        ("required_with(meta.info)", Json::Null),
    ] {
        let fields = json!({
            "profile":{"fields":{"inner":{"fields":{"id":{}}}}},
            "meta.info":{"fields":{"id":{}}},
            "confirm":{"type":"object","rules":"verify"}
        });
        let v = Validator::with_schema(schema(fields))
            .alias("verify", rule)
            .unwrap();
        let data = json!({
            "profile":{"inner":{"id":1,"extra":true},"extra":true},
            "meta.info":{"extra":true,"extra2":true},
            "confirm":confirm
        });
        let expected = v.check_map(&data).await.unwrap_err();
        let raw = RawValue::from_string(data.to_string()).unwrap();
        for result in [v.check_serde(&data).await, v.check_serde(&raw).await] {
            assert_eq!(result.unwrap_err().fields(), expected.fields(), "{rule}");
        }
    }
}

#[tokio::test]
async fn extension_with_explicit_target_can_read_other_siblings() {
    struct Inspect;
    impl Rule for Inspect {
        fn signature(&self) -> Signature {
            Signature::field("compare")
        }
        async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
            assert_eq!(field.params().text("compare"), Some("name"));
            Observe.check(field).await
        }
    }
    let v = Validator::with_schema(schema(json!({
        "rows":{"type":"array","fields":{"id":{"type":"int"}}},
        "name":{"type":"string"},
        "other":{"rules":"inspect=name"}
    })))
    .rule("inspect", Inspect)
    .unwrap();
    v.check_serde(&json!({"name":"halo","rows":[{"id":1,"extra":"visible"}],"other":true}))
        .await
        .unwrap();
}

#[tokio::test]
async fn counted_arrays_match_unprojected_inputs_and_embedded_json() {
    for rule in [
        "required",
        "isdefault",
        "omitempty,min=2",
        "bounds",
        "length(exact=1)|length(exact=3)",
        "eq=1",
        "ne=2",
        "gt=1",
        "gte=1",
        "lt=2",
        "lte=2",
    ] {
        let v = Validator::with_schema(schema(json!({"rows":{"type":"array","rules":rule}})))
            .alias("bounds", "required,range(min=2,max=3)")
            .unwrap();
        v.prepare().unwrap();
        for data in [
            json!({}),
            json!({"rows":null}),
            json!({"rows":false}),
            json!({"rows":2}),
            json!({"rows":{"a":[1,2]}}),
            json!({"rows":[]}),
            json!({"rows":[999]}),
            json!({"rows":[0]}),
            json!({"rows":[1,2]}),
            json!({"rows":[null, false, [2,3]]}),
            json!({"rows":[1,2,3,4]}),
        ] {
            let raw = RawValue::from_string(data.to_string()).unwrap();
            let expected = v.check_map(&data).await;
            for result in [v.check_serde(&data).await, v.check_serde(&raw).await] {
                match (&expected, result) {
                    (Ok(()), Ok(())) => {}
                    (Err(left), Err(right)) => {
                        assert!(left.fields().is_some());
                        assert_eq!(left.fields(), right.fields(), "{rule}: {data}");
                    }
                    (left, right) => panic!("{rule}: {data}: {left:?} vs {right:?}"),
                }
            }
        }
    }
}

#[tokio::test]
async fn counted_arrays_use_actual_events_including_tuples_and_bytes() {
    use serde::ser::SerializeSeq;
    #[derive(Serialize)]
    struct Data<T> {
        rows: T,
    }
    struct Hint(Option<usize>);
    impl Serialize for Hint {
        fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            let mut seq = s.serialize_seq(self.0)?;
            seq.serialize_element("a")?;
            seq.serialize_element(&[1, 2, 3])?;
            seq.end()
        }
    }
    struct Bytes;
    impl Serialize for Bytes {
        fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            s.serialize_bytes(&[0, 255])
        }
    }
    let v = Validator::with_schema(schema(
        json!({"rows":{"type":"array","rules":"length(exact=2)"}}),
    ));
    for hint in [None, Some(0), Some(usize::MAX)] {
        v.check_serde(&Data { rows: Hint(hint) }).await.unwrap();
    }
    v.check_serde(&Data { rows: Bytes }).await.unwrap();
    v.check_serde(&Data {
        rows: Some(("x", 1)),
    })
    .await
    .unwrap();
    let data = Data {
        rows: [Count(0.into()), Count(0.into())],
    };
    v.check_serde(&data).await.unwrap();
    assert!(
        data.rows
            .iter()
            .all(|entry| entry.0.load(Ordering::Relaxed) == 1)
    );
}

#[tokio::test]
async fn array_projection_respects_full_parents_and_reused_frames() {
    let leaf = json!({"type":"array","rules":"length(exact=1)"});
    let v = Validator::with_schema(schema(json!({
        "a":{"fields":{"items":leaf}},
        "b":{"rules":"required","fields":{"items":leaf}},
        "c":{"type":"array","fields":{"items":leaf}},
        "d":{"type":"array","rules":"required","fields":{}},
        "e":{"type":"array","rules":"unique"}
    })));
    let mut data = json!({
        "a":{"items":[999]}, "b":{"items":[999]},
        "c":[{"items":[2]}, {"items":[999]}], "d":[{}], "e":[1,2]
    });
    v.check_map(&data).await.unwrap();
    v.check_serde(&data).await.unwrap();
    data["b"]["items"] = json!([1, 2]);
    data["c"][1]["items"] = json!([]);
    data["d"] = json!([false]);
    data["e"] = json!([1, 1]);
    let err = v.check_serde(&data).await.unwrap_err();
    assert_eq!(err.fields().unwrap().len(), 4);
    assert_eq!(err.fields(), v.check_map(&data).await.unwrap_err().fields());
}

#[tokio::test]
async fn counted_arrays_do_not_short_circuit_invalid_elements() {
    #[derive(Serialize)]
    struct Data {
        rows: Vec<f64>,
    }
    let v = Validator::with_schema(Config::new().fail_fast(true).bind(schema(json!({
        "first":{"rules":"required"},
        "rows":{"type":"array","rules":"max=1"}
    }))));
    let data = Data {
        rows: vec![1., 2., f64::NAN],
    };
    assert!(matches!(
        v.check_serde(&data).await,
        Err(Error::InvalidData { .. })
    ));
    for raw in [r#"{"rows":[1,2,{"k":1,"k":2}]}"#, r#"{"rows":[1,2,1e400]}"#] {
        let input = RawValue::from_string(raw.into()).unwrap();
        assert!(matches!(
            v.check_serde(&input).await,
            Err(Error::InvalidData { .. })
        ));
    }
}

#[tokio::test]
async fn array_contents_remain_available_to_sibling_rules() {
    let v = Validator::with_schema(schema(json!({
        "rows":{"type":"array","rules":"min=1"},
        "other":{"rules":"inspect"}
    })))
    .rule("inspect", Observe)
    .unwrap();
    v.check_serde(&json!({"rows":[{"id":1,"extra":"visible"}],"other":true}))
        .await
        .unwrap();
    let v = Validator::with_schema(schema(json!({
        "rows":{"type":"array","rules":"required"},
        "other":{"rules":[{"required_if":{"rows":"2"}}]}
    })));
    let data = json!({"rows":[1,2]});
    let expected = v.check_map(&data).await.unwrap_err();
    assert_eq!(
        v.check_serde(&data).await.unwrap_err().fields(),
        expected.fields()
    );
}

async fn same_projection(v: &Validator, data: &Json) {
    let raw = RawValue::from_string(data.to_string()).unwrap();
    let expected = v.check_map(data).await;
    for actual in [v.check_serde(data).await, v.check_serde(&raw).await] {
        match (&expected, actual) {
            (Ok(()), Ok(())) => {}
            (Err(Error::Failed(a)), Err(Error::Failed(b))) => assert_eq!(*a, b, "{data}"),
            (expected, actual) => panic!("map={expected:?}, projected={actual:?}, data={data}"),
        }
    }
}

#[tokio::test]
async fn sibling_counts_handle_aliases_alternatives_and_wrong_types() {
    for rule in [
        "required_with=rows",
        "required_without=rows",
        "required_if(rows=2)",
        "required_unless(rows=0)",
        "isdefault|gt_field=rows",
        "eq_field=rows",
    ] {
        let v = Validator::with_schema(schema(json!({
            "a":{"type":"array","rules":"policy"},
            "rows":{"type":"array","rules":"max=3"}
        })))
        .alias("policy", rule)
        .unwrap();
        v.prepare().unwrap();
        for rows in [
            Json::Null,
            json!([]),
            json!([999]),
            json!([1, 2]),
            json!([1, 2, 3, 4]),
            json!({"a":1,"b":2}),
            json!("ab"),
        ] {
            for a in [json!([]), json!([2]), json!([1, 2])] {
                same_projection(&v, &json!({"a":a,"rows":rows})).await;
            }
        }
        same_projection(&v, &json!({})).await;
    }
}

#[tokio::test]
async fn counted_paths_follow_full_ancestors_and_frame_reuse() {
    let rows = json!({"type":"array","rules":"min=1"});
    let group = json!({"fields":{
        "details":{"fields":{"rows":rows}},
        "copy":{"type":"array","rules":"eq_field=details.rows"}
    }});
    let v = Validator::with_schema(schema(json!({
        "a":group,
        "b":group,
        "b_size":{"type":"object","rules":"eq_field=b.details"},
        "c":{"type":"array","fields":group["fields"]},
        "copy":{"type":"array","rules":"eq_field=a.details.rows"},
        "literal.rows":rows,
        "note":{"rules":"required_if(literal.rows=2)"}
    })));
    let one = json!({"copy":[2],"details":{"rows":[999]}});
    let two = json!({"copy":[3,4],"details":{"rows":[1,2]}});
    let mut data = json!({
        "a":one, "b":two, "b_size":{"rows":[1,2]},
        "c":[two,one], "copy":[2], "literal.rows":[1,2],"note":"ok"
    });
    v.check_map(&data).await.unwrap();
    same_projection(&v, &data).await;
    data["a"]["details"]["rows"] = json!([1, 2]);
    data["b"]["details"]["rows"] = json!([999]);
    data["note"] = Json::Null;
    data["c"][1]["copy"] = json!([1, 2]);
    assert_eq!(
        v.check_map(&data)
            .await
            .unwrap_err()
            .fields()
            .unwrap()
            .len(),
        5
    );
    same_projection(&v, &data).await;
}

#[tokio::test]
async fn sibling_length_never_hides_element_reads_or_invalid_input() {
    let v = Validator::with_schema(schema(json!({
        "rows":{"type":"array","rules":"max=1|distinct"},
        "note":{"rules":"required_if(rows=2)"}
    })))
    .alias("distinct", "unique")
    .unwrap();
    let data = json!({"rows":[1,1],"note":"ok"});
    v.check_map(&data).await.unwrap_err();
    same_projection(&v, &data).await;

    let v = Validator::with_schema(schema(json!({
        "rows":{"type":"array","rules":"required"},
        "note":{"rules":"required_if(rows=2)"}
    })));
    for raw in [r#"{"rows":[1,2,{"k":1,"k":2}]}"#, r#"{"rows":[1,2,1e400]}"#] {
        let data = RawValue::from_string(raw.to_owned()).unwrap();
        assert!(matches!(
            v.check_serde(&data).await,
            Err(Error::InvalidData { .. })
        ));
    }
    #[derive(Serialize)]
    struct Floats {
        rows: Vec<f64>,
    }
    assert!(matches!(
        v.check_serde(&Floats {
            rows: vec![1., f64::NAN]
        })
        .await,
        Err(Error::InvalidData { .. })
    ));
}

#[tokio::test]
async fn explicit_items_preserve_indices_strict_keys_and_counted_paths() {
    let rows = json!({
        "rules":"min=1",
        "items":{"deny_unknown_fields":true,"fields":{
            "details":{"fields":{"ids":{"type":"array","rules":"min=1"}}},
            "copy":{"type":"array","rules":"eq_field=details.ids"}
        }}
    });
    let v = Validator::with_schema(schema(json!({
        "matrix":{"items":rows},
        "full":{"rules":"required","fields":{"matrix":{"items":rows}}},
        "lists":{"items":{"type":"array","rules":"length(exact=1)"}}
    })));
    let row = json!({"details":{"ids":[999],"ignored":true},"copy":[42]});
    let mut data = json!({"matrix":[[row]],"full":{"matrix":[[row]]},"lists":[[999],["a"]]});
    v.check_map(&data).await.unwrap();
    same_projection(&v, &data).await;
    data["matrix"] = json!([[null, 2, row, {"copy":[0,1],"details":{"ids":[999]},"a.b":true}],[]]);
    data["full"]["matrix"][0][0]["copy"] = json!([2, 3]);
    data["lists"] = json!([[999], [], [1, 2], null, "bad"]);
    same_projection(&v, &data).await;
    let errors = v
        .check_serde(&data)
        .await
        .unwrap_err()
        .into_fields()
        .unwrap();
    assert_eq!(
        errors
            .iter()
            .map(|e| e.namespace().as_str())
            .collect::<Vec<_>>(),
        [
            "full.matrix[0][0].copy",
            "lists[1]",
            "lists[2]",
            "lists[3]",
            "lists[4]",
            "matrix[0][0]",
            "matrix[0][1]",
            "matrix[0][3].copy",
            r#"matrix[0][3]["a.b"]"#,
            "matrix[1]"
        ]
    );
}

#[tokio::test]
async fn explicit_items_keep_full_data_for_observers_and_object_rules() {
    let v = Validator::with_schema(schema(json!({
        "rows":{"items":{"fields":{"id":{"type":"uint"}}}},
        "other":{"rules":"inspect"}
    })))
    .rule("inspect", Observe)
    .unwrap();
    let data = json!({"rows":[{"id":1,"extra":"visible"}],"other":true});
    v.check_serde(&data).await.unwrap();
    same_projection(&v, &data).await;

    let v = Validator::with_schema(schema(json!({
        "rows":{"items":{"rules":"length(exact=2)","fields":{"id":{"rules":"required"}}}}
    })));
    v.check_serde(&data).await.unwrap();
    same_projection(
        &v,
        &json!({"rows":[{"id":1}, {}, null, {"extra":true,"a":0}]}),
    )
    .await;
}

#[tokio::test]
async fn discarded_item_fields_still_reject_invalid_data() {
    #[derive(Serialize)]
    struct Input {
        rows: Vec<Row>,
    }
    #[derive(Serialize)]
    struct Row {
        ignored: f64,
    }
    let v = Validator::with_schema(Config::new().fail_fast(true).bind(schema(json!({
        "rows":{"items":{"fields":{"id":{"rules":"required"}}}}
    }))));
    let data = Input {
        rows: vec![
            Row { ignored: 0.0 },
            Row {
                ignored: f64::INFINITY,
            },
        ],
    };
    assert!(matches!(
        v.check_serde(&data).await,
        Err(Error::InvalidData { .. })
    ));
    let raw = RawValue::from_string(r#"{"rows":[{"other":{"k":1,"k":2}}]}"#.into()).unwrap();
    assert!(matches!(
        v.check_serde(&raw).await,
        Err(Error::InvalidData { .. })
    ));
}
