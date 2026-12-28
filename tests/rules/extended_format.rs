
#[derive(Debug, Validate)]
struct DocumentFormats {
    #[validate(json)]
    json: String,

    #[validate(datetime)]
    datetime: String,

    #[validate(e164)]
    phone: String,

    #[validate(base32)]
    base32: String,

    #[validate(base64)]
    base64: String,

    #[validate(base64url)]
    base64url: String,

    #[validate(base64rawurl)]
    base64rawurl: String,

    #[validate(hexadecimal)]
    hexadecimal: String,

    #[validate(url_encoded)]
    url_encoded: String,

    #[validate(html)]
    html: String,

    #[validate(html_encoded)]
    html_encoded: String,

    #[validate(jwt)]
    jwt: String,

    #[validate(mac)]
    mac: String,

    #[validate(semver)]
    semver: String,
}

#[tokio::test]
async fn json_datetime_rules_pass() {
    let value = DocumentFormats {
        json: r#"{"ok":true}"#.to_owned(),
        datetime: "2026-07-08T12:30:00Z".to_owned(),
        phone: "+14155552671".to_owned(),
        base32: "MZXW6===".to_owned(),
        base64: "aGVsbG8=".to_owned(),
        base64url: "aGVsbG8=".to_owned(),
        base64rawurl: "aGVsbG8".to_owned(),
        hexadecimal: "0xdeadBEEF".to_owned(),
        url_encoded: "hello%20rust".to_owned(),
        html: "<section>".to_owned(),
        html_encoded: "&lt;".to_owned(),
        jwt: "eyJhbGciOiJOT05FIn0.e30.".to_owned(),
        mac: "01:23:45:67:89:ab".to_owned(),
        semver: "1.2.3-alpha.1+build.5".to_owned(),
    };

    Validator::new().validate(&value).await.unwrap();
}

#[tokio::test]
async fn json_datetime_rules_fail() {
    let value = DocumentFormats {
        json: "{not-json}".to_owned(),
        datetime: "2026-13-08T12:30:00Z".to_owned(),
        phone: "+0123".to_owned(),
        base32: "mzxw6===".to_owned(),
        base64: "aGVsbG8".to_owned(),
        base64url: "aGVsbG8+".to_owned(),
        base64rawurl: "aGVsbG8=".to_owned(),
        hexadecimal: "0xnot-hex".to_owned(),
        url_encoded: "%test%".to_owned(),
        html: "<123nonsense>".to_owned(),
        html_encoded: "&x00".to_owned(),
        jwt: "eyJhbGciOiJOT05FIn0.e30.\n".to_owned(),
        mac: "01:23:45:67:89".to_owned(),
        semver: "1.2.3-0123".to_owned(),
    };

    let fields = Validator::new()
        .validate(&value).await
        .unwrap_err()
        .into_fields()
        .unwrap();
    let rules = fields.iter().map(|field| field.rule()).collect::<Vec<_>>();

    assert_eq!(
        rules,
        vec![
            "json",
            "datetime",
            "e164",
            "base32",
            "base64",
            "base64url",
            "base64rawurl",
            "hexadecimal",
            "url_encoded",
            "html",
            "html_encoded",
            "jwt",
            "mac",
            "semver",
        ]
    );
}

#[tokio::test]
async fn datetime_rejects_empty_fractional_seconds() {
    let fields = Validator::new()
        .value(&"2026-07-08T12:30:00.Z", "datetime").await
        .unwrap_err()
        .into_fields()
        .unwrap();

    assert_eq!(fields[0].rule(), "datetime");
}

#[tokio::test]
async fn mac_accepts_common_notations() {
    let validator = Validator::new();

    validator.value(&"01:23:45:67:89:ab", "mac").await.unwrap();
    validator.value(&"01-23-45-67-89-ab", "mac").await.unwrap();
    validator.value(&"0123.4567.89ab", "mac").await.unwrap();

    for value in [
        "02:00:5e:10:00:00:00:01",
        "02-00-5e-10-00-00-00-01",
        "0200.5e10.0000.0001",
        "00:00:00:00:fe:80:00:00:00:00:00:00:02:00:5e:10:00:00:00:01",
        "00-00-00-00-fe-80-00-00-00-00-00-00-02-00-5e-10-00-00-00-01",
        "0000.0000.fe80.0000.0000.0000.0200.5e10.0000.0001",
    ] {
        validator.value(&value, "mac").await.unwrap();
    }
}

