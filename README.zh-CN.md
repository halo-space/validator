# validator

`validator` 是面向 Rust 2024 的数据校验库，基于 derive 宏、类型分派、动态
Schema 校验和可扩展规则注册表实现。项目处于早期开发阶段，不保留旧 API 或旧
配置写法。

[English](README.md)

## 环境要求

- Rust edition: `2024`
- 最低 rustc: `1.97`

## 安装

在 `Cargo.toml` 中用 `halo` 作为依赖名。主包已包含 derive 宏。

```toml
[dependencies]
halo = { package = "halo-validator", version = "0.5" }
tokio = { version = "1", features = ["macros", "rt"] }
```

示例使用 Tokio 启动程序。库本身不依赖 Tokio，已有异步运行时的项目可以直接在异步函数中调用校验方法。

需要可复现构建时，请固定具体版本，并提交 `Cargo.lock`。

校验 Future 支持 `Send`，可以在多线程执行器中运行。被校验的值需要实现 `Sync`，
自定义规则和结构体级检查返回的 Future 需要支持 `Send`。实现使用 Rust 原生 Future，
不依赖异步包装库。

## 快速开始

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

见[启动时预编译](docs/guide.zh-CN.md#启动时预编译)。使用 `compile::<T>()` 复用单值规则，用 `prepare()` 预热已绑定的 Schema。自 0.5.2 起，嵌套子作用域最多 32 层，可通过 `Config::depth` 收紧。

默认收集全部字段错误。使用 `Config::default().fail_fast(true)` 可开启[首个错误即返回](docs/guide.zh-CN.md#首个错误即返回)。

需要按请求读取用户或租户数据时，使用 `validator.with_context(Arc::clone(&tenant))`。多个请求共享规则与缓存。见[请求级上下文](docs/extensions.zh-CN.md#请求级上下文)。

使用 Serde 的 `rename`、`rename_all` 或 `flatten` 时，错误可以直接返回给客户端。用 `namespace()` 读取对外路径，用 `struct_namespace()` 排查 Rust 字段。详见[字段名称和错误路径](docs/errors.zh-CN.md#字段名称和错误路径)。

[枚举校验](docs/guide.zh-CN.md#枚举校验)也使用 `#[derive(Validate)]`，只执行当前变体的规则。选择器写作 `Password.user_name` 或 `Pair[1]`。见[可运行示例](examples/variants.rs)。

## 字符串长度

`length(max = 20)` 默认按 Unicode 标量值计数。从 0.5.36 起，限制 UTF-8 存储大小可用 `unit = "bytes"`，限制昵称等可用 `unit = "graphemes"`。例如 👨‍👩‍👧‍👦 有 7 个标量值、25 个字节，合起来是 1 个扩展字素簇。按字素簇计数时，需在 `halo` 依赖中开启 `features = ["graphemes"]`。详见[字符串长度](docs/usage-manual.zh-CN.md#字符串长度)。

## 命名校验场景和新增规则

通过 `Config::new().scene("login", ["email", "password"])?` 注册场景，将配置交给 `Validator::from`，即可用 `validator.scene(&form, "login").await?` 复用[字段选择](docs/usage-manual.zh-CN.md#命名校验场景)。0.5.36 同时新增 [`uuid7` 和 `duration`](docs/rules.zh-CN.md#uuid-v7-和时长文本)。如果已注册同名扩展，升级前请给扩展改名或关闭相应功能组。

## 从 0.4 迁移

- 将根级类型导入和 `halo::prelude::*` 改为 `use halo::validator::prelude::*;`。
- 结构体级 `check` 回调必须异步返回 `()`，通过 `Valid` 添加错误。自定义规则的 `Rule::check` 仍返回 `Result<bool, Error>`。
- Schema 与原生布尔值的必填语义一致。显式传入的 `false` 通过 `required`，也会触发其他字段的 `required_with`。
- 使用 `Validator::with_schema(config.bind(schema))` 保留已注册的 Provider 和缓存设置。

## 文档

- [使用手册](docs/usage-manual.zh-CN.md)：从安装到结构体、Schema、扩展和国际化的完整接入流程。
- [校验指南](docs/guide.zh-CN.md)：derive、嵌套结构体、集合、选择性校验、
  单值和跨字段规则。
- [扩展能力](docs/extensions.zh-CN.md)：alias、自定义规则和自定义值类型。
- [Schema 校验](docs/schema.zh-CN.md)：YAML/JSON Schema 与 serde 数据。
- [国际化](docs/i18n.zh-CN.md)：内置语言和自定义 locale。
- [规则参考](docs/rules.zh-CN.md)：内置规则族和语义。
- [错误模型](docs/errors.zh-CN.md)：校验失败与配置错误。
- [架构说明](docs/architecture.zh-CN.md)：反射边界和当前限制。
- [开发说明](docs/development.zh-CN.md)：检查、基准和可运行示例。

每份主题文档顶部提供英文版本链接。

## 示例

每个示例都可以独立运行：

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

## 范围

核心库不内置 Web/RPC 框架集成。业务代码选择 locale 和响应格式，再把校验错误
交给 i18n 渲染器或自己的 adapter。
