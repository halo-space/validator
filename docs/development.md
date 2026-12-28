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
cargo bench --locked --bench concurrency
cargo bench --locked --bench workload
cargo bench --locked --bench text --features graphemes
cargo package --locked --workspace --allow-dirty
python3 .github/scripts/consumer.py
```

The benchmarks cover single values, aliases, nested structs, a 64-item dive, 1,024-object schemas with and without uniqueness checks, and 32 tasks sharing a validator for 32 calls each. Every run checks the result. For a short run use `cargo bench --bench validation -- --quick`.

The `concurrency` benchmark shares one validator across 1, 8, 32 and 64 OS
threads. Each thread runs a current-thread Tokio runtime. It reports calls
per second and individual p50 and p99 latency in nanoseconds after warmup.
Cases cover one hot key, 64 rotating keys, two derive rules, and six alias
levels expanding to 64 checks. Thread startup and warmup are excluded.
The single-thread rotation case cycles through 512 rules with cache capacities
of 256 and 512. It reports the median of five batch means in nanoseconds per
call and verifies the expected hit count.
Compare medians from alternating runs on the same host with identical
dependencies and benchmark code.

The `workload` benchmark measures nested imports through `validate`, `check_map` and `check_serde` with valid input, all errors and fail-fast validation. It includes flat and projected array controls.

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
