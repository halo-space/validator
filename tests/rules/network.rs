
#[derive(Debug, Validate)]
struct NetworkFormats {
    #[validate(cidr)]
    cidr: String,

    #[validate(cidrv4)]
    cidrv4: String,

    #[validate(cidrv6)]
    cidrv6: String,

    #[validate(hostname)]
    hostname: String,

    #[validate(hostname_port)]
    hostname_port: String,

    #[validate(hostname_rfc1123)]
    hostname_rfc1123: String,

    #[validate(fqdn)]
    fqdn: String,

    #[validate(port)]
    port: String,

    #[validate(uuid3)]
    uuid3: String,

    #[validate(uuid4)]
    uuid4: String,

    #[validate(uuid5)]
    uuid5: String,

    #[validate(ulid)]
    ulid: String,
}

#[tokio::test]
async fn expanded_network_rules_pass() {
    let value = NetworkFormats {
        cidr: "192.168.0.0/24".to_owned(),
        cidrv4: "10.0.0.0/8".to_owned(),
        cidrv6: "2001:db8::/32".to_owned(),
        hostname: "api".to_owned(),
        hostname_port: "api.example.com:443".to_owned(),
        hostname_rfc1123: "1.foo.com".to_owned(),
        fqdn: "api.example.com".to_owned(),
        port: "443".to_owned(),
        uuid3: "a987fbc9-4bed-3078-cf07-9141ba07c9f3".to_owned(),
        uuid4: "550e8400-e29b-41d4-a716-446655440000".to_owned(),
        uuid5: "987fbc97-4bed-5078-af07-9141ba07c9f3".to_owned(),
        ulid: "01BX5ZZKBKACTAV9WEVGEMMVRZ".to_owned(),
    };

    Validator::new().validate(&value).await.unwrap();
}

#[tokio::test]
async fn expanded_network_rules_fail() {
    let value = NetworkFormats {
        cidr: "192.168.0.0/33".to_owned(),
        cidrv4: "2001:db8::/32".to_owned(),
        cidrv6: "10.0.0.0/8".to_owned(),
        hostname: "-api".to_owned(),
        hostname_port: "[::1]:443".to_owned(),
        hostname_rfc1123: "foo_bar.example.com".to_owned(),
        fqdn: "api".to_owned(),
        port: "0".to_owned(),
        uuid3: "550e8400-e29b-41d4-a716-446655440000".to_owned(),
        uuid4: "a987fbc9-4bed-3078-cf07-9141ba07c9f3".to_owned(),
        uuid5: "550e8400-e29b-41d4-a716-446655440000".to_owned(),
        ulid: "O1BX5ZZKBKACTAV9WEVGEMMVRZ".to_owned(),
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
            "cidr",
            "cidrv4",
            "cidrv6",
            "hostname",
            "hostname_port",
            "hostname_rfc1123",
            "fqdn",
            "port",
            "uuid3",
            "uuid4",
            "uuid5",
            "ulid",
        ]
    );
}

#[tokio::test]
async fn hostname_port_matches_go_split_host_port_semantics() {
    let validator = Validator::new();

    validator.value(&":8080", "hostname_port").await.unwrap();
    validator
        .value(&"api.example.com:443", "hostname_port").await
        .unwrap();
    validator.value(&"127.0.0.1:443", "hostname_port").await.unwrap();

    for value in [
        "api.example.com",
        "api.example.com:0",
        "api.example.com:65536",
        "api_example.com:443",
        "[::1]:443",
    ] {
        let fields = validator
            .value(&value, "hostname_port").await
            .unwrap_err()
            .into_fields()
            .unwrap();

        assert_eq!(fields[0].rule(), "hostname_port");
    }
}

#[tokio::test]
async fn hostname_rfc1123_accepts_digit_prefix_and_rejects_invalid_boundaries() {
    let validator = Validator::new();

    validator.value(&"1.foo.com", "hostname_rfc1123").await.unwrap();
    validator.value(&"192.168.0.1", "hostname_rfc1123").await.unwrap();

    for value in [
        "test_example",
        "example.",
        "example..com",
        "-example.com",
        "example-.com",
        "foo.bar:80",
        "this-is-a-deliberately-overlong-subdomain-used-for-boundary-test.example.com",
    ] {
        let fields = validator
            .value(&value, "hostname_rfc1123").await
            .unwrap_err()
            .into_fields()
            .unwrap();

        assert_eq!(fields[0].rule(), "hostname_rfc1123");
    }
}

