# Rule Reference

[中文](rules.zh-CN.md)

## Built-In Rules

Current built-in rules:

- Required/Optional: `required`, `isdefault`, `omitempty`
- Size: `length`, `min`, `max`, `range`
- Compare: `eq`, `ne`, `eq_ignore_case`, `ne_ignore_case`, `gt`, `gte`,
  `lt`, `lte`
- Field-aware: `eq_field`, `ne_field`, `gt_field`, `gte_field`, `lt_field`,
  `lte_field`, `fieldcontains`, `fieldexcludes`, `required_if`,
  `required_unless`, `skip_unless`, `required_with`, `required_with_all`,
  `required_without`, `required_without_all`, `excluded_if`, `excluded_unless`,
  `excluded_with`, `excluded_with_all`, `excluded_without`,
  `excluded_without_all` for derive and Schema validation
- Collection: `unique`
- Choice: `oneof`, `oneofci`, `noneof`, `noneofci`
- String: `contains`, `containsany`, `containsrune`, `excludes`,
  `excludesall`, `excludesrune`, `startswith`, `endswith`, `startsnotwith`,
  `endsnotwith`, `ascii`, `printascii`, `multibyte`, `alpha`, `alphaspace`,
  `alphaunicode`, `alphanum`, `alphanumspace`, `alphanumunicode`, `numeric`,
  `number`, `lowercase`, `uppercase`, `boolean`

  For text, `number` accepts ASCII digits only. `numeric` also accepts a leading
  sign and a decimal fraction. Both rules accept native integers and finite
  floats. NaN and either infinity fail these rules with `Error::Failed`.
  `check_serde` rejects non-finite floats as `Error::InvalidData` before rules run.
- Format: `email`, `regex`, `json`, `datetime`, `e164`, `base32`, `base64`,
  `base64url`, `base64rawurl`, `hexadecimal`, `url_encoded`, `html`,
  `html_encoded`, `jwt`, `mac`, `semver`, `origin`, `datauri`, `latitude`,
  `longitude`, `ssn`, `md4`, `md5`, `sha256`, `sha384`, `sha512`,
  `ripemd128`, `ripemd160`, `tiger128`, `tiger160`, `tiger192`, `eth_addr`,
  `mongodb`, `mongodb_connection_string`, `dns_rfc1035_label`, `cve`, `cron`, `duration`,
  `ein`, `bic_iso_9362_2014`, `bic`, `isbn`, `isbn10`, `isbn13`, `issn`,
  `credit_card`, `luhn_checksum`, `hexcolor`, `rgb`, `rgba`, `hsl`, `hsla`,
  `cmyk`
- Network: `url`, `uri`, `http`, `https`, `ip`, `ipv4`, `ipv6`,
  `cidr`, `cidrv4`, `cidrv6`, `hostname`,
  `hostname_port`, `hostname_rfc1123`, `fqdn`, `port`, `uuid`, `uuid3`,
  `uuid4`, `uuid5`, `uuid7`, `uuid_rfc4122`, `uuid3_rfc4122`, `uuid4_rfc4122`,
  `uuid5_rfc4122`, `ulid`, `tcp4`, `tcp6`, `tcp`, `udp4`, `udp6`, `udp`
- Alias: `iscolor`

Native, JSON and schema booleans share the same presence semantics. Both `true` and `false` satisfy `required`. Only `false` is the default and is skipped by `omitempty`. Missing fields and `null` fail `required`. Cross-field presence checks follow the same convention.

The `omitempty` control accepts no parameters, including inside aliases and schemas. An empty value skips the remaining rules and the subtree for that field. `skip_unless` skips the same work if any key-value condition does not match and requires the field when all match. Parameter preflight and schema field type checks still apply.

`email` rejects whitespace and control characters. The local part rejects separators such as commas, angle brackets and quotes. Plus signs and Unicode are supported. `url`, `uri`, `http` and `https` reject raw whitespace and control characters anywhere in the input, including fragments, before parsing. Percent-encoded sequences such as `%20` and `%0A` are allowed in paths.

The `datetime` rule requires ASCII digits in each date, time and offset component. A sign is allowed only at the start of the offset.

### Single-character parameters

`containsrune` and `excludesrune` require exactly one Unicode scalar. Both
`好` and `🎯` are valid. Empty strings, `ab`, a decomposed `e` followed by
U+0301 and multi-scalar emoji produce `Error::InvalidRuleExpression` during
preflight, even behind `omitempty`. Use `containsany` or `excludesall` for
a set of characters.

### Format validation boundaries

