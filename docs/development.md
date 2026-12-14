# Development

[中文](development.zh-CN.md)

## Development

```sh
cargo fetch --locked
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --no-deps --all-features
cargo test --locked --workspace --all-targets --all-features
cargo bench --locked --bench validation
cargo package --locked --workspace --allow-dirty
python3 .github/scripts/consumer.py
```

The benchmarks cover single values, aliases, nested structs, a 64-item dive, 1,024-object schemas with and without uniqueness checks, and 32 tasks sharing a validator for 32 calls each. Every run checks the result. For a short run use `cargo bench --bench validation -- --quick`.

After packaging, the consumer script uses Python 3.11 or later to compile and run complete English and Chinese examples and compile standalone type declarations in a temporary crate. Fragments that depend on application context are excluded.

## Examples

```sh
cargo run --example basic
cargo run --example value
cargo run --example collections
cargo run --example selective
cargo run --example custom_rule
cargo run --example custom_value
cargo run --example struct_check
cargo run --example schema
cargo run --example i18n
```

Each example is self-contained and focuses on one validation workflow.
