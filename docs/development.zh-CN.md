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
cargo bench --locked --bench concurrency
cargo bench --locked --bench workload
cargo bench --locked --bench text --features graphemes
cargo package --locked --workspace --allow-dirty
python3 .github/scripts/consumer.py
```

基准覆盖单值、别名、嵌套结构体、64 项 dive、1,024 项 Schema 对象数组（含普通校验和 unique），以及 32 个任务各校验 32 次的共享缓存场景。每次执行都会检查结果。可用 `cargo bench --bench validation -- --quick` 快速检查。

`concurrency` 使用 1、8、32、64 个系统线程共享一个 Validator，每个线程运行独立的 Tokio 单线程运行时。预热完成后记录吞吐量（次/秒）和单次调用的 P50、P99 耗时（纳秒）。四个场景分别为单条热点规则、64 条规则轮换、两个 derive 规则，以及 6 层展开成 64 次检查的别名。比较版本时应使用同一台机器、相同依赖和相同基准程序，交替运行多轮并取中位数。线程创建和预热不计入耗时。

单线程轮换测试依次执行 512 条规则，分别设置缓存容量为 256 和 512。程序核对预期命中次数，报告 5 组平均耗时的中位数，单位为纳秒/次。

`workload` 测量嵌套导入数据在 `validate`、`check_map` 和 `check_serde` 下的耗时，覆盖全部通过、收集全部错误、首错返回，并提供普通数组与字段去重对照。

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
