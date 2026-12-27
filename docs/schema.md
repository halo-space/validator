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

Schema resources are strict. The top level accepts only `fields`, and each
field definition accepts only `type`, `rules`, and `fields`. The only type names
are `string`, `boolean`, `int`, `uint`, `float`, `array`, and `object`.
Nested `fields` are valid only for `object` and `array` types.
The presence of the key is structural even when it is empty: `fields: {}`
infers `object` when `type` is omitted, is rejected for scalar types, and makes
every item of an array an object. An array without `fields` has no item object
constraint.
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

Schema type names and validation rule names belong to different namespaces.
`type: float` declares the field's data type. The `number` rule is a predicate:
it accepts native numeric values and strings containing ASCII digits only, such
as `"12345"`; it rejects signs and decimal points. The `numeric` rule also
accepts native numeric values, but its string form may contain a leading sign
and a decimal fraction, such as `"-12.5"`. Therefore `number` is valid under
`rules`, but is not a valid Schema `type`.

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

Call `validator.prepare()?` during startup to validate and cache the bound
schema. Parsing rejects declarations beyond 32 child scopes. A smaller
`Config::depth` is checked when compiling the schema. Each object or array
with declared `fields` counts as one scope. Parser limits also apply.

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

For a field declared as `type: array` without `fields`, `check_serde` can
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
