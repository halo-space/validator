use halo::validator::prelude::*;
use serde::Serialize;

#[derive(Validate, Serialize)]
#[serde(rename_all = "snake_case", rename_all_fields = "camelCase")]
enum Login {
    UserPassword {
        #[validate(required)]
        user_name: String,
        #[validate(eq_field = "user_name")]
        confirm: String,
    },
    Token(#[validate(required)] String),
    Pair(#[validate(min = 1)] u8, #[validate(required)] String),
    Guest,
}

fn fields(result: Result<(), Error>) -> Vec<FieldError> {
    result.unwrap_err().into_fields().expect("field errors")
}

fn assert_paths(e: &FieldError, wire: &str, rust: &str) {
    assert_eq!(e.namespace().as_str(), wire);
    assert_eq!(e.struct_namespace().as_str(), rust);
}

#[tokio::test]
async fn active_variant_controls_rules_and_selectors() {
    let v = Validator::new();
    let value = Login::UserPassword {
        user_name: String::new(),
        confirm: "x".into(),
    };
    let failures = fields(v.validate(&value).await);
    assert_paths(
        &failures[0],
        "user_password.userName",
        "Login.UserPassword.user_name",
    );
    assert_eq!(failures[0].field(), "userName");
    assert_eq!(failures[0].struct_field(), "user_name");
    assert_eq!(failures[1].reason(), "eq_field");
    assert_eq!(
        fields(v.partial(&value, ["UserPassword.user_name"]).await),
        failures[..1]
    );
    assert_eq!(
        fields(v.except(&value, ["UserPassword.user_name"]).await),
        failures[1..]
    );
    assert_eq!(
        fields(
            v.filter(&value, |n| n.as_str() != "UserPassword.confirm")
                .await
        ),
        failures[..1]
    );
    v.except(&value, ["UserPassword"]).await.unwrap();
    for path in [
        "user_name",
        "user_password.userName",
        "Token[0]",
        "UserPassword.unknown",
    ] {
        assert!(
            matches!(
                v.partial(&value, [path]).await,
                Err(Error::UnknownField { .. })
            ),
            "{path}"
        );
    }
    v.validate(&Login::Guest).await.unwrap();
    v.partial(&Login::Guest, ["Guest"]).await.unwrap();
}

#[tokio::test]
async fn newtype_has_no_wire_index_and_tuples_keep_positions() {
    let v = Validator::new();
    let token = Login::Token(String::new());
    let errors = fields(v.partial(&token, ["Token[0]"]).await);
    assert_paths(&errors[0], "token", "Login.Token[0]");
    let pair = Login::Pair(0, String::new());
    let errors = fields(v.validate(&pair).await);
    assert_paths(&errors[0], "pair[0]", "Login.Pair[0]");
    assert_paths(&errors[1], "pair[1]", "Login.Pair[1]");
    assert_eq!(fields(v.partial(&pair, ["Pair[1]"]).await), errors[1..]);
    assert_eq!(fields(v.except(&pair, ["Pair[1]"]).await), errors[..1]);
    assert!(matches!(
        v.partial(&pair, ["Pair[2]"]).await,
        Err(Error::UnknownField { .. })
    ));
}

#[derive(Validate, Serialize)]
#[serde(rename_all = "camelCase")]
struct User {
    #[validate(required)]
    full_name: String,
}

fn empty() -> User {
    User {
        full_name: String::new(),
    }
}

#[derive(Validate, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Internal {
    #[serde(rename_all = "camelCase")]
    Password {
        #[validate(required)]
        user_name: String,
    },
    Profile(#[validate(nested)] User),
}

#[derive(Serialize, Validate)]
#[serde(tag = "kind", content = "payload")]
enum Adjacent {
    #[serde(rename = "wire")]
    Named {
        #[serde(rename(serialize = "userName", deserialize = "input"))]
        #[validate(required)]
        user_name: String,
    },
    Many(#[validate(dive(nested))] Vec<User>),
    Pair(
        #[validate(nested)] Option<User>,
        #[validate(required)] String,
    ),
}

#[derive(Serialize, Validate)]
#[serde(untagged)]
enum Plain {
    Text(#[validate(required)] String),
    List(#[validate(dive(nested))] Vec<User>),
    Object {
        #[validate(nested)]
        user: User,
    },
    Pair(#[validate(required)] String, u8),
}

async fn path<T: Validate + Serialize>(value: T, wire: &str, rust: &str, pointer: &str) {
    let json = serde_json::to_value(&value).unwrap();
    assert_eq!(
        json.pointer(pointer),
        Some(&serde_json::json!("")),
        "{json}"
    );
    let e = fields(Validator::new().validate(&value).await);
    assert_eq!(e.len(), 1);
    assert_paths(&e[0], wire, rust);
}

#[tokio::test]
async fn serde_paths_match_actual_serialized_payloads() {
    path(
        Internal::Password {
            user_name: String::new(),
        },
        "userName",
        "Internal.Password.user_name",
        "/userName",
    )
    .await;
    path(
        Internal::Profile(empty()),
        "fullName",
        "Internal.Profile[0].full_name",
        "/fullName",
    )
    .await;
    path(
        Adjacent::Named {
            user_name: String::new(),
        },
        "payload.userName",
        "Adjacent.Named.user_name",
        "/payload/userName",
    )
    .await;
    path(
        Adjacent::Many(vec![empty()]),
        "payload[0].fullName",
        "Adjacent.Many[0][0].full_name",
        "/payload/0/fullName",
    )
    .await;
    path(
        Adjacent::Pair(Some(empty()), "ok".into()),
        "payload[0].fullName",
        "Adjacent.Pair[0].full_name",
        "/payload/0/fullName",
    )
    .await;
    path(Plain::Text(String::new()), "$value", "Plain.Text[0]", "").await;
    path(
        Plain::List(vec![empty()]),
        "[0].fullName",
        "Plain.List[0][0].full_name",
        "/0/fullName",
    )
    .await;
    path(
        Plain::Object { user: empty() },
        "user.fullName",
        "Plain.Object.user.full_name",
        "/user/fullName",
    )
    .await;
    path(Plain::Pair(String::new(), 2), "[0]", "Plain.Pair[0]", "/0").await;
}

#[derive(Validate)]
#[serde(rename_all = "camelCase")]
struct Batch {
    #[validate(nested)]
    sign_in: Option<Login>,
    #[validate(dive(nested))]
    events: Vec<Adjacent>,
    #[validate(dive(keys(required), values(nested)))]
    labels: std::collections::BTreeMap<String, Plain>,
}

#[tokio::test]
async fn selection_and_depth_are_scoped_across_collections() {
    let input = Batch {
        sign_in: Some(Login::UserPassword {
            user_name: String::new(),
            confirm: String::new(),
        }),
        events: vec![
            Adjacent::Pair(Some(empty()), "ok".into()),
            Adjacent::Many(vec![empty()]),
        ],
        labels: std::collections::BTreeMap::from([("a.b".into(), Plain::List(vec![empty()]))]),
    };
    let v = Validator::new();
    let all = fields(v.validate(&input).await);
    assert_eq!(all.len(), 4);
    assert_paths(
        &all[0],
        "signIn.user_password.userName",
        "Batch.sign_in.UserPassword.user_name",
    );
    assert_paths(
        &all[1],
        "events[0].payload[0].fullName",
        "Batch.events[0].Pair[0].full_name",
    );
    assert_paths(
        &all[2],
        "events[1].payload[0].fullName",
        "Batch.events[1].Many[0][0].full_name",
    );
    let label = r#"labels["a.b"].List[0][0].full_name"#;
    assert_paths(
        &all[3],
        r#"labels["a.b"][0].fullName"#,
        &format!("Batch.{label}"),
    );
    let subset = fields(
        v.partial(&input, [label, "events[1].Many[0][0].full_name"])
            .await,
    );
    assert_eq!(subset, all[2..]);
    let except = fields(
        v.except(&input, ["sign_in.UserPassword", "events[0].Pair[0]", label])
            .await,
    );
    assert_eq!(except, all[2..3]);
    let filtered = fields(
        v.filter(&input, |p| {
            !p.as_str().starts_with("events") && p.as_str() != "labels"
        })
        .await,
    );
    assert_eq!(filtered, all[..1]);
    let fast = Validator::from(Config::new().fail_fast(true));
    assert_eq!(fields(fast.validate(&input).await), all[..1]);
    let absent = Batch {
        sign_in: None,
        events: Vec::new(),
        labels: Default::default(),
    };
    v.partial(
        &absent,
        ["sign_in.UserPassword.user_name", "sign_in.Token[0]"],
    )
    .await
    .unwrap();
    for invalid in [
        "sign_in.Token[0]",
        "events[0].Pair[00]",
        "events[1].Many.[0]",
        "events[1].Many[0][4].full_name",
    ] {
        assert!(
            matches!(
                v.partial(&input, [invalid]).await,
                Err(Error::UnknownField { .. })
            ),
            "{invalid}"
        );
    }
}

#[tokio::test]
async fn inactive_variants_never_preflight_or_run_callbacks() {
    use halo::validator::valid::Valid;
    #[derive(Validate)]
    enum Action {
        #[validate(check = "denied")]
        Broken {
            #[validate(no_such_rule)]
            x: String,
        },
        Good {
            #[validate(required)]
            enabled: bool,
        },
        Empty,
    }
    async fn denied(_: &Action, _: &mut Valid<'_>) {
        panic!("inactive callback");
    }
    let v = Validator::new();
    v.validate(&Action::Good { enabled: false }).await.unwrap();
    v.validate(&Action::Empty).await.unwrap();
    assert!(matches!(
        v.validate(&Action::Broken { x: String::new() }).await,
        Err(Error::UnknownRule { .. })
    ));
}

#[tokio::test]
async fn recursion_and_nested_newtypes_are_send() {
    #[derive(Validate)]
    enum Tree {
        Leaf(#[validate(required)] String),
        Branch(#[validate(dive(nested))] Vec<Tree>),
    }
    let tree = Tree::Branch(vec![Tree::Branch(vec![Tree::Leaf(String::new())])]);
    let result = tokio::spawn(async move {
        Validator::from(Config::new().depth(2))
            .validate(&tree)
            .await
    })
    .await
    .unwrap();
    let e = fields(result);
    assert_paths(
        &e[0],
        "Branch[0].Branch[0].Leaf",
        "Tree.Branch[0][0].Branch[0][0].Leaf[0]",
    );
}

#[tokio::test]
async fn attributes_and_callbacks_share_the_active_arm() {
    use halo::validator::valid::Valid;
    use std::sync::Arc;

    #[derive(Validate)]
    #[serde(tag = "kind", content = "data")]
    #[validate(check = "common")]
    enum Event {
        #[validate(check = "primary")]
        Changed {
            #[serde(rename = "userId")]
            #[validate(owner)]
            user_id: u32,
        },
        Pair(u32, String),
        Empty,
    }

    struct Owner;
    impl Rule for Owner {
        async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
            assert_eq!(field.namespace().as_str(), "data.userId");
            assert_eq!(field.struct_namespace().as_str(), "Event.Changed.user_id");
            assert_eq!(field.field(), "userId");
            assert_eq!(field.struct_field(), "user_id");
            assert_eq!(field.context::<u32>(), Some(&2));
            Ok(false)
        }
    }
    async fn primary(value: &Event, valid: &mut Valid<'_>) {
        assert!(matches!(value, Event::Changed { .. }));
        valid.field("user_id").rule("primary").push();
    }
    async fn common(value: &Event, valid: &mut Valid<'_>) {
        assert_eq!(valid.context::<u32>(), Some(&2));
        match value {
            Event::Changed { .. } => valid.field("user_id").rule("common").push(),
            Event::Pair(_, _) => valid.field("[1]").rule("pair").push(),
            Event::Empty => {}
        }
    }
    let validator = Validator::new()
        .rule("owner", Owner)
        .unwrap()
        .with_context(Arc::new(2_u32));
    let e = fields(validator.validate(&Event::Changed { user_id: 1 }).await);
    assert_eq!(
        e.iter().map(|e| e.rule()).collect::<Vec<_>>(),
        ["owner", "primary", "common"]
    );
    for error in &e {
        assert_paths(error, "data.userId", "Event.Changed.user_id");
    }
    let pair = Event::Pair(2, "ok".into());
    validator.partial(&pair, ["Pair[0]"]).await.unwrap();
    let e = fields(validator.partial(&pair, ["Pair[1]"]).await);
    assert_paths(&e[0], "data[1]", "Event.Pair[1]");
    validator.validate(&Event::Empty).await.unwrap();
}

#[tokio::test]
async fn renamed_variants_escaped_keys_and_skipped_positions() {
    #[derive(Validate, Serialize)]
    #[serde(rename_all(serialize = "snake_case", deserialize = "camelCase"))]
    enum Delivery {
        #[serde(rename(serialize = "a.b", deserialize = "in"))]
        #[serde(rename_all = "SCREAMING_SNAKE_CASE")]
        User {
            #[validate(required)]
            r#type: String,
        },
        SMSCode(#[serde(skip)] u32, #[validate(required)] String),
        #[serde(untagged)]
        Other {
            #[validate(required)]
            x: String,
        },
    }
    path(
        Delivery::User {
            r#type: String::new(),
        },
        r#"["a.b"].TYPE"#,
        "Delivery.User.type",
        "/a.b/TYPE",
    )
    .await;
    let sms = Delivery::SMSCode(10, String::new());
    assert!(matches!(sms, Delivery::SMSCode(10, _)));
    path(sms, "s_m_s_code[0]", "Delivery.SMSCode[1]", "/s_m_s_code/0").await;
    path(
        Delivery::Other { x: String::new() },
        "x",
        "Delivery.Other.x",
        "/x",
    )
    .await;
}

#[tokio::test]
async fn flattened_variants_reserve_only_active_keys() {
    use std::collections::BTreeMap;
    #[derive(Validate, Serialize)]
    #[serde(tag = "kind")]
    enum Detail {
        Name {
            #[serde(flatten)]
            #[validate(nested)]
            user: User,
            #[serde(flatten)]
            #[validate(dive(keys(required), values(required)))]
            extras: BTreeMap<String, String>,
        },
        Taken {
            id: String,
        },
    }
    #[derive(Validate, Serialize)]
    struct Request {
        id: String,
        #[serde(flatten)]
        #[validate(nested)]
        detail: Detail,
    }
    let request = Request {
        id: "ok".into(),
        detail: Detail::Name {
            user: empty(),
            extras: BTreeMap::new(),
        },
    };
    path(
        request,
        "fullName",
        "Request.detail.Name.user.full_name",
        "/fullName",
    )
    .await;
    let v = Validator::new();
    let repeated = Request {
        id: "ok".into(),
        detail: Detail::Taken {
            id: "another".into(),
        },
    };
    assert!(matches!(
        v.validate(&repeated).await,
        Err(Error::InvalidData { .. })
    ));
    for key in ["kind", "fullName"] {
        let data = Detail::Name {
            user: empty(),
            extras: BTreeMap::from([(key.into(), "ok".into())]),
        };
        assert!(
            matches!(v.validate(&data).await, Err(Error::InvalidData { .. })),
            "{key}"
        );
    }
}

#[tokio::test]
async fn borrowed_generic_values_and_cross_field_paths_do_not_leak() {
    #[derive(Validate)]
    enum Update<'a, T: Value + Sync> {
        Profile {
            #[validate(nested)]
            user: User,
            #[validate(eq_field = "user.full_name")]
            name: &'a str,
        },
        Raw(#[validate(required)] T),
    }
    let text = "alice".to_owned();
    let data = Update::<String>::Profile {
        user: User {
            full_name: "bob".into(),
        },
        name: &text,
    };
    let v = Validator::new();
    let failures = fields(v.validate(&data).await);
    assert_paths(&failures[0], "Profile.name", "Update.Profile.name");
    v.validate(&Update::Raw(text)).await.unwrap();
}

#[tokio::test]
async fn schema_bracket_keys_remain_literal_fields() {
    let schema =
        Schema::from_json(r#"{"fields":{"data":{"fields":{"[0]":{"rules":"required"}}}}}"#)
            .unwrap();
    let v = Validator::with_schema(schema);
    let input = serde_json::json!({"data":{"[0]":""}});
    for result in [v.check_map(&input).await, v.check_serde(&input).await] {
        assert_paths(&fields(result)[0], "data.[0]", "data.[0]");
    }
}

#[tokio::test]
async fn conditional_slots_keep_rust_diagnostics_without_calling_serde() {
    fn predicate(_: &str) -> bool {
        panic!("validation should not run serialization code")
    }
    #[derive(Validate, Serialize)]
    enum Event {
        Pair(
            #[serde(skip_serializing_if = "predicate")] String,
            #[validate(required)] String,
        ),
    }
    let input = Event::Pair(String::new(), String::new());
    let e = fields(Validator::new().validate(&input).await);
    assert_paths(&e[0], "Event.Pair[1]", "Event.Pair[1]");
}

#[tokio::test]
async fn i18n_uses_wire_labels_and_rust_selector_paths() {
    use halo::validator::i18n;
    let input = Internal::Password {
        user_name: String::new(),
    };
    let e = fields(Validator::new().validate(&input).await);
    let locale = i18n::Locale::new("test")
        .field("userName", "用户名")
        .rule("required", "{field}|{namespace}|{struct_namespace}");
    let messages = i18n::new().use_locale(locale).locale("test").render(&e);
    assert_eq!(
        messages[0].text,
        "用户名|userName|Internal.Password.user_name"
    );
}

#[tokio::test]
async fn inline_newtype_payloads_share_the_enclosing_key_space() {
    #[derive(Validate, Serialize)]
    #[serde(untagged)]
    enum Body {
        Record(#[validate(nested)] User),
        Labels(std::collections::BTreeMap<String, String>),
    }

    #[derive(Validate, Serialize)]
    struct Input {
        #[serde(rename = "fullName")]
        display: String,
        #[serde(flatten)]
        #[validate(nested)]
        body: Body,
    }

    #[derive(Validate, Serialize)]
    #[serde(tag = "fullName")]
    enum Tagged {
        Record(#[validate(nested)] User),
    }
    let v = Validator::new();
    for body in [
        Body::Record(empty()),
        Body::Labels(std::collections::BTreeMap::from([(
            "fullName".to_owned(),
            String::new(),
        )])),
    ] {
        let input = Input {
            display: "ok".into(),
            body,
        };
        assert!(
            matches!(v.validate(&input).await, Err(Error::InvalidData {reason}) if reason.contains("fullName"))
        );
    }
    assert!(
        matches!(v.validate(&Tagged::Record(empty())).await, Err(Error::InvalidData {reason}) if reason.contains("fullName"))
    );
    v.validate(&Input {
        display: "ok".into(),
        body: Body::Labels(Default::default()),
    })
    .await
    .unwrap();
}
