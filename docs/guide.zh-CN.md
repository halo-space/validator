# 校验指南

[English](guide.md)

## 基本用法

```rust
use halo::validator::prelude::*;

#[derive(Debug, Validate)]
struct User {
    #[validate(required, length(min = 3, max = 20))]
    name: String,

    #[validate(omitempty, email)]
    email: String,

    #[validate(gte = 0, lte = 130)]
    age: u8,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let user = User {
        name: "alice".to_owned(),
        email: "alice@example.com".to_owned(),
        age: 42,
    };

    Validator::new().validate(&user).await?;
    Ok(())
}
```

## 首个错误即返回

默认收集全部字段错误。开启 `fail_fast(true)` 后，首个确定失败的规则会终止本次校验，跳过后续规则、集合元素、字段和结构体回调。单值、预编译规则、派生结构体和 Schema 都遵循该配置。绑定 Schema 时请用 `Validator::with_schema(config.bind(schema))`。

```rust
use halo::validator::prelude::*;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let validator = Validator::from(Config::default().fail_fast(true));
    let title = validator.compile::<String>("required,length(min=3)")?;
    let error = title.check(&String::new()).await.unwrap_err();
    let fields = error.fields().unwrap();
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].rule(), "required");
    Ok(())
}
```

- `a|b` 会在 `a` 失败后继续尝试 `b`。当前字段的参数预检仍会先执行。Schema 在读取数据前检查整棵规则树。
- 结构体按声明顺序访问，Schema 同层字段按名称排序，集合按迭代顺序访问。`HashMap` 的首个错误可能随迭代顺序改变。
- `partial` 和 `except` 提前返回时不检查剩余选择路径。完整遍历仍会报告未知路径。
- 已经开始的自定义回调会运行到结束。结构体回调上报多个错误时，先按选择范围过滤，再保留第一个匹配的错误。手写 `Validate` 实现内部的提前退出由实现者控制。

## 枚举校验

枚举支持具名、单值、元组和单元变体。普通校验使用 `Validator::new().validate(&value).await`。只对当前变体做参数预检和规则执行，单元变体没有字段规则。完整代码见[枚举示例](../examples/variants.rs)。

| 目标 | Rust 选择器 |
| --- | --- |
| 当前变体全部字段 | `Password` |
| 具名字段 | `Password.user_name` |
| 单值载荷 | `Token[0]` |
| 元组第二项 | `Pair[1]` |
| 集合里的嵌套对象 | `events[2].Profile[0].full_name` |

`partial`、`except` 和 `filter` 继续使用相对 Rust 路径。选中另一变体、未知字段或越界下标时，路径检查返回 `Error::UnknownField`。过滤函数会先收到变体路径，再收到该变体的字段路径。对不存在的 `Option` 内部值，可以按声明检查字段路径。

跨字段规则使用同一变体的字段名，例如 `#[validate(eq_field = "password")]`。枚举作为其他字段时使用 `nested`，集合项使用 `dive(nested)`。枚举自身和单个变体都能添加 `#[validate(check = "check")]`。回调接收整个枚举和 `&mut Valid`，使用当前变体内的相对路径，如 `valid.field("user_name")` 或 `valid.field("[1]")`。字段规则之后先运行变体回调，再运行枚举回调。

### Serde 路径

取 Rust 路径 `Login.Password.user_name`，假设变体改名为 `password`，字段改名为 `userName`。

| Serde 配置 | `namespace()` |
| --- | --- |
| 默认外部标签 | `password.userName` |
| `tag = "type"` | `userName` |
| `tag = "type", content = "data"` | `data.userName` |
| `untagged` | `userName` |

`struct_namespace()` 保留完整 Rust 路径。字段的 `rename` 优先于变体的 `rename_all`，后者优先于枚举的 `rename_all_fields`。枚举级 `rename_all` 只改变体名。校验使用序列化方向的名称。

单值变体的外部路径省略外层 `[0]`。无标签根标量的路径为 `$value`。元组变体保留下标，固定跳过的字段不占用序列化位置。遇到元组字段的 `skip_serializing_if` 时，当前项及后续项的错误保留 Rust 路径，校验不会调用序列化谓词。内部标签不支持多字段元组。

