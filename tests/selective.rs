use std::collections::BTreeMap;
use std::sync::Mutex;

use halo::validator::prelude::*;

#[derive(Validate)]
struct FlatUser {
    #[validate(required)]
    name: String,

    #[validate(required)]
    email: String,
}

#[derive(Validate)]
struct Profile {
    #[validate(required)]
    email: String,

    #[validate(required)]
    display_name: String,
}

#[derive(Validate)]
struct NestedUser {
    #[validate(required)]
    name: String,

    #[validate(nested)]
    profile: Profile,
}

#[derive(Validate)]
struct Member {
    #[validate(required)]
    email: String,

    #[validate(required)]
    name: String,
}

#[derive(Validate)]
struct Team {
    #[validate(dive(required, nested))]
    members: Vec<Member>,
}

#[derive(Validate)]
struct Labels {
    #[validate(dive(keys(required), values(required)))]
    values: BTreeMap<String, String>,
}

#[derive(Validate)]
#[validate(check = "check_pair")]
struct CheckedPair {
    left: String,
    right: String,
}

#[derive(Validate)]
struct RuntimeAlias {
    #[validate(alias = "missing_alias")]
    hidden: String,

    #[validate(required)]
    visible: String,
}

#[derive(Validate)]
#[validate(check = "check_nested_path")]
struct CheckedNestedPath {
    profile: Profile,
}

async fn check_pair(value: &CheckedPair, valid: &mut halo::validator::valid::Valid<'_>) {
    let _equal = value.left == value.right;
    valid.field("left").rule("pair").push();
    valid.field("right").rule("pair").push();
}

async fn check_nested_path(
    value: &CheckedNestedPath,
    valid: &mut halo::validator::valid::Valid<'_>,
) {
    let _ = &value.profile;
    valid.field("profile.email").rule("nested_pair").push();
}

fn namespaces(error: Error) -> Vec<String> {
    error
        .into_fields()
        .expect("validation failure must contain field errors")
        .into_iter()
        .map(|field| field.namespace().as_str().to_owned())
        .collect()
}

#[tokio::test]
async fn partial_and_except_select_top_level_fields() {
    let value = FlatUser {
        name: String::new(),
        email: String::new(),
    };

    let partial = Validator::new()
        .partial(&value, ["email"])
        .await
        .expect_err("selected email must fail");
    assert_eq!(namespaces(partial), ["FlatUser.email"]);

    let except = Validator::new()
        .except(&value, ["email"])
        .await
        .expect_err("non-excluded name must fail");
    assert_eq!(namespaces(except), ["FlatUser.name"]);
}

#[tokio::test]
async fn partial_selects_nested_field_or_complete_subtree() {
    let value = NestedUser {
        name: String::new(),
        profile: Profile {
            email: String::new(),
            display_name: String::new(),
        },
    };

    let field = Validator::new()
        .partial(&value, ["profile.email"])
        .await
        .expect_err("selected nested email must fail");
    assert_eq!(namespaces(field), ["NestedUser.profile.email"]);

    let subtree = Validator::new()
        .partial(&value, ["profile"])
        .await
        .expect_err("selected profile subtree must fail");
    assert_eq!(
        namespaces(subtree),
        [
            "NestedUser.profile.email",
            "NestedUser.profile.display_name"
        ]
    );
}

#[tokio::test]
async fn except_skips_only_selected_nested_subtree() {
    let value = NestedUser {
        name: String::new(),
        profile: Profile {
            email: String::new(),
            display_name: String::new(),
        },
    };

    let error = Validator::new()
        .except(&value, ["profile.email"])
        .await
        .expect_err("remaining fields must fail");
    assert_eq!(
        namespaces(error),
        ["NestedUser.name", "NestedUser.profile.display_name"]
    );
}

#[tokio::test]
async fn partial_selects_one_dive_index() {
    let value = Team {
        members: vec![
            Member {
                email: String::new(),
                name: String::new(),
            },
            Member {
                email: String::new(),
                name: String::new(),
            },
        ],
    };

    let error = Validator::new()
        .partial(&value, ["members[0].email"])
        .await
        .expect_err("selected collection field must fail");
    assert_eq!(namespaces(error), ["Team.members[0].email"]);
}

