# validator

`validator` is a Rust 2024 validation library built around derive macros,
typed value dispatch, dynamic Schema validation, and an extensible rule
registry. It is an early-stage project and does not preserve legacy APIs or
configuration spellings.

[中文文档](README.zh-CN.md)

## Requirements

- Rust edition: `2024`
- Minimum supported rustc: `1.97`

## Install

Add `halo-validator` to `Cargo.toml` under the name `halo`. The derive macro is included.

```toml
[dependencies]
halo = { package = "halo-validator", version = "0.5" }
tokio = { version = "1", features = ["macros", "rt"] }
```

The example uses Tokio to run the application. The library has no Tokio dependency. In an existing async application, use its runtime.

Pin an exact version and commit `Cargo.lock` when reproducible builds matter.

Validation futures are `Send` and can run on a multithreaded executor. Values
being validated must be `Sync`; custom rule and struct-level check futures must
also be `Send`. The library uses Rust's native futures without async wrapper
dependencies.

## Quick Start

```rust
use halo::validator::prelude::*;

#[derive(Debug, Validate)]
struct User {
    #[validate(required, length(min = 3, max = 20))]
    name: String,

    #[validate(omitempty, email)]
    email: String,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    Validator::new().validate(&User {
        name: "alice".to_owned(),
        email: "alice@example.com".to_owned(),
    }).await?;
    Ok(())
}
```

See [startup preparation](docs/guide.md#preparing-rules-at-startup) to
reuse typed expressions with `compile::<T>()` and warm a bound schema with
`prepare()`. Version 0.5.2 limits nested child scopes to 32 by default.
Use `Config::depth` to lower the limit.

Use `Config::default().fail_fast(true)` to [stop at the first error](docs/guide.md#stopping-at-the-first-error).
The default still collects all field errors.

Use `validator.with_context(Arc::clone(&tenant))` for checks that need request data. Requests share rules and caches. See [Request context](docs/extensions.md#request-context).

For structs using Serde `rename`, `rename_all` or `flatten`, read the client path with `namespace()` and the Rust path with `struct_namespace()`. See [Field names and error paths](docs/errors.md#field-names-and-error-paths).

Derive `Validate` on an [enum](docs/guide.md#enums) to validate the active variant. Use Rust selectors such as `Password.user_name` or `Pair[1]`. See the [runnable example](examples/variants.rs).

## String length

`length(max = 20)` counts Unicode scalar values. Since 0.5.36 you can
specify `unit = "bytes"` for UTF-8 storage limits or `unit = "graphemes"`
for extended grapheme clusters. For example, 👨‍👩‍👧‍👦 counts as 7 scalars,
25 bytes and 1 cluster. Enable `features = ["graphemes"]` on `halo` to
use the last option. See the [length rules](docs/rules.md#string-length).

## Named selections and new rules

Register `Config::new().scene("login", ["email", "password"])?` and pass
the configuration to `Validator::from`. Call `validator.scene(&form, "login").await?`
to reuse the same [field selection](docs/guide.md#named-selections).
Version 0.5.36 also adds [`uuid7` and `duration`](docs/rules.md#uuid-v7-and-duration).
If you registered either name yourself, rename the extension or disable the
corresponding feature before upgrading.

## Migrating from 0.4

- Replace crate-root type imports and `halo::prelude::*` with `use halo::validator::prelude::*;`.
- Async struct-level checks must return `()` and report errors through `Valid`. Custom `Rule::check` implementations still return `Result<bool, Error>`.
- Schema booleans now follow native presence semantics. An explicit `false` satisfies `required` and triggers `required_with` on dependent fields.
- Use `Validator::with_schema(config.bind(schema))` to retain registered providers and cache settings.

## Documentation

- [Validation guide](docs/guide.md): derive, nested structs, collections,
  selective validation, direct values, and cross-field rules.
- [Extensions](docs/extensions.md): aliases, custom rules, and custom values.
- [Schema validation](docs/schema.md): YAML/JSON schemas and serde data.
- [Internationalization](docs/i18n.md): built-in and custom locales.
- [Rule reference](docs/rules.md): built-in rule families and semantics.
- [Error model](docs/errors.md): validation failures and configuration errors.
- [Architecture](docs/architecture.md): reflection boundary and current limits.
- [Development](docs/development.md): checks, benchmarks, and runnable examples.

中文版本在每份主题文档顶部提供对应链接。

## Examples

Each example is self-contained:

```sh
cargo run --example basic
cargo run --example value
cargo run --example collections
cargo run --example selective
cargo run --example custom_rule
cargo run --example custom_value
cargo run --example struct_check
cargo run --example context
cargo run --example variants
cargo run --example schema
cargo run --example i18n
```

## Scope

The core crate does not bundle Web/RPC framework integrations. Applications
choose the locale and response format, then pass validation errors to the
i18n renderer or their own adapter.