#[tokio::test]
async fn extended_format_rules_pass() {
    let validator = Validator::new();

    for (value, rule) in [
        ("https://example.com:443", "origin"),
        ("data:text/plain;base64,aGVsbG8=", "datauri"),
        ("90.0", "latitude"),
        ("-180", "longitude"),
        ("123-45-6789", "ssn"),
        ("0x0123456789abcdef0123456789ABCDEF01234567", "eth_addr"),
        ("507f1f77bcf86cd799439011", "mongodb"),
        ("mongodb://localhost:27017", "mongodb_connection_string"),
        ("example", "dns_rfc1035_label"),
        ("CVE-2024-12345", "cve"),
        ("@daily", "cron"),
        ("12-3456789", "ein"),
        ("SBICKEN1345", "bic_iso_9362_2014"),
        ("DEUTDEFF500", "bic"),
        ("978-4-87311-368-5", "isbn"),
        ("3 401 01319 X", "isbn10"),
        ("9784873113685", "isbn13"),
        ("1050-124X", "issn"),
        ("4624 7482 3324 9780", "credit_card"),
        ("586824160825533338", "luhn_checksum"),
    ] {
        validator.value(&value, rule).await.unwrap();
    }

    validator.value(&90_i32, "latitude").await.unwrap();
    validator.value(&180_u32, "longitude").await.unwrap();
    validator.value(&10000000116_i64, "luhn_checksum").await.unwrap();
    validator
        .value(&586824160825533338_u64, "luhn_checksum").await
        .unwrap();

    for (value, rule) in [
        ("a".repeat(32), "md4"),
        ("a".repeat(32), "md5"),
        ("a".repeat(64), "sha256"),
        ("a".repeat(96), "sha384"),
        ("a".repeat(128), "sha512"),
        ("a".repeat(32), "ripemd128"),
        ("a".repeat(40), "ripemd160"),
        ("a".repeat(32), "tiger128"),
        ("a".repeat(40), "tiger160"),
        ("a".repeat(48), "tiger192"),
    ] {
        validator.value(&value, rule).await.unwrap();
    }
}

#[tokio::test]
async fn extended_format_rules_fail() {
    let validator = Validator::new();

    for (value, rule) in [
        ("https://example.com/path", "origin"),
        ("data:text/plain,hello", "datauri"),
        ("91", "latitude"),
        ("181", "longitude"),
        ("123456789", "ssn"),
        ("0x0123456789abcdef0123456789ABCDEF0123456", "eth_addr"),
        ("507f1f77bcf86cd79943901z", "mongodb"),
        (
            "mongodb+srv://localhost:27017?",
            "mongodb_connection_string",
        ),
        ("Example", "dns_rfc1035_label"),
        ("CVE-2024-0000", "cve"),
        ("invalid-cron", "cron"),
        ("123456789", "ein"),
        ("SBICKENXX", "bic_iso_9362_2014"),
        ("deUTDEFF", "bic"),
        ("foo", "isbn"),
        ("3423214121", "isbn10"),
        ("978 3 8362 2119 0", "isbn13"),
        ("2051-999X", "issn"),
        ("4624 7482 3324 978A", "credit_card"),
        ("586824160825533328", "luhn_checksum"),
    ] {
        let fields = validator
            .value(&value, rule).await
            .unwrap_err()
            .into_fields()
            .unwrap();

        assert_eq!(fields[0].rule(), rule);
    }

    for (value, rule) in [
        ("A".repeat(32), "md5"),
        ("a".repeat(63), "sha256"),
        ("g".repeat(40), "ripemd160"),
    ] {
        let fields = validator
            .value(&value, rule).await
            .unwrap_err()
            .into_fields()
            .unwrap();

        assert_eq!(fields[0].rule(), rule);
    }
}

