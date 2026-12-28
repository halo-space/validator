# Validation Guide

[中文](guide.zh-CN.md)

## Usage

```rust
use halo::validator::prelude::*;

#[derive(Debug, Validate)]
struct User {
    #[validate(required, length(min = 3, max = 20))]
    name: String,

    #[validate(omitempty, email)]
    email: String,

    #[validate(gte = 0, lte = 130)]
    age: u8,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let user = User {
        name: "alice".to_owned(),
        email: "alice@example.com".to_owned(),
        age: 42,
    };

    Validator::new().validate(&user).await?;
    Ok(())
}
```

## Stopping at the first error

Validation collects all field errors by default. With `fail_fast(true)`,
the first confirmed failure skips later rules, items, fields and callbacks.
The setting applies to direct and compiled values, derived structs and schemas.
Use `Validator::with_schema(config.bind(schema))` to keep it when binding a schema.

```rust
use halo::validator::prelude::*;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let validator = Validator::from(Config::default().fail_fast(true));
    let title = validator.compile::<String>("required,length(min=3)")?;
    let error = title.check(&String::new()).await.unwrap_err();
    let fields = error.fields().unwrap();
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].rule(), "required");
    Ok(())
}
```

- In `a|b`, failure of `a` still allows `b` to succeed. The current field
  checks its parameters before execution. Schema preflight covers the entire tree.
- Struct fields follow declaration order. Schema siblings follow sorted field
  names. Collections follow iterator order, so the first failure can vary for a `HashMap`.
- Early return from `partial` or `except` leaves remaining selectors unchecked.
  A completed traversal still reports unknown paths.
- A running callback finishes. Struct-level checks keep the first error that
  matches the selection. Handwritten `Validate` implementations control their
  own internal execution.

## Enums

Derive `Validate` directly on an enum. Only the active variant prepares parameters and runs its rules. Unit variants have no field rules. The [example](../examples/variants.rs) covers all four shapes.

```rust
use halo::validator::prelude::*;

#[derive(Validate)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
enum Login {
    Password {
        #[validate(required)]
        user_name: String,
        #[validate(length(min = 8))]
        password: String,
    },
    Guest,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let v = Validator::new();
    let login = Login::Password {
        user_name: String::new(),
        password: "short".into(),
    };
    let error = v.partial(&login, ["Password.user_name"]).await.unwrap_err();
    let fields = error.fields().unwrap();
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].namespace().as_str(), "userName");
    assert_eq!(fields[0].struct_namespace().as_str(), "Login.Password.user_name");
    v.validate(&Login::Guest).await
}
```

Use relative Rust paths for `partial`, `except` and `filter`. Select a whole variant with `Password`, a named field with `Password.user_name`, a newtype payload with `Token[0]` or a tuple position with `Pair[1]`. Paths into collections can include variants, as in `events[2].Profile[0].full_name`. An inactive variant, unknown field or invalid position fails selector lookup with `Error::UnknownField`. Filters see the variant before its members.

Cross-field rules refer to siblings in the same variant. Use `nested` on a contained enum and `dive(nested)` for collections. After field rules, the active variant's `#[validate(check = "check")]` callbacks run before enum-level callbacks. Both receive the whole enum and `&mut Valid`. Report relative fields such as `valid.field("user_name")` or `valid.field("[1]")`.

### Serde paths

For `Login.Password.user_name` with serialized names `password` and `userName`, the Rust path remains available through `struct_namespace()`.

| Serde representation | `namespace()` |
| --- | --- |
| External tag | `password.userName` |
| `tag = "type"` | `userName` |
| `tag = "type", content = "data"` | `data.userName` |
| `untagged` | `userName` |

Enum-level `rename_all` applies to variants. A field's `rename` overrides the variant's `rename_all`, which takes precedence over enum-level `rename_all_fields`. Only serialization names affect these paths. Newtype payloads omit the outer `[0]` on the wire. An untagged root scalar uses `$value`. Tuple positions account for statically skipped fields. A tuple field with `skip_serializing_if` and subsequent positions retain Rust diagnostics because validation never calls serialization predicates. Internally tagged enums cannot use multi-field tuple variants.