#[tokio::test]
async fn url_uri_and_hostname_rules_match_go_boundaries() {
    let validator = Validator::new();

    for value in [
        "https://example.com/posts/1",
        "http://foobar.中文网/",
        "http://www.foo_bar.com/",
        "http://www.-foobar.com/",
        "mailto:someone@example.com",
        "irc://#channel@network",
        "file://path/to/file.txt",
        "file:///c:/Windows/file.txt",
        "file:////remotehost/path/file.txt",
    ] {
        validator.value(&value, "url").await.unwrap();
    }
    for value in ["/abs/test/dir", "1://example.com", "file:", "file:/"] {
        assert!(validator.value(&value, "url").await.is_err());
    }

    for value in [
        "https://example.com/path#fragment",
        "http://foobar.中文网/",
        "http://www.foo_bar.com/",
        "mailto:someone@example.com",
        "irc://#channel@network",
        "/abs/test/dir",
    ] {
        validator.value(&value, "uri").await.unwrap();
    }
    for value in ["foobar.com", "./rel/test/dir", ""] {
        assert!(validator.value(&value, "uri").await.is_err());
    }

    assert!(validator.value(&"1.foo.com", "hostname").await.is_err());
    validator.value(&"abc1234", "hostname").await.unwrap();
    validator.value(&"1.foo.com", "hostname_rfc1123").await.unwrap();
    validator.value(&"api.example.com.", "fqdn").await.unwrap();
    validator.value(&"test-site.test-site", "fqdn").await.unwrap();
    assert!(validator.value(&"api.example.123", "fqdn").await.is_err());
    assert!(validator.value(&"example", "fqdn").await.is_err());
}

#[tokio::test]
async fn ulid_rejects_ambiguous_characters_and_wrong_length() {
    let validator = Validator::new();

    for value in [
        "0IBX5ZZKBKACTAV9WEVGEMMVRZ",
        "01BX5ZZKBKACTAVLWEVGEMMVRZ",
        "O1BX5ZZKBKACTAV9WEVGEMMVRZ",
        "01BX5ZZKBKACTAV9WEVGEMMVRU",
        "01BX5ZZKBKACTAV9WEVGEMMVRZABC",
    ] {
        let fields = validator
            .value(&value, "ulid").await
            .unwrap_err()
            .into_fields()
            .unwrap();

        assert_eq!(fields[0].rule(), "ulid");
    }
}