#[tokio::test]
async fn cron_checks_field_ranges_lists_steps_and_names() {
    let v = Validator::new();
    for text in [
        "99 88 77 66 55",
        "aa bb cc dd ee",
        "60 * * * *",
        "0 24 * * *",
        "0 0 0 * *",
        "0 0 32 * *",
        "0 0 * 13 *",
        "0 0 * * 8",
        "*/0 * * * *",
        "1,,3 * * * *",
        "10-5 * * * *",
        "0 0 1 xyz mon",
        "0 0 1 JAN FRI#6",
        "0 0 * * MON#0",
        "0 0 * * MON#1,FRI#2",
        "0 0 32W * *",
        "0 0 L-31 * *",
        "0 0 * * */",
        "? 0 * * *",
        "60 0 0 * * *",
        "0 0 0 * * * 10000",
        "0 0 * *",
        "0 0 * * * * * *",
        "@every 1x",
        "@every 0s",
        "@every 1m0",
        "0 0 L- * *",
        "0 0 * * 8L",
        "0 0 * * MÖN",
        "0 0 * * MON#",
        "@daily extra",
        "+1 * * * *",
        "0 0 * * *\n",
    ] {
        assert!(
            matches!(v.value(&text, "cron").await, Err(Error::Failed(_))),
            "{text:?}"
        );
    }
    for text in [
        "* * * * *",
        "59 23 31 12 7",
        "0,15,30,45  9-17 * JAN,MAR MON-FRI",
        "*/5 0 1-31/2 jan-dec 0,6",
        "0 0 12 ? * WED",
        "0 30 8 L * ? 2026",
        "0 0 12 ? * MON#2",
        "0 0 12 ? * 6L",
        "0 0 LW * *",
        "0 0 15W * *",
        "0 0 L-2 * *",
        "0 0 * * SUN-SAT",
        "0 0 * * MON-SUN",
        "0 0 0 ? * FRI 2026-2030/2",
        "@every 1h0m",
        "@reboot",
        "@daily",
        "@every 1h30m",
        "@every 10µs",
    ] {
        v.value(&text, "cron")
            .await
            .unwrap_or_else(|e| panic!("{text:?}: {e}"));
    }
}

#[tokio::test]
async fn duration_checks_whole_input_and_signed_nanosecond_bounds() {
    let v=Validator::new();
    let plan=v.compile::<&str>("duration").unwrap();
    for text in [
        "0","+0","-0","0s","+1h","-1h30m","05m","1h0m0s","1.5s",".5h",
        "1ms2us3µs4μs5ns","0.000000001s","1.000000000000000000000000000s",
        "0.0000000000025h","0.00000000005m","-0.001us",
        "9223372036854775807ns","-9223372036854775808ns",
        "2562047h47m16.854775807s","-2562047h47m16.854775808s",
        "9223372036.854775807s","-9223372036.854775808s",
    ] {
        plan.check(&text).await.unwrap_or_else(|e|panic!("{text}: {e:?}"));
    }
    for text in [
        "","00","1","1h30","s","1d","1H","1 M"," 1s","1s ","1s\n","一秒","１s",
        "+","-","--1s","+1m-2s","1s+1s",".s","1.s","1..1s","1,5s","PT1H","NaN","inf",
        "0.1ns","0.0000000001s","0.0000000000001h","1e6s","1s0.1ns","1\0s",
        "9223372036854775808ns","-9223372036854775809ns",
        "2562047h47m16.854775808s","-2562047h47m16.854775809s",
        "9223372036854775807ns1ns","9223372036.8547758071s",
        "18446744073709551615h","18446744073709551616ns",
    ] {
        assert!(matches!(plan.check(&text).await,Err(Error::Failed(_))),"{text}");
    }
    assert!(matches!(v.compile::<String>("duration=ms"),Err(Error::InvalidRuleExpression{..})));
    for text in ["@every -1s","@every .5h","@every 0"] {
        assert!(matches!(v.value(&text,"cron").await,Err(Error::Failed(_))));
    }
    v.value(&"1ns".repeat(20000),"duration").await.unwrap();
    let too_precise=format!("0.{}1s","0".repeat(100000));
    assert!(matches!(v.value(&too_precise,"duration").await,Err(Error::Failed(_))));
}