When `#[serde(flatten)]` and `#[validate(nested)]` place an enum in its parent object, only the active variant contributes keys. A nested record or map in an inline newtype shares that key space. A collision with a parent field or internal tag returns `Error::InvalidData`. Use `check_serde` with a bound schema to inspect the output of a custom serializer.

## Selective Validation

Derived models can validate only part of a value without duplicating their
rules:

```rust
let validator = Validator::new();

validator.partial(&user, ["name", "profile.email"]).await?;
validator.except(&user, ["password_hash"]).await?;
validator.filter(&user, |namespace| {
    matches!(namespace.as_str(), "profile" | "profile.email")
}).await?;
```

Selectors use relative Rust struct namespaces, without the root type name.
Nested fields use dot paths, collection entries use concrete namespaces such as
`items[0].email`, and map entries use the same quoted-key form returned in
errors. Selecting a parent includes its complete subtree. Excluding a parent
skips its complete subtree. Excluding one child keeps its siblings. You can
exclude both a parent and a child, as in `except(&user, ["profile", "profile.email"])`.
The excluded subtree runs no rules or callbacks. Selectors still need valid
field names, in-bounds indices and existing map keys. Paths reported by a
struct-level callback do not declare new fields.

The `filter` callback has positive semantics: `true` validates that field or
entry, while `false` skips it and its descendants. A callback that wants a
nested field must also return `true` for its ancestors. The callback may be
called more than once for a namespace and should not rely on call count.
Struct-level errors are filtered through the same selection. An empty
`partial` selection validates nothing; an empty `except` selection is the same
as full validation. Every non-empty selector must match a declared field or
collection entry; otherwise validation returns `Error::UnknownField`. Wildcard
paths are not supported. Selective validation is generated by `#[derive(Validate)]`;
a hand-written `Validate` implementation supports full validation only.

### Named selections

```rust
let config = Config::new()
    .scene("login", ["email", "password"])?
    .scene("edit", ["name", "profile.email"])?;
let validator = Validator::from(config);
validator.scene(&user, "login").await?;
```

A scene is a named list of `partial` paths on a derived struct or enum.
Use relative Rust paths, even for renamed fields. A config can reuse a scene
across inputs with matching paths. Each execution has its own match state.
Names are case sensitive and may contain ASCII letters, digits, underscores
and hyphens. They are independent of rule and alias names. Registering a
scene twice returns `DuplicateName`. Empty selections, blank paths, invalid
names and unregistered scenes return `InvalidSchema`. Path lookup and error
ordering follow `partial` on the current input.

## Direct Value Validation

Use `value(...)` when a struct is unnecessary.

```rust
use halo::validator::prelude::*;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let email = "alice@example.com";

    Validator::new().value(&email, "required,email").await?;
    Validator::new().value(&"192.168.0.0/24", "cidr").await?;
    Validator::new().value(&"1.foo.com", "hostname_rfc1123").await?;
    Validator::new().value(&"550e8400-e29b-41d4-a716-446655440000", "uuid4").await?;
    Validator::new().value(&"01BX5ZZKBKACTAV9WEVGEMMVRZ", "ulid").await?;
    Validator::new().value(&r#"{"ok":true}"#, "json").await?;
    Validator::new().value(&"2026-07-08T12:30:00+08:00", "datetime").await?;
    Ok(())
}
```

Direct value failures use `$value` as their namespace and field name.
Runtime expressions are strict: empty rules, empty alternatives, unbalanced
parentheses, unclosed quotes, and dangling escapes return
`Error::InvalidRuleExpression`. Inside quoted parameters, `\\` escapes the next
character, so use `\\\\` when the parameter itself needs one backslash.

## Preparing rules at startup

Compile a single-value expression once and keep the returned `Compiled<V>`.
Use `prepare()` on a validator with a bound schema to catch configuration
errors before accepting requests. Both operations are synchronous and
invoke parameter checks without running `Rule::check`.

```rust
use halo::validator::prelude::*;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let schema = Schema::from_json(r#"{"fields":{"qty":{"type":"uint","rules":["min=1"]}}}"#)?;
    let config = Config::default().depth(8);
    let validator = Validator::with_schema(config.bind(schema));

    let qty = validator.compile::<u32>("min=1")?;
    validator.prepare()?;

    qty.check(&3).await?;
    validator.check_map(&serde_json::json!({"qty": 3})).await?;
    Ok(())
}
```

