# Release Checklist

本文记录 crates.io 发布前的检查清单。

## 当前结论

- `halo-validator` 和 `halo-validator-derive` 均允许发布到 crates.io。
- 两个包保持版本一致。
- package name 使用 `halo-validator` 和 `halo-validator-derive`，Rust 导入名保持 `halo`。
- 两个包均包含 `LICENSE-MIT` / `LICENSE-APACHE`。

## 版本策略

当前沿用 `0.5.x` 系列。修复、性能优化和保持现有用法的增量功能按补丁版本逐次发布。每次发布前检查公共 API、规则语义、默认行为和最低 Rust 版本。若现有用户需要改动代码或配置，先整理迁移影响，再单独评估是否升级次版本。

主包和 derive 包使用同一版本号。主包精确依赖对应版本的 derive，避免生成代码和运行时接口错配。

## crates.io 用法

```toml
[dependencies]
halo = { package = "halo-validator", version = "0.5" }
tokio = { version = "1", features = ["macros", "rt"] }
```

业务项目需要可复现构建时，应固定具体版本并提交 `Cargo.lock`。

## 发布前检查

在仓库根目录使用稳定版 Rust 和 Python 3.11 或以上版本执行以下命令。

```sh
cargo fetch --locked
cargo fmt --all -- --check
cargo clippy --workspace --locked --all-targets --all-features -- -D warnings
cargo test --workspace --locked --all-targets
cargo test --workspace --locked --all-targets --no-default-features
cargo test --workspace --locked --all-targets --no-default-features --features format
cargo test --workspace --locked --all-targets --no-default-features --features network
cargo test --workspace --locked --all-targets --no-default-features --features graphemes
cargo test --workspace --locked --all-targets --all-features
cargo test --workspace --locked --all-features --doc
RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --no-deps --all-features
cargo +1.97.0 check --locked --workspace --all-targets --all-features
git diff --check
cargo package --locked --workspace
python3 .github/scripts/consumer.py
```

Cargo 在工作区打包时使用临时注册表，能够在发布前验证主包对同版本 derive 包的依赖。开发阶段可在打包时加 `--allow-dirty`。消费者脚本检查两个解包目录中的许可证和源码，通过独立 Cargo 项目验证文档示例。

## 发布顺序

1. 确认发布提交的 CI 通过，两个包的版本一致，主包精确依赖该版本的 derive。
2. 执行 `cargo publish --locked -p halo-validator-derive`。
3. 等待新版本进入 crates.io 索引，执行 `cargo publish --locked -p halo-validator --dry-run`。
4. 验证成功后执行 `cargo publish --locked -p halo-validator`，并通过独立项目确认 crates.io 安装和校验行为。
