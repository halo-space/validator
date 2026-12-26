
#[cfg(feature = "network")]
#[derive(Debug, Validate)]
struct Formats {
    #[validate(email)]
    email: String,

    #[validate(url)]
    source_url: String,

    #[validate(uri)]
    urn: String,

    #[validate(regex(pattern = "^[a-z0-9-]+$"))]
    slug: String,
}

#[cfg(feature = "network")]
#[tokio::test]
async fn email_url_regex_pass() {
    let value = Formats {
        email: "team@example.com".to_owned(),
        source_url: "https://example.com/posts/1".to_owned(),
        urn: "urn:isbn:0451450523".to_owned(),
        slug: "hello-rust-2024".to_owned(),
    };

    Validator::new().validate(&value).await.unwrap();
}

#[cfg(feature = "network")]
#[tokio::test]
async fn email_url_regex_fail() {
    let value = Formats {
        email: "not-email".to_owned(),
        source_url: "example.com/posts/1".to_owned(),
        urn: "not uri".to_owned(),
        slug: "Hello Rust".to_owned(),
    };

    let fields = Validator::new()
        .validate(&value).await
        .unwrap_err()
        .into_fields()
        .unwrap();

    assert_eq!(fields.len(), 4);
    assert_eq!(fields[0].rule(), "email");
    assert_eq!(fields[1].rule(), "url");
    assert_eq!(fields[2].rule(), "uri");
    assert_eq!(fields[3].rule(), "regex");
    assert_eq!(fields[3].params().text("pattern"), Some("^[a-z0-9-]+$"));
}

#[tokio::test]
async fn email_rejects_local_dot_and_domain_label_boundaries() {
    for email in [
        ".user@example.com",
        "user..name@example.com",
        "user@-example.com",
    ] {
        let fields = Validator::new()
            .value(&email, "email").await
            .unwrap_err()
            .into_fields()
            .unwrap();

        assert_eq!(fields[0].rule(), "email", "unexpectedly accepted {email}");
    }
}

#[tokio::test]
async fn repeated_dynamic_regex_validation_preserves_errors() {
    let validator = Validator::new();
    let expression = r#"regex(pattern="^[a-z0-9-]+$")"#;

    validator.value(&"hello-rust", expression).await.unwrap();
    let first = validator
        .value(&"Hello Rust", expression).await
        .unwrap_err()
        .into_fields()
        .unwrap();
    let second = validator
        .value(&"Hello Rust", expression).await
        .unwrap_err()
        .into_fields()
        .unwrap();

    assert_eq!(first, second);
}

#[tokio::test]
async fn email_rejects_controls_and_unquoted_local_separators() {
    let v = Validator::new();
    for ch in [
        '\0', '\u{1f}', '\u{7f}', '\u{80}', '\n', '@', ',', ':', ';', '<', '>', '[', ']', '(', ')',
        '\\', '"',
    ] {
        let input = format!("a{ch}b@example.org");
        assert!(
            matches!(v.value(&input, "email").await, Err(Error::Failed(_))),
            "{input:?}"
        );
    }
    for input in [
        "a.b+tag@example.org",
        "用户@例子.中国",
        "a!#$%&'*+-/=?^_`{|}~@example.org",
    ] {
        v.value(&input, "email").await.unwrap();
    }
}

#[tokio::test]
async fn email_tilde_is_only_allowed_in_the_local_part() {
    let v = Validator::new();
    v.value(&"a~b@example.org", "email").await.unwrap();
    for input in ["a@a~b.org", "a@ab.o~rg", "a@例~子.中国"] {
        assert!(
            matches!(v.value(&input, "email").await, Err(Error::Failed(_))),
            "{input}"
        );
    }
}

#[tokio::test]
async fn datetime_checks_leap_seconds_at_the_corresponding_utc_instant() {
    let v = Validator::new();
    for date in [
        "1972-06-30T23:59:60Z",
        "1985-07-01T05:29:60.123+05:30",
        "2015-06-30T20:29:60-03:30",
        "2016-12-31T23:59:60.0-00:00",
        "2016-12-31T00:00:60-23:59",
        "2017-01-01T23:58:60+23:59",
        "2017-01-01T07:59:60+08:00",
        "2024-02-29T12:34:59.1Z",
    ] {
        assert!(v.value(&date, "datetime").await.is_ok(), "{date}");
    }
    for date in [
        "2024-02-01T12:34:60Z",
        "2016-12-31T23:58:60Z",
        "2016-12-31T23:59:60+08:00",
        "2017-01-01T00:59:60-01:00",
        "2017-01-01T07:59:60+08:01",
        "2016-12-31T23:59:61Z",
        "2016-06-30T23:59:60Z",
        "2017-12-31T23:59:60Z",
        "1972-01-01T00:59:60+01:00",
        "0001-01-01T00:59:60+01:00",
    ] {
        assert!(
            matches!(v.value(&date, "datetime").await, Err(Error::Failed(_))),
            "{date}"
        );
    }
}
