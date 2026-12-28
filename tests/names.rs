use halo::validator::{prelude::*, valid::Valid};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Validate, Serialize, Default)]
#[serde(rename_all = "camelCase")]
struct Profile {
    #[validate(required)]
    user_name: String,
    #[serde(rename(serialize = "id", deserialize = "source"))]
    #[validate(required)]
    user_id: String,
}

#[derive(Serialize, Validate, Default)]
struct User {
    #[validate(nested)]
    profile: Profile,
}

fn errors(result: Result<(), Error>) -> Vec<FieldError> {
    result.unwrap_err().into_fields().unwrap()
}

#[tokio::test]
async fn paths_use_serialized_names_and_selectors_use_rust_names() {
    let input = User::default();
    let v = Validator::new();
    let fields = errors(v.validate(&input).await);
    let field = &fields[0];
    assert_eq!(field.field(), "userName");
    assert_eq!(field.struct_field(), "user_name");
    assert_eq!(field.namespace().as_str(), "profile.userName");
    assert_eq!(field.struct_namespace().as_str(), "User.profile.user_name");
    assert_eq!(fields[1].namespace().as_str(), "profile.id");
    assert_eq!(
        errors(v.partial(&input, ["profile.user_name"]).await),
        fields[..1]
    );
    assert_eq!(
        errors(v.except(&input, ["profile.user_name"]).await),
        fields[1..]
    );
    assert_eq!(
        errors(
            v.filter(&input, |n| n.as_str() != "profile.user_name")
                .await
        ),
        fields[1..]
    );
    assert!(matches!(
        v.partial(&input, ["profile.userName"]).await,
        Err(Error::UnknownField { .. })
    ));
}

#[derive(Validate, Serialize)]
#[serde(rename_all(serialize = "camelCase", deserialize = "snake_case"))]
#[validate(check = "check_batch")]
struct Batch {
    #[validate(dive(nested))]
    user_list: Vec<Profile>,
    #[serde(rename = "byId")]
    #[validate(dive(keys(required), values(nested)))]
    by_id: BTreeMap<String, Profile>,
}

async fn check_batch(_: &Batch, valid: &mut Valid<'_>) {
    valid.field("user_list[0].user_id").rule("taken").push();
}