- `datetime` accepts second 60 only at a published positive leap second after applying the UTC offset. For example, `2016-12-31T23:59:60Z` and `2017-01-01T07:59:60+08:00` represent the same instant. The built-in table covers [IERS Bulletin C 72](https://hpiers.obspm.fr/iers/bul/bulc/Leap_Second.dat) and requires no network access.
- `ulid` requires 26 case-insensitive Crockford Base32 characters. The first digit must be between `0` and `7` to fit in 128 bits.
- `hostname`, `hostname_rfc1123`, `hostname_port` and `fqdn` limit the host to 253 bytes and each label to 63 bytes. The port and the optional final root dot accepted by `fqdn` do not count toward this limit.
- `email` allows `~` before `@` and rejects it in the domain.
- `origin` accepts HTTP(S) origins such as `https://example.com` and `https://[2001:db8::1]:443`. Use brackets only for IPv6 addresses. Write hostnames and IPv4 addresses directly. Ports range from 1 to 65535.
- `datauri` accepts Base64 data URIs such as `data:;base64,SGk=` and `data:text/plain;charset=utf-8;base64,SGk=`. The media type is optional. Write parameters as `name=value` and percent-encode spaces and separators in values. Starting with `0.5.19`, the header must end in `;base64` immediately before the comma. The payload must satisfy the `base64` rule.
- `json` checks the syntax of one complete JSON value and permits duplicate keys. It treats object keys as literal text, including names used internally by Serde. Schema parsing and `check_serde` still reject duplicate keys.

## Parameter Signatures

Rule parameters are strict. Positional and named parameters cannot be mixed in
one rule, unknown names are rejected, and semantic validation happens before
data-dependent short-circuiting.

| Rules | Parameters | Supported values |
| --- | --- | --- |
| `required`, `isdefault`, `omitempty` | none | any `Value` |
| `length` | named `exact`, `min`, `max`, optional `unit` | strings, collections and numbers. Only strings accept `unit` |
| `min`, `max` | one text value | strings, collections, `int`, `uint`, `float` |
| `range` | required named `min`, `max` | strings, collections, `int`, `uint`, `float` |
| `eq`, `ne`, `gt`, `gte`, `lt`, `lte` | optional `value`; ordered time rules may omit it | strings, collections, numeric values, and supported time comparisons |
| `eq_ignore_case`, `ne_ignore_case` | required `value` | strings |
| `*_field`, `fieldcontains`, `fieldexcludes` | one target field named `compare` | derive and Schema field contexts |
| `required_if`, `required_unless`, `excluded_if`, `excluded_unless`, `skip_unless` | one or more `field=value` pairs | derive and Schema field contexts |
| `required_with*`, `required_without*`, `excluded_with*`, `excluded_without*` | one or more field names | derive and Schema field contexts |
| `unique` | optional field list `fields` | collections; parameterized form requires element field access |
| `oneof`, `oneofci`, `noneof`, `noneofci` | one or more `values` | strings, `int`, and `uint` |
| `contains*`, `excludes*`, `startswith`, `endswith`, `startsnotwith`, `endsnotwith` | required `value` | strings |
| `regex` | required `pattern` | strings |

For integer inputs, `oneofci` and `noneofci` use the same exact comparisons as
`oneof` and `noneof`. Every candidate must parse as an integer of the expected
sign, even if an earlier candidate matches. Case folding applies only to strings.

Equivalent expression forms include:

```text
min=3
range(min=1,max=10)
oneof("draft","published")
required_if(status="draft")
unique(email,profile.id)
```

Rules not listed in the table take no parameters. Their accepted kinds follow
the family descriptions below; unsupported kinds fail validation or return an
`InvalidRuleExpression` when the rule configuration itself is impossible.

Ordered comparison and size rules dispatch by field type:

- Strings count Unicode scalar values by default.
- Vectors, arrays, slices, and maps use item count.
- `int`, `uint`, and `float` values use their own numeric families.
- `std::time::SystemTime` supports no-parameter time comparison against a
  captured `now` and same-kind `*_field` comparison.
- `None`, `Some(None)` and `Some(serde_json::Value::Null)` represent missing
  values. They fail `required`, match a `null` condition and share one key for
  `unique`. Other present options, including `Some(false)`, `Some(0)` and
  `Some("")`, satisfy `required`. Rules that skip missing values still skip them.

Length bounds must be non-negative integers. This applies to `length`,
`min`, `max`, `range`, `gt`, `gte`, `lt` and `lte` on strings and collections,
and to `eq` and `ne` on collections. A negative length produces
`Error::InvalidRuleExpression` during preflight. Text equality still compares
the literal text, so `eq=-1` matches the string `"-1"`. Signed integers and
floats keep their negative numeric bounds. For untyped JSON, the check
runs when the actual input kind is known.

For a text field, a missing or null target fails `fieldcontains` and passes
`fieldexcludes`. If both values are present, both must expose text or the
rule fails. A missing source still skips both rules.

`required_if`, `required_unless`, `excluded_if`, `excluded_unless` and
`skip_unless` compare text, booleans, numbers or collection lengths.
For `Kind::Time` and `Kind::Other` (including `IpAddr`), only a `null`
condition is supported. Preflight returns `Error::InvalidRuleExpression`
for other literals even when an earlier condition would decide the result.

Floating-point comparisons, ranges and cross-field conditions require finite
parameters in the declared precision. Preflight returns `Error::InvalidRuleExpression`
for `ne=NaN`, `lt=inf` or `max=1e999`. A boundary of `1e39` fits `f64` but
overflows `f32`. Text equality still accepts the literal string `"NaN"`.

Equality rules compare string content instead of length. `length` rejects an
empty configuration and does not allow `exact` together with `min` or `max`;
`length` and `range` reject reversed bounds during parameter preflight.

Choice rules dispatch by field type for strings, `int` values, and `uint` values.
URL and URI rules use structured parsers. `hostname` follows RFC952, while
`hostname_rfc1123` permits a leading digit. `fqdn` requires at least two
labels and a final label starting with a letter. Labels cannot start or end
with a hyphen. A single trailing root dot is allowed.
`port` and the port in `hostname_port` require ASCII digits with a value from
1 through 65535. CIDR prefix lengths also require ASCII digits. Leading zeros
are allowed, but `+80` and `10.0.0.0/+8` fail. The `uri` rule rejects raw
whitespace and control characters anywhere, including the fragment after
`#`. Use `%20` for a space.

`cidr` accepts IPv4 or IPv6 address-prefix notation, while `cidrv4` additionally
requires a canonical network address. `mac` accepts 6-, 8-, and 20-octet link
addresses, and lowercase `uuid4` / `uuid5` / `uuid7` check both version and RFC variant.

### String length

For strings, `length(exact=3,unit=bytes)` checks the number of UTF-8 bytes.
`length(min=1,max=20,unit=chars)` counts Unicode scalar values. Both units
are available without default features. `unit=graphemes` counts extended
grapheme clusters and requires the optional `graphemes` Cargo feature.
For example, `"e\u{301}"` contains 3 bytes, 2 scalars and 1 cluster.
The input is never normalized.

Use `#[validate(length(max = 80, unit = "bytes"))]` on a string or wrap it
in `dive(...)` to apply it to each string in a collection. Leave out `unit`
to count collection elements or use a custom `Value::len()`. An explicit
unit needs `Kind::String` and text from `Value::string()`. Unknown units,
disabled grapheme support and incompatible declared kinds result in
`Error::InvalidRuleExpression` during preflight. A failed length check
retains `unit` in its error parameters. Standalone `min`, `max` and
`range` keep their original semantics.

### UUID v7 and duration

`uuid7` belongs to `network`. Like `uuid4` and `uuid5`, it requires lowercase
hexadecimal digits in an 8-4-4-4-12 layout. It checks the version nibble
(`7`) and variant (`8`, `9`, `a` or `b`) defined by
[RFC 9562](https://www.rfc-editor.org/rfc/rfc9562.html#section-5.7).
It does not check timestamp freshness.

`duration` belongs to `format`. An optional leading sign applies to the whole
value. Use a bare `0` or one or more decimal components with units `ns`,
`us`, `µs`, `μs`, `ms`, `s`, `m` or `h`. Fractions require digits after the
point. Each component must be exact in nanoseconds and the total must fit
in `i64` nanoseconds. For instance, `-1h30m`, `.5s` and `250ms` pass. `1d`,
`0.1ns`, `1 s` and `9223372036854775808ns` fail. The cron grammar is unchanged.

Both rules take no parameters. Their features are on by default. Custom
rules or aliases using the same names must be renamed or their corresponding
built-in feature disabled.

### Cron expressions

`cron` checks syntax and field bounds without predicting calendar occurrences.

- Five fields specify minute (0–59), hour (0–23), day of month (1–31), month (1–12) and weekday (0–7). Six fields prepend seconds (0–59). Seven fields also append a year (1970–9999).
- Use `*`, lists, ascending ranges, positive steps and case-insensitive three-letter month and weekday names. For example, `*/15 9-17 * JAN,MAR MON-FRI`.
- Both day fields accept `?`. Day of month also supports forms such as `L`, `L-2`, `LW` and `15W`. Weekday accepts forms such as `L`, `6L` and `MON#2`, with an occurrence from 1 to 5.
- Presets include `@annually`, `@yearly`, `@monthly`, `@weekly`, `@daily`, `@hourly` and `@reboot`. Use a positive duration such as `@every 1h30m` with units `ns`, `us`, `µs`, `ms`, `s`, `m` or `h`.
