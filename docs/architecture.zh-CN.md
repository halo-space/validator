# 架构说明

[English](architecture.md)

## 设计说明：反射

项目目前处于初始开发阶段，不保留旧 API 或旧配置写法。类型名、规则名或 API 边界设计错误时，直接替换实现，不增加兼容 alias、deprecated wrapper 或回退解析。出现需要兼容补丁的提议时，优先重新检查底层架构，而不是把兼容分支叠加到现有设计上。

Go 版 validator 可以直接依赖语言级运行时反射来读取结构体字段、字段类型和值。Rust 当前没有等价的内置结构体反射能力。生态里的反射库通常也要求用户额外 `derive` 一个反射 trait，库才能在运行时读取字段信息。

因此，`validator` 当前把用户 API 收敛在 `#[derive(Validate)]` 上，由 derive 宏生成校验引擎需要的轻量字段元数据和访问代码。这样用户不需要再额外写一个反射 derive，同时规则执行、`Value` 类型分派、错误结果和 i18n 仍然保持在同一套核心模型里。
生成的访问代码是按需的：只有校验属性实际引用的直接字段和完整嵌套目标才会进入访问层。

这一层是内部实现细节。后续如果 Rust 本身提供成熟反射能力，或者某个反射库可以足够干净地隐藏在 `validator` 内部，我们可以把字段访问层替换成反射实现，而不改变外部的校验 DSL。

替换边界必须保持很窄：未来的 Rust 反射或 `facet` 后端只能替换 validator 如何发现字段、读取字段值，不能替换公开的 `#[validate(...)]` DSL、规则注册表、`Value` / `Kind` 语义、`Error` / `FieldError` 错误模型、Schema 规则语义和 i18n 渲染。也就是说，反射只是一种字段访问后端，不是另一套校验引擎。


## 配置与扩展边界

`Validator` 负责执行校验和维护运行时缓存，`Config` 负责规则、Alias
以及 Provider 配置。可复用的规则集合实现 `Provider`，定义在
`rule/provider.rs`，不使用 `RuleProvider` 或 `ValidatorConfig` 这类重复命名。

```rust
use halo::validator::prelude::*;

let config = Config::default()
    .provider(MyProvider)?
    .alias("username", "required,length(min=3)")?;
let validator = Validator::from(config);
```

绑定 Schema 时，使用 `Validator::with_schema(config.bind(schema))` 复用配置中的规则、Provider 和缓存设置。直接传入 Schema 会使用默认配置。

缓存容量通过 `Config::cache(capacity)` 配置，执行器内部的表达式、规则组、
Spec 和 Schema 缓存使用同一容量策略。

`Config::expression_cache(...)`、`compiled_cache(...)`、`spec_cache(...)` 和
`schema_cache(...)` 可以分别调整容量。`Validator::stats()` 提供命中和未命中
快照。内置格式规则和网络规则分别由 `format`、`network` feature 控制，默认
开启；精简构建可以使用 `--no-default-features`。

单个 Validator 只绑定一个 Schema。缓存容量为 0 时每次重新编译，大于 0 时复用首次成功编译的树。表达式、规则组、Spec 和正则缓存按最近使用顺序淘汰。

编译后的表达式和 derive 规则各有一张线程本地查找表。首次命中共享缓存时分配 128 个槽位。连续探测 8 个槽位仍找不到可复用的位置时，查找表按需翻倍，最多 1,024 个槽位。扩容只清空当前线程的弱引用，后续访问时重新填充。命中时仍会核对缓存实例、完整键和淘汰状态。相同规则在不同 Validator 中独立绑定。容量为 0 时跳过查找与存储。

各线程共享同一份规则和 LRU 顺序。新条目按访问序号入队，未被再次访问的条目可以从队首直接淘汰。淘汰时比较队首和最小堆堆顶，遇到命中后序号已变化的条目，按最新序号放入堆中重新比较。每个条目只有一份排序记录。已返回的 `Compiled` 在淘汰后仍可使用。

每条记录最多按需分配 32 个读取句柄，分散并发引用计数更新。每个 Validator 按需分配最多 16 组统计计数器。线程只更新其中一组，`stats()` 汇总所有已分配的计数器。线程退出后统计仍然保留。

启用 Schema 缓存后，并发请求共享首次成功编译的结果。编译失败后允许重试。进入异步规则执行前已释放编译锁。

derive 在执行前准备规则。`dive` 直接作用于元素的规则在循环外准备一次。对 1,024 个字符串执行两条规则，只查询两次 Spec 缓存。derive 生成的规则名称和参数字面量只初始化一次。规则绑定和参数预检仍使用当前 Validator 和当前实例，配置不同的 Validator 可以安全地校验同一类型。数值比较按类型复用已解析的边界值，错误信息保留原始参数。字段路径按需生成。

普通别名在编译阶段展开，重复引用共享绑定后的规则。候选分支内的别名保留独立的错误收集范围。只有全部由已知的纯类型预检规则组成的规则组才会复用首次成功预检的声明类型。其他类型、动态值和扩展规则仍按原有时机预检。

每个编译规则组最多展开 32 层别名、4,096 个检查项。别名引用、重复引用和候选分支都计入上限。复用子规则组会保留执行顺序和重复错误。超限返回 `Error::InvalidRuleExpression`。

新的扩展应放入所属领域模块。derive 宏只生成字段访问和执行调用，规则
实现、参数签名、错误模型和 Schema 执行继续由核心层统一负责。

这些是当前 API 有意保留的边界：

- 参数化 `unique` 支持 Vec、数组、切片引用和 Schema object arrays 的单字段、复合字段及嵌套元素路径；不支持 Map、原生 direct value，也不能写在 `dive(...)` 内。
- 嵌套字段目标只支持相对当前结构体向下解析；不支持父级/root、集合索引、Map key，也不支持条件规则路径。
- derive 代码必须显式写出元素字段路径，运行时 alias 无法生成 Rust 字段访问；Schema 在运行时已有字段定义，因此 Schema alias 可以包含参数化 unique 表达式。
- 原生集合使用 `dive(...)` 之外的通用规则时，元素或 Map value 类型必须实现 `Value`；纯 `dive(nested)` 只要求元素实现 `Validate`。
- 原生时间校验只支持 `std::time::SystemTime`；不内置 `Duration`、`chrono`、`time` crate 值。
- 暂不内置 `country_code` 以及相关国家代码 alias。
- 不内置 Web/RPC 框架集成；业务或外部 adapter 决定 locale 和响应格式。
- 不要求用户使用 Rust 运行时反射。字段访问由 `#[derive(Validate)]` 生成，并保持在公开校验 DSL 背后。

## 集合路径

每个集合循环复用自己的路径缓冲区。Map 键按 JSON 字符串规则转义。规则在异步调用期间借用当前路径，错误对象保留独立的路径。嵌套集合按循环分配递归 Future，逐项等待校验完成。Schema 数组复用路径前缀和单行字段缓冲区。只有需要同时借用多行数据的规则（如 `unique(id)`）才会保存所有对象的字段，后续逐行校验复用这些字段。并发调用之间不会共享可变的路径数据。
