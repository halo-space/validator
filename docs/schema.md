# Schema Validation

[中文](schema.zh-CN.md)

## Dynamic Schema Validation

Use `Schema` when rules come from YAML or JSON instead of Rust field
attributes.

```rust
use serde_json::json;
use halo::validator::prelude::*;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let schema = Schema::from_yaml(
        r#"
fields:
  email:
    type: string
    rules:
      - required
      - email
  password:
    type: string
  confirm_password:
    type: string
    rules:
      - eq_field: password
"#,
    )?;
    let data = json!({
        "email": "team@example.com",
        "password": "secret",
        "confirm_password": "secret"
    });

    Validator::with_schema(schema).check_map(&data).await?;
    Ok(())
}
```
This path reuses the same rule registry, aliases, `Value` dispatch, `Error`,
and `Namespace` model as code-level validation.

Schema single-target field rules use the same relative dotted syntax:

```yaml
fields:
  profile:
    type: object
    fields:
      email:
        type: string
  email:
    type: string
    rules:
      - eq_field: profile.email
```

Every intermediate Schema segment must be a declared `object`; arrays are not
traversed by this feature. Missing or null runtime segments produce a missing
target while preserving the terminal field's declared `Kind`. Schema aliases
may contain dotted field rules because alias expansion and path validation both
run while the Schema tree is compiled. A one-segment target is an exact
serialized field name, so names such as `source-url` remain valid. A target
containing `.` always means a nested path; Schema compilation rejects a scope
that also declares a literal dotted field with the same name rather than
choosing one meaning by precedence.

Schema resources are strict. The root requires `fields` and optionally accepts `deny_unknown_fields`.
Field definitions accept `type`, `rules`, `fields`, `items`, `keys`, `values` and `deny_unknown_fields`. The only type names
are `string`, `boolean`, `int`, `uint`, `float`, `array`, and `object`.
Nested `fields` are valid only for `object` and `array` types.
The presence of the key is structural even when it is empty: `fields: {}`
infers `object` when `type` is omitted, is rejected for scalar types, and makes
every item of an array an object. An array without `fields` or `items` has no item type constraint.
Unknown keys and unknown types return `Error::InvalidSchema`. Parameters that
violate a Rule `Signature` return `Error::InvalidRuleExpression` when the
Schema is compiled.
Semantic parameters are also preflighted when the cached Schema tree is built,
before root or field input type checks can short-circuit rule execution.

Schema validation is JSON/YAML-data oriented. It supports `datetime` as a string
rule, but does not support native `SystemTime` values or `type: time`.
Schema rules `gt`, `gte`, `lt` and `lte` always need a comparison value, such
as `gt=0`. Even if `type` is omitted, `prepare()` rejects a missing bound in
a rule, alias or alternative with `Error::InvalidRuleExpression`.

Numeric rules follow the declared Schema family: `int` is signed, `uint` is
unsigned, and `float` requires a floating-point JSON/YAML value. An integer
token is rejected for `type: float`, and a floating-point token is rejected for
`type: int`.

For JSON integers outside the usual `i64` and `u64` ranges, enable
`serde_json/arbitrary_precision` in the consuming project before parsing.
The validator leaves this dependency feature under the application's control.
Comparisons and `unique` preserve integers through `i128` and `u128`. A
validated number outside the supported integer range or a floating-point
exponent that overflows `f64` returns `Error::InvalidData`. A value already
rounded to a float cannot recover the original integer digits.
When `check_map` expects an object at the root or in an array, a number
outside the supported range also returns `Error::InvalidData`. A number
within range in the same position produces a normal `type` failure.

Use `type: float` to declare a floating-point field. Both `number` and
`numeric` are validation rules that accept integers and finite floats.
For strings, `number` accepts ASCII digits only, such as `"12345"`.
`numeric` also permits a leading sign and a decimal fraction, such as
`"-12.5"`. Use these names under `rules`.

For `type: array`, `fields` describes object elements and supports field
uniqueness directly:

```yaml
fields:
  users:
    type: array
    rules:
      - unique: [tenant_id, profile.email]
    fields:
      tenant_id:
        type: uint
      profile:
        type: object
        fields:
          email:
            type: string
            rules: email
```

Element field errors use namespaces such as `users[0].email`. Non-object items
including `null` produce a `type` error at a namespace such as `users[0]`.
`unique: email` is the scalar shorthand for a one-item fields list. If a value
projected by a single or compound unique rule violates a child field type,
unique skips that complete item key and the child reports its indexed `type`
error; malformed input is not reclassified as invalid rule configuration.

### String length

