#[tokio::test]
async fn origin_requires_an_ipv6_literal_inside_brackets() {
    let v = Validator::new();
    for good in [
        "http://[::1]",
        "https://[2001:db8::1]:443",
        "https://[::ffff:127.0.0.1]:65535",
        "http://127.0.0.1:8080",
        "HTTPS://example.com",
    ] {
        v.value(&good, "origin").await.unwrap();
    }
    for bad in [
        "https://[example.com]:443",
        "https://[127.0.0.1]",
        "https://[broken]",
        "http://[]",
        "http://::1",
        "http://[::1]x",
        "http://[::1]:0",
        "http://[::1]:65536",
        "http://[::1]:",
        "http://[::1]/",
        "https://[::1%25eth0]",
    ] {
        assert!(
            v.value(&bad, "origin").await.unwrap_err().is_failed(),
            "{bad}"
        );
    }
}

#[tokio::test]
async fn datauri_validates_the_entire_header_and_base64_payload() {
    let v = Validator::new();
    for good in [
        "data:;base64,SGk=",
        "data:text/plain;base64,SGk=",
        "data:image/svg+xml;charset=UTF-8;base64,YQ==",
        "data:;charset=utf-8;base64,QUJD",
        "data:application/vnd.halo+json;name=a%20b;v=1;BASE64,QUJD",
    ] {
        v.value(&good, "datauri").await.unwrap();
    }
    for bad in [
        "data:!!! bad header !!!;base64,SGk=",
        "data:text/plain;base64;extra,SGk=",
        "data:text/plain;base64;v=1,SGk=",
        "data:text/plain,SGk=",
        "data:text;base64,SGk=",
        "data:/plain;base64,SGk=",
        "data:text/;base64,SGk=",
        "data:a/b/c;base64,SGk=",
        "data:*/*;base64,SGk=",
        "data:text/ä;base64,SGk=",
        "data:text/plain;x=a b;base64,SGk=",
        "data:text/plain;x=a%;base64,SGk=",
        "data:text/plain;;base64,SGk=",
        "data:;=1;base64,SGk=",
        "data:;charset=;base64,SGk=",
        "data:;name=a%2x;base64,SGk=",
        "data:;base64;base64,SGk=",
        "data:;base64,",
        "data:;base64,SGk",
        "data:;base64,S=k=",
        "data:;base64,SGk=,",
        "data:;base64,SGk=\n",
    ] {
        assert!(
            v.value(&bad, "datauri").await.unwrap_err().is_failed(),
            "{bad}"
        );
    }
}

#[tokio::test]
async fn json_rule_checks_complete_text_and_valid_escapes() {
    let v = Validator::new();
    for good in [
        r#"{"x":1,"x":2}"#,
        r#"[null,false,-1,2,0.5,"\uD834\uDD1E"]"#,
        " 123 ",
    ] {
        v.value(&good, "json").await.unwrap();
    }
    for bad in [
        r#""\uD800""#,
        r#"{"\uDC00":0}"#,
        r#"{"x":1,}"#,
        "true false",
        "[1,]",
        "[",
        "",
    ] {
        assert!(
            v.value(&bad, "json").await.unwrap_err().is_failed(),
            "{bad}"
        );
    }
    let deep = format!("{}0{}", "[".repeat(130), "]".repeat(130));
    assert!(v.value(&deep, "json").await.unwrap_err().is_failed());
}

#[tokio::test]
async fn format_rules_agree_across_derive_and_schema() {
    #[derive(Validate, serde::Serialize)]
    struct Form {
        #[validate(datauri)]
        image: String,
        #[validate(json)]
        metadata: String,
        #[validate(origin)]
        origin: String,
    }
    let schema = Schema::from_yaml(
        "fields:\n  image: {rules: datauri}\n  metadata: {rules: json}\n  origin: {rules: origin}",
    )
    .unwrap();
    let v = Validator::with_schema(schema);
    let mut form = Form {
        image: "data:image/png;base64,QUJD".into(),
        metadata: r#"{"$serde_json::private::Number":"text"}"#.into(),
        origin: "https://[::1]:443".into(),
    };
    v.validate(&form).await.unwrap();
    v.check_serde(&form).await.unwrap();
    form.image = "data:bad header;base64,QUJD".into();
    form.metadata.push('x');
    form.origin = "https://[example.org]".into();
    for result in [
        v.validate(&form).await,
        v.check_map(&serde_json::to_value(&form).unwrap()).await,
        v.check_serde(&form).await,
    ] {
        let fields = result.unwrap_err().into_fields().unwrap();
        assert_eq!(
            fields.iter().map(|f| f.rule()).collect::<Vec<_>>(),
            ["datauri", "json", "origin"]
        );
    }
}
