# 开发说明

[English](development.md)

## 开发命令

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

基准覆盖单值、别名、嵌套结构体、64 项 dive、1,024 项 Schema 对象数组（含普通校验和 unique），以及 32 个任务各校验 32 次的共享缓存场景。每次执行都会检查结果。可用 `cargo bench --bench validation -- --quick` 快速检查。

打包后，消费者脚本使用 Python 3.11 及以上版本，在临时项目中编译并运行中英文文档的完整示例，同时编译独立类型声明。依赖上下文的代码片段不单独运行。

## 示例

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

每个示例都可以独立运行，并且只聚焦一种校验场景。
