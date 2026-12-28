# 错误模型

[English](errors.md)

## 错误结果

`FieldError::code()` 返回稳定的机器可读规则代码，适合 Web、RPC 和日志
适配器使用；`rule()` 继续保留展示用的 Alias 规则名。

所有公开校验入口都返回 `Error`。校验失败使用 `Error::Failed(Vec<FieldError>)`；未知规则、重复名称、错误参数、缺少字段上下文、递归 Alias、Schema 或数据转换错误使用对应的配置错误变体。参数配置预检始终先于数据相关短路，因此字段缺失、为空或被跳过时，错误参数仍会直接返回。

开启 `fail_fast(true)` 时，校验器返回包含首个选中错误的 `Error::Failed`。尚未访问的字段不会再执行参数预检，详见[首个错误即返回](guide.zh-CN.md#首个错误即返回)。

| 变体 | 含义 |
| --- | --- |
| `Failed` | 一个或多个字段校验失败。 |
| `UnknownRule` | 运行时表达式或 alias 引用了未注册规则。 |
| `UnknownField` | selector 或结构体级错误引用了未声明的根字段。 |
| `InvalidRuleExpression` | 规则语法、参数形状或参数语义错误。 |
| `InvalidRuleName`, `InvalidAliasName` | 注册名称包含不支持的字符。 |
| `DuplicateName` | 规则名、别名与保留名称冲突，或同一配置中场景名重复。 |
| `MissingFieldContext` | 单值入口使用了依赖字段上下文的规则。 |
| `RecursiveAlias` | alias 展开出现循环。 |
| `MissingSchema` | 未配置 Schema 就调用了 Schema 校验入口。 |
| `InvalidSchema` | Schema 无效、场景配置无效或请求的场景未注册。 |
| `InvalidData` | 序列化或 locale 资源解析失败。 |

```rust
let error = Validator::new().validate(&value).await.unwrap_err();

for field in error.fields().unwrap_or_default() {
    println!(
        "{} failed {}",
        field.namespace().as_str(),
        field.rule()
    );
}
```

每个 `FieldError` 暴露：

- `namespace`
- `struct_namespace`
- `field`
- `struct_field`
- `kind`
- `rule`
- `reason`
- `params`

## 字段名称和错误路径

假设 `User.profile` 声明了 `#[validate(nested)]`，子结构体通过 `#[serde(rename_all = "camelCase")]` 将 `user_name` 序列化为 `userName`。

| 方法 | 普通嵌套 | `profile` 使用 `#[serde(flatten)]` |
| --- | --- | --- |
| `field()` | `userName` | `userName` |
| `struct_field()` | `user_name` | `user_name` |
| `namespace()` | `profile.userName` | `userName` |
| `struct_namespace()` | `User.profile.user_name` | `User.profile.user_name` |

- 字段级 `rename` 优先于容器的 `rename_all`。两者都读取 `serialize` 方向，忽略 `deserialize` 和 `alias`。仅写 `#[derive(Validate)]` 也可使用这些属性。
- 路径经过声明序列化改名或展开的结构体时，外部路径省略根类型。其他路径保留原来的 Rust 形式。数组下标和普通 Map 键保持原位置。空名称和含点号、方括号等分隔符的名称使用 JSON 引号，例如 `["a.b"]`。
- `partial`、`except`、`filter`、跨字段引用、`valid.field(...)` 和错误参数仍使用 Rust 名。返回给客户端的路径可从 `FieldError` 读取。自定义规则中的 `Field` 也能分别读取两套名称。
- `skip` 和 `skip_serializing` 跳过名称登记，字段上的校验仍会执行。此类字段和展开容器本身的错误保留 Rust 路径。

自定义规则和最终错误都能读到完整的 Rust 路径，例如 `Order.places[1].line`。使用 `dive(keys(nested), values(nested))` 时，键和值分别使用自身的 Serde 名称。如果父级回调手动上报一条穿过该 Map 的路径，选择器本身无法区分键和值，后续字段保留 Rust 名称。

### 展开字段和重名

对展开的结构体同时使用 `#[serde(flatten)]` 和 `#[validate(nested)]`。同一层的序列化名称必须唯一，直接重名会标出两个字段，已声明的嵌套结构体展开后重名会触发编译错误。`Option` 或 `skip_serializing_if` 的字段依然保留静态名称。

展开带 `#[serde(tag = "kind")]` 的结构体时，标签键也参与判重。枚举同时声明 `tag` 和 `content` 时，单元变体只占用标签键，`Empty {}` 和 `Tuple()` 还会占用内容键。如果这些键与父字段冲突，校验返回 `Error::InvalidData`。

展开的 `BTreeMap` 和 `HashMap` 会用键的 `Display` 文本检查冲突。进入结构体后先检查这些键，即使只选择其中部分字段。重复键返回 `Error::InvalidData`。该检查需要遍历展开的 Map，普通 Map 仍可按选择器查找。

未声明 `nested` 的不透明对象、未提供 `Display` 的键和自定义序列化代码可能生成额外的键。需要按实际输出检查时，使用绑定 Schema 的 `check_serde`。