#[tokio::test]
async fn collection_segments_and_callback_paths_are_mapped() {
    let value = Batch {
        user_list: vec![Profile::default()],
        by_id: BTreeMap::from([("a.b\"]".to_owned(), Profile::default())]),
    };
    let fields = errors(Validator::new().validate(&value).await);
    assert_eq!(fields[0].namespace().as_str(), "userList[0].userName");
    assert_eq!(fields[2].namespace().as_str(), r#"byId["a.b\"]"].userName"#);
    assert_eq!(
        fields[2].struct_namespace().as_str(),
        r#"Batch.by_id["a.b\"]"].user_name"#
    );
    assert_eq!(fields[4].namespace().as_str(), "userList[0].id");
    assert_eq!(fields[4].struct_field(), "user_list[0].user_id");
}

#[derive(Validate, Serialize, Default)]
#[serde(rename_all = "camelCase")]
struct Flat {
    #[serde(flatten)]
    #[validate(nested)]
    profile: Option<Profile>,
    #[serde(flatten)]
    #[validate(dive(keys(required), values(required)))]
    extras: BTreeMap<String, String>,
    #[serde(flatten)]
    labels: BTreeMap<String, String>,
    #[serde(skip_serializing)]
    #[validate(required)]
    id: String,
}

#[tokio::test]
async fn flatten_preserves_rust_access_and_removes_only_the_wrapper() {
    let input = Flat {
        profile: Some(Profile::default()),
        extras: BTreeMap::from([("key.with.dot".to_owned(), String::new())]),
        ..Flat::default()
    };
    let v = Validator::new();
    let fields = errors(v.validate(&input).await);
    assert_eq!(fields[0].namespace().as_str(), "userName");
    assert_eq!(
        fields[0].struct_namespace().as_str(),
        "Flat.profile.user_name"
    );
    assert_eq!(fields[2].namespace().as_str(), r#"["key.with.dot"]"#);
    assert_eq!(
        fields[2].struct_namespace().as_str(),
        r#"Flat.extras["key.with.dot"]"#
    );
    assert_eq!(fields[3].struct_field(), "id");
    assert_eq!(fields[3].namespace().as_str(), "Flat.id");
    assert_eq!(fields[2].field(), "key.with.dot");
    assert_eq!(
        errors(v.partial(&input, ["profile.user_id"]).await),
        fields[1..2]
    );
    let fast = Validator::from(Config::new().fail_fast(true));
    assert_eq!(errors(fast.validate(&input).await), fields[..1]);
    let other = Flat {
        id: "1".to_owned(),
        ..Flat::default()
    };
    v.validate(&other).await.unwrap();
}

#[tokio::test]
async fn flatten_conflicts_are_detected_before_rules() {
    let mut input = Flat {
        profile: Some(Profile::default()),
        extras: BTreeMap::from([("userName".to_owned(), String::new())]),
        ..Flat::default()
    };
    let v = Validator::new();
    assert!(
        matches!(v.validate(&input).await, Err(Error::InvalidData{reason}) if reason.contains("userName"))
    );
    input.extras.clear();
    input.extras.insert("other".to_owned(), "a".to_owned());
    input.labels.insert("other".to_owned(), "b".to_owned());
    assert!(
        matches!(v.partial(&input, ["profile"]).await, Err(Error::InvalidData{reason}) if reason.contains("other"))
    );
}

#[tokio::test]
async fn external_labels_take_priority_with_rust_fallback() {
    use halo::validator::i18n;
    let fields = errors(Validator::new().validate(&User::default()).await);
    let locale = i18n::Locale::new("test")
        .field("userName", "昵称")
        .field("user_name", "名字")
        .field("user_id", "编号")
        .rule(
            "required",
            "{namespace}|{struct_namespace}|{field}|{struct_field}",
        );
    let i18n = i18n::new().use_locale(locale);
    let messages = i18n.locale("test").render(&fields);
    assert_eq!(
        messages[0].text,
        "profile.userName|User.profile.user_name|昵称|user_name"
    );
    assert_eq!(
        messages[1].text,
        "profile.id|User.profile.user_id|编号|user_id"
    );
    assert!(fields[0].to_string().contains("profile.userName"));
}

struct Probe;

impl Rule for Probe {
    async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
        assert_eq!(field.field(), "wire");
        assert_eq!(field.struct_field(), "raw_name");
        assert_eq!(field.namespace().as_str(), "rowsList[0].wire");
        assert_eq!(
            field.struct_namespace().as_str(),
            "Root.rows_list[0].raw_name"
        );
        Ok(false)
    }
}

#[tokio::test]
async fn custom_rules_and_sibling_access_keep_distinct_names() {
    #[derive(Validate)]
    struct Row {
        #[serde(rename = "wire")]
        #[validate(probe)]
        raw_name: String,
        #[serde(rename = "confirm")]
        #[validate(eq_field = "raw_name")]
        again: String,
    }
    #[derive(Validate)]
    #[serde(rename_all = "camelCase")]
    struct Root {
        #[validate(dive(nested))]
        rows_list: Vec<Row>,
    }
    let input = Root {
        rows_list: vec![Row {
            raw_name: "x".into(),
            again: "y".into(),
        }],
    };
    let v = Validator::new().rule("probe", Probe).unwrap();
    let fields = errors(v.validate(&input).await);
    assert_eq!(fields[0].namespace().as_str(), "rowsList[0].wire");
    assert_eq!(fields[1].namespace().as_str(), "rowsList[0].confirm");
    assert_eq!(fields[1].params().text("compare"), Some("raw_name"));
}

#[tokio::test]
async fn unusual_keys_raw_identifiers_and_serde_direction() {
    #[derive(Validate, Serialize, Default)]
    #[serde(rename_all = "kebab-case")]
    struct Payload {
        #[serde(rename(deserialize = "read"), alias = "legacy", default)]
        #[validate(required)]
        by_id: String,
        #[serde(rename = "a.b")]
        #[validate(required)]
        r#type: String,
        #[serde(rename = "")]
        #[validate(required)]
        empty: String,
        #[validate(dive(required))]
        by_list: Vec<String>,
    }
    let input = Payload {
        by_list: vec![String::new()],
        ..Payload::default()
    };
    let fields = errors(Validator::new().validate(&input).await);
    assert_eq!(fields[0].namespace().as_str(), "by-id");
    assert_eq!(fields[1].field(), "a.b");
    assert_eq!(fields[1].struct_field(), "type");
    assert_eq!(fields[1].namespace().as_str(), r#"["a.b"]"#);
    assert_eq!(fields[2].field(), "");
    assert_eq!(fields[2].namespace().as_str(), r#"[""]"#);
    assert_eq!(fields[3].field(), "by-list[0]");
    assert_eq!(fields[3].namespace().as_str(), "by-list[0]");
}

#[tokio::test]
async fn all_serde_field_styles_match_serialization() {
    macro_rules! verify {
        ($case:literal) => {{
            #[derive(Serialize, Validate, Default)]
            #[serde(rename_all = $case)]
            struct Named {
                #[validate(required)]
                item_id_2: String,
            }
            let input = Named::default();
            let data = serde_json::to_value(&input).unwrap();
            let errors = errors(Validator::new().validate(&input).await);
            assert_eq!(
                errors[0].field(),
                data.as_object().unwrap().keys().next().unwrap()
            );
        }};
    }
    verify!("camelCase");
    verify!("PascalCase");
    verify!("lowercase");
    verify!("UPPERCASE");
    verify!("snake_case");
    verify!("SCREAMING_SNAKE_CASE");
    verify!("kebab-case");
    verify!("SCREAMING-KEBAB-CASE");
}

#[tokio::test]
async fn derive_and_schema_agree_on_serialized_paths() {
    let input = Flat {
        profile: Some(Profile::default()),
        extras: BTreeMap::from([("title".to_owned(), String::new())]),
        id: "internal".to_owned(),
        ..Flat::default()
    };
    let schema = Schema::from_yaml(
        "fields: {userName: {rules: required}, id: {rules: required}, title: {rules: required}}",
    )
    .unwrap();
    let v = Validator::with_schema(schema);
    let data = serde_json::to_value(&input).unwrap();
    for result in [
        v.validate(&input).await,
        v.check_serde(&input).await,
        v.check_map(&data).await,
    ] {
        let fields = errors(result);
        let mut paths = fields
            .iter()
            .map(|e| e.namespace().as_str())
            .collect::<Vec<_>>();
        paths.sort_unstable();
        assert_eq!(paths, ["id", "title", "userName"]);
    }
}

#[tokio::test]
async fn mapped_recursive_types_keep_indices_and_leaf_names() {
    #[derive(Validate, Default)]
    #[serde(rename_all = "camelCase")]
    struct Tree {
        #[validate(required)]
        item_id: String,
        #[validate(dive(nested))]
        sub_items: Vec<Tree>,
    }
    let root = Tree {
        item_id: "a".into(),
        sub_items: vec![Tree::default()],
    };
    let fields = errors(Validator::new().validate(&root).await);
    assert_eq!(fields[0].namespace().as_str(), "subItems[0].itemId");
    assert_eq!(
        fields[0].struct_namespace().as_str(),
        "Tree.sub_items[0].item_id"
    );
}

#[tokio::test]
async fn opaque_maps_do_not_need_display_and_generic_children_keep_names() {
    #[derive(Validate)]
    #[serde(rename_all = "camelCase")]
    struct Container<K: Sync, T: Validate + halo::validator::__private::Selective> {
        #[serde(flatten)]
        opaque: BTreeMap<K, String>,
        #[validate(nested)]
        main_profile: T,
    }
    struct Opaque;
    let input = Container {
        opaque: BTreeMap::<Opaque, _>::new(),
        main_profile: Profile::default(),
    };
    let fields = errors(Validator::new().validate(&input).await);
    assert_eq!(fields[0].namespace().as_str(), "mainProfile.userName");
}

#[tokio::test]
async fn skipped_parents_and_read_only_names_keep_rust_paths() {
    #[derive(Validate, Serialize, Default)]
    #[serde(rename_all(deserialize = "camelCase"))]
    struct Local {
        #[serde(skip)]
        #[validate(nested)]
        hidden: Profile,
        #[serde(rename(deserialize = "name"))]
        #[validate(required)]
        display_name: String,
    }
    let fields = errors(Validator::new().validate(&Local::default()).await);
    assert_eq!(fields[0].namespace().as_str(), "Local.hidden.user_name");
    assert_eq!(fields[0].field(), "user_name");
    assert_eq!(fields[2].namespace().as_str(), "Local.display_name");
}

#[tokio::test]
async fn nested_map_keys_keep_their_own_serialization_names() {
    #[derive(Validate, Eq, Ord, PartialEq, PartialOrd)]
    #[serde(rename_all = "camelCase")]
    struct Label {
        #[validate(required)]
        key_id: String,
    }
    impl std::fmt::Display for Label {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a.b")
        }
    }
    #[derive(Validate)]
    struct Tags {
        #[validate(dive(keys(nested), values(required)))]
        tags: BTreeMap<Label, String>,
    }
    let input = Tags {
        tags: BTreeMap::from([(
            Label {
                key_id: String::new(),
            },
            "ok".into(),
        )]),
    };
    let fields = errors(Validator::new().validate(&input).await);
    assert_eq!(fields[0].namespace().as_str(), r#"tags["a.b"].keyId"#);
    assert_eq!(
        fields[0].struct_namespace().as_str(),
        r#"Tags.tags["a.b"].key_id"#
    );
}