通过 `#[serde(flatten)]` 和 `#[validate(nested)]` 将枚举展开到父对象时，只有当前变体会登记键名。若展开的单值变体包含具名对象或 Map，载荷中的键与父字段或内部标签重名时返回 `Error::InvalidData`。需要校验自定义序列化器实际输出的键时，使用绑定 Schema 的 `check_serde`。

## 选择性校验

derive 模型可以只校验部分字段，不需要复制一套结构体或规则：

```rust
let validator = Validator::new();

validator.partial(&user, ["name", "profile.email"]).await?;
validator.except(&user, ["password_hash"]).await?;
validator.filter(&user, |namespace| {
    matches!(namespace.as_str(), "profile" | "profile.email")
}).await?;
```

selector 使用相对的 Rust struct namespace，不包含根类型名。嵌套字段使用点分路径，
集合元素使用 `items[0].email` 这样的具体 namespace，Map entry 使用错误结果中相同的
带引号 key 形式。选中父字段表示校验完整子树；排除父字段表示跳过完整子树，排除单个
子字段不会影响它的兄弟字段。可以同时排除父子路径，例如
`except(&user, ["profile", "profile.email"])`。被排除的子树不会执行规则或回调，
但仍会检查字段声明、数组下标和 Map 键是否存在。结构体回调上报的错误路径不会声明新字段。

`filter` 使用正向语义：返回 `true` 表示校验这个字段或 entry，返回 `false` 表示跳过
它和它的子节点。需要保留嵌套字段时，回调也必须对它的祖先返回 `true`。同一个
namespace 可能被回调多次，业务逻辑不能依赖调用次数。struct-level error 使用同一套
选择范围过滤。空 `partial` 表示不校验任何字段，空 `except` 等价于完整校验；不支持
通配符路径。每个非空选择路径都必须匹配已声明字段或集合 entry，否则返回
`Error::UnknownField`。选择性校验由 `#[derive(Validate)]` 生成；手写 `Validate` 实现只
支持完整校验。

### 命名校验场景

```rust
let config = Config::new()
    .scene("login", ["email", "password"])?
    .scene("edit", ["name", "profile.email"])?;
let validator = Validator::from(config);
validator.scene(&user, "login").await?;
```