#[tokio::test]
async fn rfc4122_uuid_rules_accept_uppercase_and_version_boundaries() {
    let validator = Validator::new();

    validator
        .value(&"a987Fbc9-4bed-3078-cf07-9141ba07c9f3", "uuid_rfc4122").await
        .unwrap();
    validator
        .value(&"a987fbc9-4bed-3078-cf07-9141ba07c9F3", "uuid3_rfc4122").await
        .unwrap();
    validator
        .value(&"57b73598-8764-4ad0-a76A-679bb6640eb1", "uuid4_rfc4122").await
        .unwrap();
    validator
        .value(&"987Fbc97-4bed-5078-9f07-9141ba07c9f3", "uuid5_rfc4122").await
        .unwrap();

    for (value, rule) in [
        ("a987fbc9-4bed-5078-af07-9141ba07c9F3", "uuid4_rfc4122"),
        ("9c858901-8a57-4791-81Fe-4c455b099bc9", "uuid5_rfc4122"),
        ("aaaaaaaa-1111-1111-aaaG-111111111111", "uuid_rfc4122"),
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
async fn lowercase_uuid4_and_uuid5_require_rfc_variant() {
    let validator = Validator::new();

    for (value, rule) in [
        ("550e8400-e29b-41d4-0716-446655440000", "uuid4"),
        ("987fbc97-4bed-5078-0f07-9141ba07c9f3", "uuid5"),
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
async fn cidr_rules_preserve_address_prefix_and_network_semantics() {
    let validator = Validator::new();

    validator.value(&"192.168.0.1/24", "cidr").await.unwrap();
    validator.value(&"2001:db8::1/32", "cidr,cidrv6").await.unwrap();
    let fields = validator
        .value(&"192.168.0.1/24", "cidrv4").await
        .unwrap_err()
        .into_fields()
        .unwrap();
    assert_eq!(fields[0].rule(), "cidrv4");
}

#[tokio::test]
async fn canonical_ip_and_socket_rules_keep_distinct_semantics() {
    let validator = Validator::new();

    validator.value(&"127.0.0.1", "ipv4").await.unwrap();
    validator.value(&"::1", "ipv6").await.unwrap();
    validator.value(&"::1", "ip").await.unwrap();
    validator.value(&"127.0.0.1:80", "tcp4").await.unwrap();
    validator.value(&"[::1]:80", "tcp6").await.unwrap();
    validator.value(&"127.0.0.1:80", "tcp").await.unwrap();
    validator.value(&"[::1]:80", "udp").await.unwrap();
    validator.value(&"127.0.0.1:80", "udp4").await.unwrap();
    validator.value(&"[::1]:80", "udp6").await.unwrap();

    for (value, rule) in [
        ("127.0.0.1:80", "ipv4"),
        ("[::1]:80", "tcp4"),
        ("127.0.0.1:80", "tcp6"),
        (":80", "udp"),
        ("localhost:80", "tcp"),
    ] {
        let fields = validator
            .value(&value, rule).await
            .unwrap_err()
            .into_fields()
            .unwrap();

        assert_eq!(fields[0].rule(), rule);
    }

    for rule in [
        "ip_addr",
        "ip4_addr",
        "ip6_addr",
        "http_url",
        "https_url",
        "tcp_addr",
        "tcp4_addr",
        "tcp6_addr",
        "udp_addr",
        "udp4_addr",
        "udp6_addr",
    ] {
        let error = validator.value(&"127.0.0.1", rule).await.unwrap_err();
        assert!(matches!(error, Error::UnknownRule { name } if name == rule));
    }
}

#[tokio::test]
async fn network_numeric_components_and_uri_fragments() {
    let v = Validator::new();
    for (rule, input) in [
        ("port", "+80"), ("port", "０１"), ("port", "0"), ("port", "65536"),
        ("hostname_port", "example.com:+80"), ("hostname_port", ":+80"),
        ("cidr", "10.0.0.0/+8"), ("cidrv4", "10.0.0.0/+8"),
        ("cidrv6", "::/+32"), ("cidr", "::/129"), ("cidrv4", "10.1.0.0/8"),
        ("uri", "https://example.org/#bad fragment"), ("uri", "/path#bad\nfragment"),
        ("uri", "/path#bad\u{7f}fragment"), ("uri", "https://example.org/\0"),
    ] {
        let error = v.value(&input, rule).await.unwrap_err();
        assert_eq!(error.fields().unwrap()[0].rule(), rule, "{input:?}");
    }
    for (rule, input) in [
        ("port", "0001"), ("port", "65535"), ("hostname_port", ":0080"),
        ("cidr", "10.1.0.0/8"), ("cidrv4", "0.0.0.0/0"),
        ("cidrv4", "10.1.0.1/32"), ("cidrv6", "::1/0"), ("cidrv6", "::1/128"),
        ("uri", "/path#good%20fragment"), ("uri", "https://example.org/#ok"),
    ] {
        v.value(&input, rule).await.unwrap();
    }
}

#[tokio::test]
async fn url_rules_reject_controls_before_parser_normalization() {
    let v = Validator::new();
    for rule in ["url", "uri", "http", "https"] {
        for ch in ['\0', '\u{1f}', '\u{7f}', '\u{80}', '\n', '\t', '\u{2003}'] {
            for input in [
                format!("{ch}https://example.org/"),
                format!("https://example.org/a{ch}b"),
                format!("https://example.org/#end{ch}"),
            ] {
                assert!(
                    matches!(v.value(&input, rule).await, Err(Error::Failed(_))),
                    "{rule} {input:?}"
                );
            }
        }
        v.value(&"https://example.org/a%20b#ok%0A", rule)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn fqdn_rejects_hyphens_at_either_label_boundary() {
    let v = Validator::new();
    for name in [
        "example-.com",
        "example.com-",
        "api.bad-.com.",
        "-bad.com",
        "a.-net",
        "a..com",
    ] {
        assert!(
            matches!(v.value(&name, "fqdn").await, Err(Error::Failed(_))),
            "{name}"
        );
    }
    for name in ["1-a.test-site.", "api.example.com", "a.xn--p1ai"] {
        v.value(&name, "fqdn").await.unwrap();
    }
}

#[tokio::test]
async fn ulid_fits_in_128_bits() {
    let v = Validator::new();
    for lead in "0123456789ABCDEFGHJKMNPQRSTVWXYZ".chars() {
        let id = format!("{lead}{}", "Z".repeat(25));
        for text in [&id, &id.to_ascii_lowercase()] {
            assert_eq!(v.value(text, "ulid").await.is_ok(), lead <= '7', "{text}");
        }
    }
}

#[tokio::test]
async fn host_rules_limit_the_complete_name_without_the_root_dot() {
    let v = Validator::new();
    for last in [61, 62, 63] {
        let host = [
            "a".repeat(63),
            "b".repeat(63),
            "c".repeat(63),
            "d".repeat(last),
        ]
        .join(".");
        let valid = host.len() == 253;
        for (rule, text) in [
            ("hostname", host.clone()),
            ("hostname_rfc1123", host.clone()),
            ("hostname_port", format!("{host}:65535")),
            ("fqdn", host.clone()),
            ("fqdn", format!("{host}.")),
        ] {
            assert_eq!(v.value(&text, rule).await.is_ok(), valid, "{rule} {last}");
        }
    }
}

#[tokio::test]
async fn native_addresses_preserve_families_and_text_fallbacks() {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    let v = Validator::new();
    let v4 = Ipv4Addr::new(192, 0, 2, 1);
    let v6 = v4.to_ipv6_mapped();
    v.value(&v4, "ip,ipv4").await.unwrap();
    v.value(&v6, "ip,ipv6").await.unwrap();
    v.value(&Ipv6Addr::UNSPECIFIED, "ipv6").await.unwrap();
    for (address, ok, wrong) in [(IpAddr::V4(v4), "ipv4", "ipv6"), (IpAddr::V6(v6), "ipv6", "ipv4")] {
        v.value(&Some(address), ok).await.unwrap();
        v.value(&address.to_string(), ok).await.unwrap();
        for err in [v.value(&address, wrong).await, v.value(&Some(address), wrong).await, v.value(&address.to_string(), wrong).await] {
            assert!(matches!(err, Err(Error::Failed(_))));
        }
    }
    v.value(&v4, "startswith=192").await.unwrap();
    v.value(&Option::<IpAddr>::None, "omitempty,ip").await.unwrap();
}

#[tokio::test]
async fn uuid7_checks_version_variant_lowercase_and_layout() {
    let v=Validator::new();
    let plan=v.compile::<String>("uuid7").unwrap();
    for group in ["8000","98c4","abcd","bfff"] {
        let text=format!("017f22e2-79b0-7cc3-{group}-dc0c0c07398f");
        plan.check(&text).await.unwrap();
    }
    for text in [
        "017F22E2-79B0-7CC3-98C4-DC0C0C07398F",
        "017f22e2-79b0-4cc3-98c4-dc0c0c07398f",
        "017f22e2-79b0-7cc3-78c4-dc0c0c07398f",
        "017f22e2-79b0-7cc3-c8c4-dc0c0c07398f",
        "017f22e2-79b0-7cc3-98c4-dc0c0c07398g",
        "017f22e2_79b0-7cc3-98c4-dc0c0c07398f",
        "017f22e279b07cc398c4dc0c0c07398f",
        "017f22e2-79b0-7cc3-98c4-dc0c0c07398f\n",
        "00000000-0000-0000-0000-000000000000",
        "",
    ] {
        assert!(matches!(plan.check(&text.to_owned()).await,Err(Error::Failed(_))),"{text}");
    }
    assert!(matches!(v.compile::<String>("uuid7=1"),Err(Error::InvalidRuleExpression{..})));
    v.value(&"017f22e2-79b0-7cc3-98c4-dc0c0c07398f","uuid").await.unwrap();
}