A compiled handle keeps the rule group alive even with caching disabled.
Cloning the handle shares the group. Each `check` gets a fresh time and
error list. For inputs such as `serde_json::Value` the concrete kind can
vary, so validation repeats type-specific preflight for each input.

`prepare()` returns `Error::MissingSchema` without a bound schema.
A zero schema cache capacity makes preparation a configuration check only.
With caching enabled, the prepared tree serves both `check_map` and
`check_serde`. The ordinary `value` and schema methods still compile on demand.

## Nested Structs

Nested validation is explicit. Use `nested` when a child struct should run its
own `Validate` implementation.

```rust
use halo::validator::prelude::*;

#[derive(Debug, Validate)]
struct Profile {
    #[validate(required)]
    display_name: String,
}

#[derive(Debug, Validate)]
struct User {
    #[validate(nested)]
    profile: Profile,
}
```

For `Option<T>`, `None` skips nested validation. Use `required, nested` when
the optional child must be present.

`partial` and `except` recognize declared paths such as `profile.email` even
when `profile` is absent. A misspelled child still returns `Error::UnknownField`.
Collection indices must exist in the data. Recursive trees can use
`#[validate(dive(nested))]` on `Vec<Node>`. The validation future remains `Send`.

`required` checks that a value is present. A boolean `false` is still present,
so `#[validate(required)] enabled: bool` passes when `enabled == false`; use
`isdefault` when the boolean must be its default value.

The root is depth 0. Each visited nested struct or nested schema object
adds one level, including an object reached through a collection. Siblings
share the same level. `Config::depth(8)` allows eight levels. The default
and hard maximum are 32. A limit of zero allows only the root scope.
Struct validation returns `Error::InvalidData` when entering an over-limit
child. Absent or unselected children do not consume a level. Schema
compilation checks all declared child scopes, including empty `fields`,
and reports `Error::InvalidSchema` before reading input.

Struct depth errors include the full path from the root field, such as
`groups["east"].children[0].children[1]`. Schema depth errors use the
declaration path, such as `groups.children`, without runtime indices.

## Collection Dive

Use `dive(...)` when rules should apply to each collection element.

```rust
use halo::validator::prelude::*;

#[derive(Debug, Validate)]
struct Form {
    #[validate(required, gt = 0, unique, dive(required))]
    tags: Vec<String>,
}
```

Element errors include the collection index, such as `Form.tags[1]`. `dive(...)`
supports Vec, arrays, slice references, and map key/value validation.
Element rule parameters are preflighted from their declared `Value` kind before
iteration, so an empty collection cannot hide an invalid rule configuration.

```rust
use std::collections::HashMap;
use halo::validator::prelude::*;

#[derive(Debug, Validate)]
struct Labels {
    #[validate(unique, dive(keys(max = 10), values(required)))]
    labels: HashMap<String, String>,
}
```

Map entry errors include the key, such as `Labels.labels["source"]`.
For maps, `unique` checks map values because map keys are already unique.
Floating-point uniqueness follows equality semantics: repeated NaN values are
not duplicates, while `0.0` and `-0.0` are duplicates. A known scalar Kind is
rejected during parameter preflight, so `omitempty` cannot hide invalid use of
`unique`.

Struct collections can be unique by one or more element-relative fields:

```rust
use halo::validator::prelude::*;

#[derive(Debug)]
struct Profile {
    email: String,
}

#[derive(Debug)]
struct Member {
    tenant_id: u64,
    profile: Profile,
}

#[derive(Debug, Validate)]
struct Team {
    #[validate(unique = ["tenant_id", "profile.email"])]
    members: Vec<Member>,
}
```

`unique = "email"` remains the one-field shorthand for
`unique = ["email"]`. The bound error parameter is always
`fields = ["email"]` or the declared compound list. Paths are relative to each
element, and only terminal fields need to implement `Value`. Duplicate errors
stay on `Team.members`. Map projection, projection inside `dive(...)`, and
native `Validator::value(&members, "unique=email")` do not provide element
field context; the direct entry returns `MissingFieldContext`.