A string field can use `"rules": "length(max=80,unit=bytes)"` in JSON or
`rules: [{length: {max: 80, unit: bytes}}]` in YAML. For arrays, put this rule
on `items` to limit each string and use `length(max=10)` on the array to limit
its size. `prepare()` checks the unit, bounds and declared type. See
[string length](rules.md#string-length) for the optional `graphemes` feature.

### Array items, dynamic maps and unknown fields

Since `0.5.30`, `items` describes each array element. Use `keys` and `values` to validate a dynamic map. This example requires the default `format` feature.

```yaml
deny_unknown_fields: true
fields:
  emails:
    type: array
    rules: min=1
    items: { type: string, rules: [required, email] }
  attributes:
    type: object
    keys: { rules: [required, lowercase] }
    values: { type: string, rules: required }
```

- Array rules run before the elements. An invalid second address has path `emails[1]`. Declaring `items` implies `type: array`.
- Map keys are strings. Supply either or both declarations. The key runs before its value and both use the same JSON-escaped path, such as `attributes["a.b"]`. Either declaration implies `type: object`.
- An item or map value can itself declare fields or another collection. Explicit `null` fails a declared entry type. For untyped entries, use `required` to reject `null`. Named fields continue to treat `null` as missing.
- Choose one shape per node. Use `fields` for named objects or object arrays, `items` for individual array elements, or `keys` and/or `values` for dynamic maps. For projected uniqueness such as `unique(id)`, use an array with `fields`. Only named fields inside an object have siblings.
- Input allows extra fields by default. Set `deny_unknown_fields: true` at the root or alongside `fields` to report an `unknown` field error after the declared fields. This option applies only to the current object or each object in that array. Misspelled configuration keys always fail schema parsing.
- `prepare()` checks static parameters even for empty collections. Both input methods follow the same rule order and honor `fail_fast`.

### Preparation and serialization

Call `validator.prepare()?` during startup to validate and cache the bound
schema. Parsing rejects declarations beyond 32 child scopes. A smaller
`Config::depth` is checked when compiling the schema. Each `fields`, `items` or map declaration counts as one scope. Map keys and values share that depth. Parser limits also apply.

If a rule's signature or parameter callback recursively prepares the same
validator on the same thread, the inner call returns `Error::InvalidSchema`.
Other threads can wait for the cached tree. Avoid waiting inside a callback
for another thread that needs the same initialization to finish.

`check_serde` limits recursive serialization to 128 adapter frames,
including wrappers and containers in undeclared data. Exceeding this
limit returns `Error::InvalidData`. Custom serializers remain responsible
for recursion internal to their own code.

If the data already implements `serde::Serialize`, use `check_serde(...)`.
Schema field names follow the serialized data shape, including
`serde(rename)`, `serde(rename_all)`, `serde(skip_serializing_if)`, and
`serde(flatten)`.
The Schema is resolved and compiled before user serialization, so
`MissingSchema` or invalid Schema configuration cannot be hidden by a custom
serializer failure.

Since 0.5.35, `items.fields` selects fields within each element. If only
`id` is needed, unused text still passes through serialization checks
without being stored in the temporary JSON object. Rules that need the
whole object and extensions that can read an entire row retain that data.
Array indices and strict unknown-key errors stay intact.

For a field declared as `type: array` without `fields` or `items`, `check_serde` can
count elements without storing the entire array when rules only check
presence or length. For example, `min=1` still visits every element, so a
later invalid value fails the call. An empty `fields: {}` still requires
object elements. Rules that read items, such as `unique`, keep the data
they need. Array length comes from the actual elements emitted by Serde.

`check_serde` returns `Error::InvalidData` when two entries in the same object
produce the same JSON key. This includes collisions from `serde(flatten)`,
`serde(rename)` and map keys such as the integer `1` and the string `"1"`.
Different objects may reuse a key. Skipped fields do not count. If you build
a `serde_json::Value` first, `check_map` cannot detect keys already overwritten.

The same checks apply to top-level and nested `serde_json::value::RawValue`.
Embedded JSON shares the outer serialization depth budget. Duplicate keys are
compared after decoding JSON escapes, so `"a"` and `"\u0061"` collide.

`check_serde` rejects NaN and infinite floats anywhere in the serialized
data with `Error::InvalidData`. Real nulls and `None` keep their usual
meaning. For `f32` values and map keys, `check_serde` uses the spelling
that `serde_json` writes for the original `f32`. For example, a key of
`1e-6_f32` and the string key `"0.000001"` in one object are duplicates.
For numeric fields, `check_serde` parses that decimal directly as an `f64`.
This keeps identical decimal values equal across `f32` and `f64` fields
without a tolerance. Map keys keep their original spelling.
`check_map` uses the numbers already present in the input. It cannot undo
rounding or recover a non-finite number converted to null.

`Schema::from_json` rejects duplicate keys at every level. Numeric parameters
such as `{"min": 0.5}` work even when another dependency enables
`serde_json/arbitrary_precision`. Float rules still compare values using the
declared floating-point type.

Since 0.5.26, `{"min": 3e23}` and `min=3e23` use the same floating-point
boundary. The validator enables `serde_json/float_roundtrip`. Cargo unifies
this feature for consumers sharing the same `serde_json` dependency. The
application still controls `arbitrary_precision` and `raw_value`.

Schema compilation
rejects ambiguous error paths even without a cross-field rule. For example,
a literal `a.b` cannot coexist with child `b` under object `a`. Object arrays
reserve indexed paths such as `rows[0].name`.

Since 0.5.34, both input methods quote declared names that are empty, contain a dot, or contain the sequence `["` in error paths. A child under an empty key appears as `[""].name`. A literal `a.b` appears as `["a.b"]`, distinct from a child at `a.b`. A literal `[0]` below `data` still appears as `data.[0]`. Use the original keys in the schema and input. For declared fields, `field()` still returns the original name.

```rust
use serde::Serialize;
use halo::validator::prelude::*;

#[derive(Serialize)]
struct User {
    #[serde(rename = "user_name")]
    name: String,
    email: String,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let schema = Schema::from_yaml(
        r#"
fields:
  user_name:
    type: string
    rules:
      - required
  email:
    type: string
    rules:
      - email
"#,
    )?;
    let user = User {
        name: "alice".to_owned(),
        email: "alice@example.com".to_owned(),
    };

    Validator::with_schema(schema).check_serde(&user).await?;
    Ok(())
}
```