场景给 `partial` 的相对 Rust 路径命名，适用于派生的结构体和枚举。每次调用独立记录命中状态，未知路径和错误顺序与 `partial` 一致。详见[使用手册](usage-manual.zh-CN.md#命名校验场景)。

## 单值校验

如果不需要定义结构体，可以直接校验一个值。

```rust
use halo::validator::prelude::*;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let email = "alice@example.com";

    Validator::new().value(&email, "required,email").await?;
    Validator::new().value(&"192.168.0.0/24", "cidr").await?;
    Validator::new().value(&"1.foo.com", "hostname_rfc1123").await?;
    Validator::new().value(&"550e8400-e29b-41d4-a716-446655440000", "uuid4").await?;
    Validator::new().value(&"01BX5ZZKBKACTAV9WEVGEMMVRZ", "ulid").await?;
    Validator::new().value(&r#"{"ok":true}"#, "json").await?;
    Validator::new().value(&"2026-07-08T12:30:00+08:00", "datetime").await?;
    Ok(())
}
```

单值校验失败时，错误的 namespace 和 field 都是 `$value`。
运行时规则表达式采用严格语法：空规则、空 alternative、括号不平衡、引号未闭合或悬空转义都会返回 `Error::InvalidRuleExpression`。引号内的 `\\` 用来转义下一个字符；参数本身需要一个反斜杠时应写成 `\\\\`。

## 启动时预编译

对反复使用的单值规则，保留 `compile::<T>()` 返回的 `Compiled<T>`。对已绑定的 Schema，调用 `prepare()`，便于在接收请求前发现配置错误。这两步同步检查参数，均不会执行 `Rule::check`。

```rust
use halo::validator::prelude::*;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let schema = Schema::from_json(r#"{"fields":{"qty":{"type":"uint","rules":["min=1"]}}}"#)?;
    let config = Config::default().depth(8);
    let validator = Validator::with_schema(config.bind(schema));

    let qty = validator.compile::<u32>("min=1")?;
    validator.prepare()?;

    qty.check(&3).await?;
    validator.check_map(&serde_json::json!({"qty": 3})).await?;
    Ok(())
}
```

即使缓存关闭或条目被淘汰，编译结果也能继续使用。克隆的对象共享规则组，每次 `check` 都有独立的时间和错误列表。`serde_json::Value` 等动态类型还会按每次输入的实际类型预检参数。

未绑定 Schema 时调用 `prepare()` 会返回 `Error::MissingSchema`。关闭 Schema 缓存后，预编译仅用于检查配置。开启缓存后，`check_map` 和 `check_serde` 共用预编译结果。原有单值和 Schema 校验方法仍支持按需编译。

## 嵌套结构体

嵌套校验必须显式声明。只有写了 `nested`，子结构体才会执行自己的 `Validate` 实现。

```rust
use halo::validator::prelude::*;

#[derive(Debug, Validate)]
struct Profile {
    #[validate(required)]
    display_name: String,
}

#[derive(Debug, Validate)]
struct User {
    #[validate(nested)]
    profile: Profile,
}
```

对于 `Option<T>`，`None` 会跳过嵌套校验。如果这个可选子结构体必须存在，可以写 `required, nested`。

`partial` 和 `except` 在 `profile` 缺失时仍能识别已声明的 `profile.email`。拼错子字段会返回 `Error::UnknownField`。集合下标必须在数据中存在。递归树可以给 `Vec<Node>` 标注 `#[validate(dive(nested))]`，校验返回的 Future 仍满足 `Send`。

`required` 表示值已经提供。布尔字段的 `false` 也是一个已提供的值，因此
`#[validate(required)] enabled: bool` 在 `enabled == false` 时会通过；如果需要检查
布尔字段是否为默认值，应使用 `isdefault`。

根节点为第 0 层。每进入一个嵌套结构体或 Schema 子对象增加一层，集合中的对象也只增加一层。兄弟节点互不影响。`Config::depth(8)` 允许进入 8 层，默认值和硬上限均为 32，设置为 0 只允许根作用域。结构体校验遇到超限子节点返回 `Error::InvalidData`，缺失或未选中的子节点不占层数。Schema 会在编译时检查所有声明的子作用域，包括空的 `fields`，超限返回 `Error::InvalidSchema`。

结构体深度错误会给出从根字段开始的完整路径，例如 `groups["east"].children[0].children[1]`。Schema 在读取数据前检查深度，报告声明路径，例如 `groups.children`，不包含运行时下标。

## 集合 Dive

当规则需要应用到集合里的每个元素时，可以使用 `dive(...)`。

```rust
use halo::validator::prelude::*;

#[derive(Debug, Validate)]
struct Form {
    #[validate(required, gt = 0, unique, dive(required))]
    tags: Vec<String>,
}
```

元素错误会带上集合索引，比如 `Form.tags[1]`。当前 `dive(...)` 支持 Vec、数组、切片引用和 map key/value 校验。元素规则会在遍历前根据声明的 `Value` 类型完成参数预检，因此空集合也不能隐藏错误的规则配置。

```rust
use std::collections::HashMap;
use halo::validator::prelude::*;

#[derive(Debug, Validate)]
struct Labels {
    #[validate(unique, dive(keys(max = 10), values(required)))]
    labels: HashMap<String, String>,
}
```

Map entry 错误会带上 key，比如 `Labels.labels["source"]`。
对于 Map，`unique` 校验的是 values 是否重复，因为 keys 天然唯一。
浮点去重遵循 equality 语义：多个 NaN 互不重复，`0.0` 与 `-0.0` 重复。已知的标量 Kind 会在参数预检阶段被拒绝，因此 `omitempty` 不能隐藏错误的 `unique` 配置。

结构体集合可以按元素的一个或多个相对字段去重：

```rust
use halo::validator::prelude::*;

#[derive(Debug)]
struct Profile {
    email: String,
}

#[derive(Debug)]
struct Member {
    tenant_id: u64,
    profile: Profile,
}

#[derive(Debug, Validate)]
struct Team {
    #[validate(unique = ["tenant_id", "profile.email"])]
    members: Vec<Member>,
}
```

`unique = "email"` 仍然是 `unique = ["email"]` 的单字段简写。错误参数统一为 `fields = ["email"]` 或声明的复合字段列表。路径相对于集合元素解析，只有末端字段需要实现 `Value`。重复错误位于 `Team.members`。Map 投影、`dive(...)` 内投影和原生 `Validator::value(&members, "unique=email")` 没有元素字段上下文；单值入口会返回 `MissingFieldContext`。

原生集合通过 `Value` 参与 `dive(...)` 外层的通用规则。字符串、数字等内置标量已经实现了 `Value`；自定义元素类型的集合如果要使用无参数 `unique` 等需要读取元素本身的规则，需要先为元素实现 `Value`：

```rust
use halo::validator::prelude::*;

#[derive(Debug)]
struct Item {
    id: u64,
}

impl Value for Item {
    fn kind(&self) -> Kind {
        Kind::Uint(UintKind::U64)
    }

    fn declared_kind() -> Option<Kind> {
        Some(Kind::Uint(UintKind::U64))
    }

    fn required(&self) -> bool {
        self.id != 0
    }

    fn uint(&self) -> Option<u128> {
        Some(u128::from(self.id))
    }
}

#[derive(Debug, Validate)]
struct Basket {
    #[validate(required, min = 1, unique)]
    items: Vec<Item>,
}
```

`dive(nested)` 与外层 `required`、`omitempty`、`min`、`max`、`length`、`range` 组合时可以直接读取容器长度，元素只需派生 `Validate`。对于 `Option<Detail>`，`required_if` 在条件满足时要求提供子对象。条件不满足时，已提供的子对象仍会执行 `nested`。如需在条件不满足时跳过子对象，请用 `skip_unless`。

```rust
#[derive(Validate)]
struct Detail {
    #[validate(required)]
    title: String,
}

#[derive(Validate)]
struct Order {
    enabled: bool,
    #[validate(required_if(enabled = true), nested)]
    detail: Option<Detail>,
    #[validate(min = 1, dive(nested))]
    items: Vec<Detail>,
}
```

对于 JSON 这类类型确实由运行时数据决定的值，`Value::declared_kind()` 默认返回 `None`。静态自定义类型如果会放在 `Option` 或 `dive(...)` 中，应返回自己的声明类型；这样即使当前值是 `None` 或集合为空，参数预检仍然能按正确类型执行。

## 跨字段校验

当一个字段需要和同级字段或向下嵌套字段比较时，使用 `*_field` 规则。

选中规则引用的 JSON 数字超出支持范围时，返回 `Error::InvalidData`。例如 `reason` 声明了 `required_without("amount")`，即使只执行 `partial(&invoice, ["reason"])`，也会检查 `amount` 的数值范围。无关字段不受影响。

```rust
use halo::validator::prelude::*;

#[derive(Debug, Validate)]
struct Signup {
    password: String,

    #[validate(eq_field = "password")]
    confirm_password: String,
}

#[derive(Debug, Validate)]
struct Event {
    start_at: i64,

    #[validate(gt_field = "start_at")]
    end_at: i64,
}

#[derive(Debug)]
struct Contact {
    email: String,
}

#[derive(Debug)]
struct Profile {
    contact: Contact,
}

#[derive(Debug, Validate)]
struct Account {
    profile: Option<Profile>,

    #[validate(eq_field = "profile.contact.email")]
    email: String,
}
```

当前支持 `eq_field`、`ne_field`、`gt_field`、`gte_field`、`lt_field`、`lte_field`。单段目标仍然表示同级 sibling；点分目标相对当前属性所在结构体向下解析。路径中的每个 `Option<T>` 都会自动借用；任一目标段为 `None` 时都视为目标缺失，包括 `ne_field` 在内的比较规则都会失败。当前字段是 `Option::None` 时仍会跳过非 `required` 的跨字段规则。

只有终点字段需要实现 `Value`，中间结构体不需要实现 `Value` 或 `Validate`。读取路径不会触发嵌套校验；只有显式 `#[validate(nested)]` 才会校验嵌套结构体自身。路径只接受规范的点分 Rust 字段名，不支持父级/root、数组索引、Map key 或通配符。raw 字段 `r#type` 写成 `"type"`。

Equality 与 ordering 分开处理：字符串 equality 比较内容，字符串 ordering 按 Unicode 字符数量比较；集合按元素数量比较，数字和 `SystemTime` 按各自类型族比较，bool 只支持 `eq_field` / `ne_field`。浮点 NaN 不相等也不可排序。

条件字段规则仍然只使用同级字段：

```rust
#[derive(Debug, Validate)]
struct Post {
    status: String,
    email: String,
    phone: String,

    #[validate(required_if(status = "published"))]
    published_at: Option<String>,

    #[validate(required_unless(status = "draft"))]
    title: String,

    #[validate(skip_unless(status = "published"))]
    reviewer: String,

    #[validate(required_with("email", "phone"))]
    contact_name: String,

    #[validate(required_with_all("email", "phone"))]
    all_contact_name: String,

    #[validate(required_without("email", "phone"))]
    fallback_contact: String,

    #[validate(required_without_all("email", "phone"))]
    all_fallback_contact: String,

    #[validate(excluded_if(status = "archived"))]
    archive_note: String,
}
```

当前支持 `required_if`、`required_unless`、`skip_unless`、`required_with`、`required_with_all`、`required_without`、`required_without_all`、`excluded_if`、`excluded_unless`、`excluded_with`、`excluded_with_all`、`excluded_without`、`excluded_without_all`，用于 derive 和 Schema 校验。`*_if` / `*_unless` 会按字段类型比较同级字段值；`*_with` / `*_without` 会判断同级字段是否存在且非空。带 `_all` 的变体要求所有引用字段都满足条件；不带 `_all` 的字段列表变体只要任一引用字段满足条件就会触发。`excluded_*` 规则在条件触发时要求当前字段为空。

`skip_unless` 在所有条件都匹配时要求当前字段有值，并继续执行后续规则。任一条件不匹配时，跳过该字段剩余规则、集合项和嵌套字段。已有错误会保留，未触发快速失败时仍会校验同级字段。若只想让必填检查受条件控制，请使用 `required_if`。

当 `*_if` 或 `*_unless` 需要匹配缺失字段或 `Option::None` 时，使用带引号的字符串 `"null"`；有明确数值类型的字段也使用同一哨兵。

条件中的 `"null"` 也匹配 JSON 空值。实际内容为 `null` 的字符串属于已提供的值，无法触发这个条件。`f32` 条件按 `f32` 精度比较。即使可选字段缺失，仍会按声明类型检查条件参数。

## SystemTime 校验

原生时间校验只支持 Rust 标准库的 `std::time::SystemTime`，也就是 Rust 里最接近 Go `time.Time` 使用场景的标准时间点类型。

```rust
use std::time::{Duration, SystemTime};
use halo::validator::prelude::*;

#[derive(Debug, Validate)]
struct Event {
    #[validate(lte)]
    created_at: SystemTime,

    #[validate(gt)]
    expires_at: SystemTime,

    #[validate(gt_field = "created_at")]
    updated_at: SystemTime,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let now = SystemTime::now();
    let event = Event {
        created_at: now.checked_sub(Duration::from_secs(60)).unwrap(),
        expires_at: now + Duration::from_secs(60),
        updated_at: now + Duration::from_secs(1),
    };

    Validator::new().validate(&event).await?;
    Validator::new().value(&event.created_at, "lte").await?;
    Ok(())
}
```

对于 `SystemTime`，无参数的 `lt`、`lte`、`gt`、`gte` 会和本次校验开始时捕获的同一个 `now` 比较。`#[validate(gt = "2026-07-08T00:00:00Z")]` 这种字面量参数会作为配置错误返回，因为 `SystemTime` 本身没有统一内置字符串格式。`eq` / `ne` 不和当前时间比较；时间相等性请使用 `eq_field` / `ne_field`。

`datetime` 仍然只是字符串格式校验。动态 Schema 不支持原生 `type: time`；如果要校验时间字符串，用 `type: string` 加 `datetime`。

## 结构体级校验

当校验条件属于内置规则表达不了的业务逻辑时，可以使用结构体级 check 函数。

结构体级回调必须是返回 `()` 的异步函数。请通过 `Valid` 写入字段错误。返回 `bool` 或 `Result` 会导致编译失败。

```rust
use halo::validator::prelude::*;

#[derive(Debug, Validate)]
#[validate(check = "validate_draft")]
struct Draft {
    name: String,
    title: String,
}

async fn validate_draft(draft: &Draft, valid: &mut halo::validator::valid::Valid<'_>) {
    if draft.name.is_empty() && draft.title.is_empty() {
        valid
            .field("name")
            .rule("required_without")
            .param("field", "title")
            .push();
        valid
            .field("title")
            .rule("required_without")
            .param("field", "name")
            .push();
    }
}
```

`Valid::field` 接受直接字段或相对嵌套路径。路径根字段必须由当前结构体声明，否则校验返回 `Error::UnknownField`。