Native collections participate in rules outside `dive(...)` through `Value`.
Built-in scalar elements such as strings and numbers already implement it. A
custom element type must implement `Value` before its collection can use rules
that read the elements themselves, such as no-parameter `unique`:

```rust
use halo::validator::prelude::*;

#[derive(Debug)]
struct Item {
    id: u64,
}

impl Value for Item {
    fn kind(&self) -> Kind {
        Kind::Uint(UintKind::U64)
    }

    fn declared_kind() -> Option<Kind> {
        Some(Kind::Uint(UintKind::U64))
    }

    fn required(&self) -> bool {
        self.id != 0
    }

    fn uint(&self) -> Option<u128> {
        Some(u128::from(self.id))
    }
}

#[derive(Debug, Validate)]
struct Basket {
    #[validate(required, min = 1, unique)]
    items: Vec<Item>,
}
```

With `dive(nested)`, the outer `required`, `omitempty`, `min`, `max`, `length`
and `range` rules can use the container's length. The elements only need to
derive `Validate`. On an `Option<Detail>`, `required_if` makes the field
mandatory when the condition matches and still validates a supplied child
when it does not match. Use `skip_unless` to skip the child in that case.

```rust
#[derive(Validate)]
struct Detail {
    #[validate(required)]
    title: String,
}

#[derive(Validate)]
struct Order {
    enabled: bool,
    #[validate(required_if(enabled = true), nested)]
    detail: Option<Detail>,
    #[validate(min = 1, dive(nested))]
    items: Vec<Detail>,
}
```

`Value::declared_kind()` defaults to `None` for values whose kind is genuinely
dynamic, such as JSON. Custom statically typed values should return their kind
when they can appear inside `Option` or `dive(...)`; this lets parameter
preflight work even when no concrete value is present.

## Cross-Field Validation

Use `*_field` rules when one field should be compared with a sibling or a
downward nested field.

When a selected rule references a JSON number outside the supported integer
or finite floating-point range, validation returns `Error::InvalidData`.
For example, `partial(&invoice, ["reason"])` still checks the input range of
`amount` for `required_without("amount")`. Unrelated fields are left alone.

```rust
use halo::validator::prelude::*;

#[derive(Debug, Validate)]
struct Signup {
    password: String,

    #[validate(eq_field = "password")]
    confirm_password: String,
}

#[derive(Debug, Validate)]
struct Event {
    start_at: i64,

    #[validate(gt_field = "start_at")]
    end_at: i64,
}

#[derive(Debug)]
struct Contact {
    email: String,
}

#[derive(Debug)]
struct Profile {
    contact: Contact,
}

#[derive(Debug, Validate)]
struct Account {
    profile: Option<Profile>,

    #[validate(eq_field = "profile.contact.email")]
    email: String,
}
```

Supported rules are `eq_field`, `ne_field`, `gt_field`, `gte_field`,
`lt_field`, and `lte_field`. A one-segment target remains a same-level sibling;
a dotted target is relative to the struct containing the validated field and
walks downward. Every `Option<T>` segment is borrowed automatically. If any
target segment is `None`, the target is missing and every comparison rule,
including `ne_field`, fails. A current `Option::None` still skips the
cross-field rule unless `required` is also present.

Only the terminal target must implement `Value`; intermediate structs do not
need `Value` or `Validate`. Reading a path does not run nested validation:
`#[validate(nested)]` remains the only derive instruction that validates the
nested struct itself. Paths accept canonical dot-separated Rust field names
only. They do not support parent/root traversal, arrays, map keys, or
wildcards. A raw field such as `r#type` is written as `"type"`.

Equality and ordering are separate: string equality compares content, while
ordered string rules compare Unicode character count. Collections compare item
count, numeric and `SystemTime` values use their own families, and bool supports
only `eq_field` / `ne_field`. Float NaN is unequal and unordered.

Conditional field rules continue to use same-level sibling fields:

```rust
#[derive(Debug, Validate)]
struct Post {
    status: String,
    email: String,
    phone: String,

    #[validate(required_if(status = "published"))]
    published_at: Option<String>,

    #[validate(required_unless(status = "draft"))]
    title: String,

    #[validate(skip_unless(status = "published"))]
    reviewer: String,

    #[validate(required_with("email", "phone"))]
    contact_name: String,

    #[validate(required_with_all("email", "phone"))]
    all_contact_name: String,

    #[validate(required_without("email", "phone"))]
    fallback_contact: String,

    #[validate(required_without_all("email", "phone"))]
    all_fallback_contact: String,

    #[validate(excluded_if(status = "archived"))]
    archive_note: String,
}
```

Supported conditional rules are `required_if`, `required_unless`,
`skip_unless`, `required_with`, `required_with_all`, `required_without`,
`required_without_all`, `excluded_if`, `excluded_unless`, `excluded_with`,
`excluded_with_all`, `excluded_without`, and `excluded_without_all`. They are
available for derive and Schema validation. `*_if` / `*_unless` compare sibling
field values by type; `*_with` / `*_without` check whether sibling fields are
present and non-empty. The `_all` variants require all referenced fields to
match the condition; the non-`_all` field-list variants trigger when any
referenced field matches the condition. `excluded_*` rules require the current
field to be empty when their condition is triggered.

When all conditions match, `skip_unless` requires the current field and continues
with the remaining rules. If any condition fails to match, it skips the rest
of the field, including collection items and nested fields. Earlier errors
remain and sibling fields are still checked unless fail-fast has triggered.
Use `required_if` to make only the presence check conditional.

Use the quoted string `"null"` when an `*_if` or `*_unless` condition should
match a missing or `Option::None` sibling, including typed numeric fields.

The sentinel also matches JSON null. A present string containing the four
characters `null` does not match. A condition on an `f32` sibling compares
at `f32` precision. The declared type of an optional sibling is checked
even when its value is absent.

## SystemTime Validation

Native time validation intentionally supports only `std::time::SystemTime`, the
standard-library time point closest to Go's `time.Time` use case.

```rust
use std::time::{Duration, SystemTime};
use halo::validator::prelude::*;

#[derive(Debug, Validate)]
struct Event {
    #[validate(lte)]
    created_at: SystemTime,

    #[validate(gt)]
    expires_at: SystemTime,

    #[validate(gt_field = "created_at")]
    updated_at: SystemTime,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let now = SystemTime::now();
    let event = Event {
        created_at: now.checked_sub(Duration::from_secs(60)).unwrap(),
        expires_at: now + Duration::from_secs(60),
        updated_at: now + Duration::from_secs(1),
    };

    Validator::new().validate(&event).await?;
    Validator::new().value(&event.created_at, "lte").await?;
    Ok(())
}
```

For `SystemTime`, no-parameter `lt`, `lte`, `gt`, and `gte` compare against one
captured `now` per validation call. Literal parameters such as
`#[validate(gt = "2026-07-08T00:00:00Z")]` are rejected as configuration
errors because `SystemTime` has no single built-in string format. `eq` and `ne`
do not compare with the current time; use `eq_field` or `ne_field` for time
equality.

The `datetime` rule remains string format validation. Dynamic Schema validation
does not have a native `type: time`; use `type: string` plus `datetime` for
timestamp text.

## Struct-Level Validation

Use a struct-level check when validation depends on custom business logic that
does not fit a built-in rule.

A struct-level check must be an async function returning `()`. Report errors through `Valid`. Returning `bool` or `Result` fails at compile time.

```rust
use halo::validator::prelude::*;

#[derive(Debug, Validate)]
#[validate(check = "validate_draft")]
struct Draft {
    name: String,
    title: String,
}

async fn validate_draft(draft: &Draft, valid: &mut halo::validator::valid::Valid<'_>) {
    if draft.name.is_empty() && draft.title.is_empty() {
        valid
            .field("name")
            .rule("required_without")
            .param("field", "title")
            .push();
        valid
            .field("title")
            .rule("required_without")
            .param("field", "name")
            .push();
    }
}
```

`Valid::field` accepts direct or nested relative paths. The root field must be
declared by the current struct; otherwise validation returns `Error::UnknownField`.
