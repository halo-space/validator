# Extensions

[中文](extensions.zh-CN.md)

## Alias Rules

Aliases let you name reusable rule expressions.

```rust
use halo::validator::prelude::*;

#[derive(Debug, Validate)]
struct Account {
    #[validate(alias = "username")]
    name: String,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let account = Account {
        name: "al".to_owned(),
    };

    let error = Validator::new()
        .alias("username", "required,length(min=3,max=20)")?
        .validate(&account)
        .await
        .unwrap_err();

    assert_eq!(error.fields().unwrap().len(), 1);
    Ok(())
}
```

The default alias `iscolor` is available out of the box:

```rust
#[derive(Debug, Validate)]
struct Theme {
    #[validate(alias = "iscolor")]
    color: String,
}
```

Rules and aliases share one name namespace. `.rule(...)` and `.alias(...)` only
add new names; they cannot replace built-ins or existing entries. A collision
returns `Error::DuplicateName`. Aliases may reference other aliases, but direct
or indirect cycles return `Error::RecursiveAlias`; empty aliases are rejected.
Nested alias failures keep the outermost alias as `rule` and the actual failed
validation as `reason`.

Runtime alias contents are not visible to the derive macro. A derive alias must
not hide `*_field` or other field-dependent rules; use the explicit derive rule
instead. Schema aliases can contain field-dependent rules because Schema fields
are available when its execution tree is compiled.

## Request context

Pass an `Arc<T>` to `with_context` to get a handle that shares the validator's caches. The application type must implement `Send + Sync + 'static`. This example compares an invoice's tenant with the tenant from the request session.

```rust
use halo::validator::prelude::*;
use std::sync::Arc;

struct Tenant {
    id: i64,
}

struct Owns;
impl Rule for Owns {
    async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
        Ok(field
            .context::<Tenant>()
            .is_some_and(|tenant| field.value().int() == Some(i128::from(tenant.id))))
    }
}

#[derive(Validate)]
struct Invoice {
    #[validate(owns)]
    tenant_id: i64,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let validator = Validator::new().rule("owns", Owns)?;
    let plan = validator.compile::<i64>("owns")?;

    let tenant = Arc::new(Tenant { id: 7 });
    let request = validator.with_context(Arc::clone(&tenant));
    request.validate(&Invoice { tenant_id: 7 }).await?;
    assert!(request.value(&8_i64, "owns").await.unwrap_err().is_failed());
    plan.with_context(tenant).check(&7).await?;
    assert!(validator.context::<Tenant>().is_none());
    Ok(())
}
```

Use `field.context::<Tenant>()` inside rules and `valid.context::<Tenant>()` in struct checks. A handwritten `Validate` implementation can call `validator.context::<Tenant>()`. Each returns `None` for missing data or a type mismatch. Handle that case explicitly.

Keep request-dependent decisions in `check`. Preflight always sees `None`, including calls to `validate_params`. Even on a bound validator, `compile` returns a plan independent of request data. Bind the plan when you run it. Keep only unbound validators and plans in long-lived application state.

## Custom Rules

Custom rules implement the `Rule` trait and are registered directly on
`Validator`.

```rust
use halo::validator::prelude::*;

struct Slug;

impl Rule for Slug {
    async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
        Ok(field
            .value()
            .string()
            .map(|value| {
                value
                    .chars()
                    .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
            })
            .unwrap_or(false))
    }
}

#[derive(Debug, Validate)]
struct Post {
    #[validate(slug)]
    slug: String,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let post = Post {
        slug: "hello-rust".to_owned(),
    };

    Validator::new()
        .rule("slug", Slug)?
        .validate(&post).await?;

    Ok(())
}
```

The default `Rule::signature()` accepts no parameters. Parameterized custom
rules declare a `Signature`; derive, direct value, and Schema validation all
bind against it before `check(...)` runs. Unknown, missing, extra, or
wrong-shaped parameters return `Error::InvalidRuleExpression`.

Rules with semantic parameter constraints override
`validate_params(&Field) -> Result<(), Error>`. Every entry calls it for every
rule, alias branch, and alternative before `omitempty`, `Option::None`, an
alternative success, or an earlier rule can stop execution. It must inspect
`Params`, the declared kind, and field metadata only; it must not depend on the
current data value. `check(...)` remains the only data pass/fail operation.

```rust
struct StartsWith;

impl Rule for StartsWith {
    fn signature(&self) -> Signature {
        Signature::text("prefix")
    }

    fn validate_params(&self, field: &Field<'_>) -> Result<(), Error> {
        let prefix = field.params().text("prefix").expect("Signature binds prefix");
        if prefix.is_empty() {
            return Err(Error::InvalidRuleExpression {
                expression: "starts_with".to_owned(),
                reason: "prefix must not be empty".to_owned(),
            });
        }
        Ok(())
    }

    async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
        let Some(prefix) = field.params().text("prefix") else {
            return Ok(false);
        };
        Ok(field
            .value()
            .string()
            .is_some_and(|value| value.starts_with(prefix)))
    }
}
```

After registration, use `#[validate(starts_with = "post-")]` directly. List
parameters use `#[validate(custom("a", "b"))]`, and named parameters use
`#[validate(custom(min = 1, max = 10))]`; the Rule `Signature` decides which
shape is valid.

`Signature` supports no parameters, text, optional text, lists, fixed named
parameters, and field-condition pairs. Bound `Params` preserve those shapes
and expose them through `text(...)`, `list(...)`, and `pairs(...)`; rules do not
split comma-encoded strings.

Custom single-target cross-field rules use the `*_field` suffix and an explicit
field Signature:

```rust
struct SameField;

impl Rule for SameField {
    fn signature(&self) -> Signature {
        Signature::field("compare")
    }

    async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
        let target = field.params().text("compare").unwrap();
        Ok(field.sibling(target).and_then(Value::string) == field.value().string())
    }
}

#[derive(Validate)]
struct Pair {
    left: String,
    #[validate(same_field = "left")]
    right: String,
}
```

Register it with `.rule("same_field", SameField)?`. Direct value validation
returns `MissingFieldContext`; derive and Schema provide the declared sibling.
For custom logic involving several fields, use a struct-level `check`.

Custom field rules can also use explicit syntax without relying on a `_field`
name suffix:

```rust
#[derive(Validate)]
struct Pair {
    left: String,
    #[validate(field(name = "same", target = "left"))]
    right: String,
}
```

The target parameter defaults to `compare`. For `Signature::field("other")`,
use `#[validate(field(name = "same", param = "other", target = "left"))]`.
The derive macro checks the target path at compile time. It can reference
an unannotated field or a nested path such as `profile.email`.

Rules use the asynchronous `check` entry point and run through
`Validator::value(...)`. The asynchronous execution model is the default for
all validation paths.