#[tokio::test]
async fn except_one_dive_field_keeps_other_indices() {
    let value = Team {
        members: vec![
            Member {
                email: String::new(),
                name: String::new(),
            },
            Member {
                email: String::new(),
                name: String::new(),
            },
        ],
    };

    let error = Validator::new()
        .except(&value, ["members[0].email"])
        .await
        .expect_err("remaining collection fields must fail");
    assert_eq!(
        namespaces(error),
        [
            "Team.members[0].name",
            "Team.members[1].email",
            "Team.members[1].name"
        ]
    );
}

#[tokio::test]
async fn partial_matches_map_entry_namespace() {
    let value = Labels {
        values: BTreeMap::from([
            ("other".to_owned(), String::new()),
            ("source".to_owned(), String::new()),
        ]),
    };

    let error = Validator::new()
        .partial(&value, [r#"values["source"]"#])
        .await
        .expect_err("selected map value must fail");
    assert_eq!(namespaces(error), [r#"Labels.values["source"]"#]);
}

#[tokio::test]
async fn filter_uses_positive_relative_namespace_semantics() {
    let value = NestedUser {
        name: String::new(),
        profile: Profile {
            email: String::new(),
            display_name: String::new(),
        },
    };
    let visited = Mutex::new(Vec::new());

    let error = Validator::new()
        .filter(&value, |namespace| {
            visited.lock().unwrap().push(namespace.as_str().to_owned());
            matches!(namespace.as_str(), "profile" | "profile.email")
        })
        .await
        .expect_err("retained email must fail");

    assert_eq!(namespaces(error), ["NestedUser.profile.email"]);
    assert!(visited.lock().unwrap().contains(&"profile".to_owned()));
    assert!(
        visited
            .lock()
            .unwrap()
            .contains(&"profile.email".to_owned())
    );
}

#[tokio::test]
async fn selective_validation_filters_struct_level_errors() {
    let value = CheckedPair {
        left: String::new(),
        right: String::new(),
    };

    let partial = Validator::new()
        .partial(&value, ["right"])
        .await
        .expect_err("selected struct error must remain");
    assert_eq!(namespaces(partial), ["CheckedPair.right"]);

    let except = Validator::new()
        .except(&value, ["right"])
        .await
        .expect_err("non-excluded struct error must remain");
    assert_eq!(namespaces(except), ["CheckedPair.left"]);
}

#[tokio::test]
async fn unselected_field_does_not_preflight_runtime_alias() {
    let value = RuntimeAlias {
        hidden: String::new(),
        visible: "visible".to_owned(),
    };

    Validator::new()
        .partial(&value, ["visible"])
        .await
        .expect("unselected alias must not be resolved");
    assert!(Validator::new().validate(&value).await.is_err());
}

#[tokio::test]
async fn empty_selectors_have_stable_meaning() {
    let value = FlatUser {
        name: String::new(),
        email: String::new(),
    };

    Validator::new()
        .partial(&value, std::iter::empty::<&str>())
        .await
        .expect("empty partial selector validates nothing");
    assert!(
        Validator::new()
            .except(&value, std::iter::empty::<&str>())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn unknown_selectors_return_framework_errors() {
    let value = FlatUser {
        name: String::new(),
        email: String::new(),
    };

    assert!(matches!(
        Validator::new().partial(&value, ["emali"]).await,
        Err(Error::UnknownField { field }) if field == "emali"
    ));
    assert!(matches!(
        Validator::new().except(&value, ["profile.email"]).await,
        Err(Error::UnknownField { field }) if field == "profile.email"
    ));
}

#[tokio::test]
async fn filter_rejecting_a_parent_skips_its_complete_subtree() {
    let value = CheckedNestedPath {
        profile: Profile {
            email: String::new(),
            display_name: String::new(),
        },
    };

    Validator::new()
        .filter(&value, |namespace| namespace.as_str() == "profile.email")
        .await
        .expect("a rejected parent must suppress descendant field and struct errors");
}

#[tokio::test]
async fn overlapping_exclusions_check_declarations_without_running_skipped_rules() {
    #[derive(Validate)]
    struct Input {
        #[validate(nested)]
        user: RuntimeAlias,
        #[validate(nested)]
        other: Option<RuntimeAlias>,
        #[validate(required)]
        visible: String,
    }
    let mut input = Input {
        user: RuntimeAlias {
            hidden: String::new(),
            visible: String::new(),
        },
        other: None,
        visible: "ok".into(),
    };
    let v = Validator::new();
    for pair in [["user", "user.hidden"], ["user.hidden", "user"]] {
        v.except(&input, pair).await.unwrap();
    }
    v.except(&input, ["user", "other", "other.visible"])
        .await
        .unwrap();
    for path in ["user.typo", "user.hidden.typo", "other.typo", "user."] {
        assert!(matches!(
            v.except(&input, ["user", "other", path]).await,
            Err(Error::UnknownField { field }) if field == path
        ));
    }
    input.visible.clear();
    let err = v.except(&input, ["user", "user.hidden"]).await.unwrap_err();
    assert_eq!(namespaces(err), ["Input.visible"]);
}

#[tokio::test]
async fn overlapping_exclusions_resolve_concrete_entries_and_escaped_map_keys() {
    #[derive(Validate)]
    struct Input {
        #[validate(dive(nested))]
        rows: Vec<Option<Member>>,
        #[validate(dive(keys(required), values(dive(nested))))]
        groups: BTreeMap<String, Vec<Member>>,
    }
    let member = || Member {
        name: String::new(),
        email: String::new(),
    };
    let input = Input {
        rows: vec![Some(member()), None],
        groups: BTreeMap::from([(r#"a."]b"#.into(), vec![member()])]),
    };
    let v = Validator::new();
    v.except(
        &input,
        [
            "rows",
            "rows[0]",
            "rows[0].name",
            "rows[1].email",
            "groups",
            r#"groups["a.\"]b"][0].name"#,
        ],
    )
    .await
    .unwrap();
    v.except(&input, ["rows[0]", "rows[0].email", "groups"])
        .await
        .unwrap();
    v.except(
        &input,
        [
            "rows",
            r#"groups["a.\"]b"]"#,
            r#"groups["a.\"]b"][0].email"#,
        ],
    )
    .await
    .unwrap();
    for path in [
        "rows[00]",
        "rows[+0]",
        "rows[2]",
        "rows[1].bad",
        "rows[0].typo",
        r#"groups["missing"]"#,
        r#"groups["a.\"]b"][1]"#,
        r#"groups["a.\"]b"][0].typo"#,
    ] {
        assert!(
            matches!(v.except(&input, ["rows","groups",path]).await,
            Err(Error::UnknownField { field }) if field == path),
            "{path}"
        );
    }
}

#[tokio::test]
async fn callback_errors_never_declare_selectors() {
    #[derive(Validate)]
    #[validate(check = "check")]
    struct Input {
        name: String,
    }
    async fn check(input: &Input, valid: &mut halo::validator::valid::Valid<'_>) {
        if input.name.is_empty() {
            valid.field("name.typo.extra").rule("invalid").push();
        }
    }
    for fast in [false, true] {
        let v = Validator::from(Config::new().fail_fast(fast));
        for name in ["", "ok"] {
            let input = Input { name: name.into() };
            for path in ["name.typo", "name.typo.extra"] {
                for result in [
                    v.partial(&input, [path]).await,
                    v.except(&input, [path]).await,
                ] {
                    assert!(matches!(result, Err(Error::UnknownField { field }) if field == path));
                }
            }
        }
        let input = Input {
            name: String::new(),
        };
        let err = v.partial(&input, ["name"]).await.unwrap_err();
        assert_eq!(namespaces(err), ["Input.name.typo.extra"]);
        if fast {
            let err = v.partial(&input, ["name", "unrelated"]).await.unwrap_err();
            assert_eq!(namespaces(err), ["Input.name.typo.extra"]);
        }
    }
}

#[tokio::test]
async fn shared_prefixes_preserve_boundaries_duplicates_and_unknown_order() {
    let v = Validator::new();
    let team = Team {
        members: (0..128)
            .map(|_| Member {
                name: String::new(),
                email: String::new(),
            })
            .collect(),
    };
    let fields = [
        "members[1].name",
        "members[1].name",
        "members[10]",
        "members[10].email",
        "members[101].email",
    ];
    let selected = namespaces(v.partial(&team, fields).await.unwrap_err());
    assert_eq!(
        selected,
        [
            "Team.members[1].name",
            "Team.members[10].email",
            "Team.members[10].name",
            "Team.members[101].email"
        ]
    );
    let rest = namespaces(v.except(&team, fields).await.unwrap_err());
    assert_eq!(rest.len(), 252);
    assert!(selected.iter().all(|name| !rest.contains(name)));
    for invalid in [
        "members[1].typo",
        "members[001].email",
        "members.[1].email",
        "members[1]..name",
        "members[128]",
    ] {
        let paths = ["members[1]", invalid, "members[11].bad"];
        for result in [v.partial(&team, paths).await, v.except(&team, paths).await] {
            assert!(
                matches!(result, Err(Error::UnknownField{field}) if field==invalid),
                "{invalid}"
            );
        }
    }
}

#[tokio::test]
async fn quoted_keys_and_filtered_callbacks_keep_complete_paths() {
    #[derive(Validate)]
    struct Input {
        #[validate(dive(keys(required), values(nested)))]
        entries: BTreeMap<String, CheckedPair>,
    }
    let input = Input {
        entries: [r#"a."]b"#, "a", "名字.[1]"]
            .into_iter()
            .map(|key| {
                (
                    key.to_owned(),
                    CheckedPair {
                        left: String::new(),
                        right: String::new(),
                    },
                )
            })
            .collect(),
    };
    let v = Validator::new();
    let paths = [r#"entries["a.\"]b"].right"#, r#"entries["名字.[1]"].left"#];
    let expected = paths.map(|p| format!("Input.{p}"));
    assert_eq!(
        namespaces(v.partial(&input, paths).await.unwrap_err()),
        expected
    );
    assert_eq!(
        namespaces(
            v.filter(&input, |ns| {
                let path = ns.as_str();
                paths.iter().any(|target| target.starts_with(path))
            })
            .await
            .unwrap_err()
        ),
        expected
    );
}

#[tokio::test]
async fn sparse_dive_preserves_numeric_order_and_reports_unknown_indices() {
    #[derive(Validate)]
    struct Batch<'a> {
        #[validate(dive(dive(required)))]
        rows: Vec<Vec<u8>>,
        #[validate(dive(required))]
        fixed: [u8; 32],
        #[validate(dive(required))]
        slice: &'a [u8],
    }
    let input = Batch {
        rows: vec![vec![0; 32]; 32],
        fixed: [0; 32],
        slice: &[0; 32],
    };
    let paths = [
        "slice[31]",
        "rows[20][11]",
        "rows[2][21]",
        "fixed[10]",
        "rows[2][1]",
        "fixed[2]",
        "rows[2][1]",
        "rows[20][3]",
    ];
    let expected = [
        "Batch.rows[2][1]",
        "Batch.rows[2][21]",
        "Batch.rows[20][3]",
        "Batch.rows[20][11]",
        "Batch.fixed[2]",
        "Batch.fixed[10]",
        "Batch.slice[31]",
    ];
    for fast in [false, true] {
        let v = Validator::from(Config::new().fail_fast(fast));
        let items = namespaces(v.partial(&input, paths).await.unwrap_err());
        assert_eq!(items, if fast { &expected[..1] } else { &expected[..] });
    }
    let v = Validator::new();
    for bad in [
        "rows[2][+1]",
        "rows[2][01]",
        "rows[32][0]",
        "slice[18446744073709551616]",
        "fixed[32]",
    ] {
        let err = v
            .partial(&input, ["rows[2][0]", bad, "fixed[999]"])
            .await
            .unwrap_err();
        assert!(matches!(err,Error::UnknownField{field} if field==bad));
    }
    let all = namespaces(
        v.partial(&input, ["rows[2]", "rows[2][7]"])
            .await
            .unwrap_err(),
    );
    assert_eq!(all.len(), 32);
    assert_eq!(all.last().unwrap(), "Batch.rows[2][31]");
}

#[tokio::test]
async fn sparse_maps_keep_key_order_and_canonical_paths() {
    use std::collections::HashMap;
    #[derive(Validate)]
    struct Maps {
        #[validate(dive(keys(required), values(required)))]
        sorted: BTreeMap<i32, String>,
        #[validate(dive(keys(required), values(required)))]
        hashed: HashMap<String, String>,
    }
    let data = Maps {
        sorted: (1..=32).map(|n| (n, String::new())).collect(),
        hashed: ["x", "y", "a.\"\\]"]
            .into_iter()
            .map(|k| (k.into(), String::new()))
            .collect(),
    };
    let paths = [r#"sorted["10"]"#, r#"sorted["2"]"#, r#"sorted["2"]"#];
    for fast in [true, false] {
        let v = Validator::from(Config::new().fail_fast(fast));
        let expected = [r#"Maps.sorted["2"]"#, r#"Maps.sorted["10"]"#];
        assert_eq!(
            namespaces(v.partial(&data, paths).await.unwrap_err()),
            if fast { &expected[..1] } else { &expected[..] }
        );
    }
    let v = Validator::new();
    let escaped = r#"hashed["a.\"\\]"]"#;
    assert_eq!(
        namespaces(v.partial(&data, [escaped]).await.unwrap_err()),
        [format!("Maps.{escaped}")]
    );
    let expected: Vec<_> = data
        .hashed
        .keys()
        .filter(|k| k.len() == 1)
        .map(|k| format!("Maps.hashed[\"{k}\"]"))
        .collect();
    assert_eq!(
        namespaces(
            v.partial(&data, [r#"hashed["x"]"#, r#"hashed["y"]"#])
                .await
                .unwrap_err()
        ),
        expected
    );
    for bad in [
        r#"sorted["02"]"#,
        r#"sorted["-1"]"#,
        r#"hashed["\u0078"]"#,
        r#"hashed["absent"]"#,
    ] {
        assert!(
            matches!(v.partial(&data,[bad]).await,Err(Error::UnknownField{field}) if field == bad)
        );
    }
    assert_eq!(
        namespaces(v.partial(&data, ["sorted", paths[1]]).await.unwrap_err()).len(),
        32
    );
}

#[tokio::test]
async fn sparse_hashes_follow_iteration_order_even_with_escaped_and_repeated_paths() {
    use std::collections::HashMap;
    #[derive(Validate)]
    struct Input {
        #[validate(dive(keys(required), values(required)))]
        items: HashMap<String, String>,
    }
    let data = Input {
        items: (0..128)
            .map(|i| (format!("项目.\"\\]\n{i}"), String::new()))
            .collect(),
    };
    let paths: Vec<_> = data
        .items
        .keys()
        .map(|k| format!("items[{}]", serde_json::to_string(k).unwrap()))
        .collect();
    for count in [2, 8, 9, 24, 64] {
        let expected = paths
            .iter()
            .step_by(2)
            .take(count)
            .map(|p| format!("Input.{p}"))
            .collect::<Vec<_>>();
        let mut selected = paths
            .iter()
            .step_by(2)
            .take(count)
            .rev()
            .collect::<Vec<_>>();
        selected.push(selected[0]);
        for fast in [false, true] {
            let v = Validator::from(Config::new().fail_fast(fast));
            let result = v.partial(&data, &selected).await.unwrap_err();
            assert_eq!(
                namespaces(result),
                &expected[..if fast { 1 } else { count }]
            );
        }
        let v = Validator::new();
        let mut skipped = vec!["items"];
        skipped.extend(selected.iter().map(|s| s.as_str()));
        v.except(&data, skipped).await.unwrap();
        let missing = r#"items["missing"]"#;
        let requested = selected
            .iter()
            .map(|s| s.as_str())
            .chain([missing, r#"items["absent"]"#]);
        assert!(
            matches!(v.partial(&data, requested).await, Err(Error::UnknownField{field}) if field == missing)
        );
    }
}
