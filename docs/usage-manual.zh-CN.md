# validator 使用手册

这份手册面向第一次接入 `validator` 的 Rust 项目，覆盖安装、常用校验方式、错误处理、Schema、扩展和国际化。

## 1. 安装

本手册适用于 `halo-validator 0.5`。主包会自动引入对应版本的 derive 宏。

```toml
[dependencies]
halo = { package = "halo-validator", version = "0.5" }
tokio = { version = "1", features = ["macros", "rt"] }
serde_json = "1"
```

示例使用 Tokio 启动程序。库本身不依赖 Tokio，已有异步运行时的项目可以直接在异步函数中调用校验方法。

也可以固定精确版本：

```toml
halo = { package = "halo-validator", version = "=0.5.36" }
```

要求 Rust edition 2024，最低 rustc 版本为 1.97。

## 2. 结构体校验

使用 `#[derive(Validate)]` 生成校验实现：

```rust
use halo::validator::prelude::*;

#[derive(Debug, Validate)]
struct User {
    #[validate(required, length(min = 3, max = 20))]
    name: String,

    #[validate(omitempty, email)]
    email: String,

    #[validate(gte = 0, lte = 150)]
    age: u8,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let user = User {
        name: "alice".to_owned(),
        email: "alice@example.com".to_owned(),
        age: 30,
    };

    Validator::new().validate(&user).await?;
    Ok(())
}
```

一次校验可以收集多个字段错误，成功返回 `Ok(())`，失败返回 `Error::Failed`。

### 布尔值和 required

布尔字段的 `false` 也是已经提供的值：

```rust
#[derive(Debug, Validate)]
struct Settings {
    #[validate(required)]
    enabled: bool,
}
```

`enabled == false` 会通过 `required`。如果要判断字段是否为默认值，使用 `isdefault`。

对于 `Option<serde_json::Value>`，`Some(serde_json::Value::Null)` 和 `None` 都不满足 `required`，也都会命中 `required_if(status = "null")` 中对 `status` 的空值判断。`Some(false)` 仍满足 `required`。

`omitempty` 仍然会把 `false` 当作空值并跳过后续规则，这适合可选布尔字段。

### 升级到 0.5.36

`length` 增加了可选的 `unit` 参数。省略时原有校验行为和中英文提示保持不变。`chars` 和 `bytes` 在最小构建中也能用。只有按扩展字素簇计数时才需要开启 [`graphemes`](#字符串长度)。

同一版本还支持[命名校验场景](#命名校验场景)、[UUID v7 和时长文本](#uuid-v7-和时长文本)。`network` 启用 `uuid7`，`format` 启用 `duration`，两者默认开启。已注册同名自定义规则或别名的项目需要改名，或者关闭对应功能组，否则注册会返回 `Error::DuplicateName`。

### 升级到 0.5.35

现有调用、规则和字段选择器都可以继续使用。`check_serde` 会按需保留 `items.fields` 声明的字段。同一对象中的展开键会复用查重结果。自定义规则读取 `field.namespace()` 后，生成错误时会复用已解析的路径。

### 升级到 0.5.34

- 展开结构体时，Serde 标签键参与判重。相邻标签枚举的空具名和空元组变体也会写出内容键，重名会返回 `Error::InvalidData`。
- 自定义规则的 `struct_namespace()` 包含根类型、父字段和下标。Map 两侧都使用 `nested` 时，各自按本侧的 Serde 名称返回错误。
- 如果客户端按 Schema 错误路径定位表单字段，请区分字面键 `["a.b"]` 和嵌套路径 `a.b`。空键下的字段使用 `[""].name`。字段选择器、数据键和校验调用方式保持原样。

### 升级到 0.5.33

枚举可直接派生 `Validate`。切换登录方式时，只有当前变体的字段会执行规则。下面只选中用户名，密码长度错误不会返回。

```rust
use halo::validator::prelude::*;

#[derive(Validate)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
enum Login {
    Password {
        #[validate(required)]
        user_name: String,
        #[validate(length(min = 8))]
        password: String,
    },
    Guest,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let v = Validator::new();
    let login = Login::Password {
        user_name: String::new(),
        password: "short".into(),
    };
    let error = v.partial(&login, ["Password.user_name"]).await.unwrap_err();
    let fields = error.fields().unwrap();
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].namespace().as_str(), "userName");
    assert_eq!(fields[0].struct_namespace().as_str(), "Login.Password.user_name");
    v.validate(&Login::Guest).await
}
```

枚举的 `rename_all` 作用于变体名，`rename_all_fields` 作用于具名字段。校验不要求派生 `Serialize`。如需同时序列化该类型，请启用 Serde 的 `derive` 功能并添加 `serde::Serialize`。

单值变体 `Token(String)` 的 Rust 选择器为 `Token[0]`，外部标签下的 JSON 路径为 `Token`。元组变体 `Pair(String, u32)` 的第二项用 `Pair[1]`。完整规则见[枚举校验](guide.zh-CN.md#枚举校验)。

### 升级到 0.5.32

使用 Serde 改名时，客户端可以直接使用 `namespace()` 定位表单字段。需要带根类型的 Rust 路径时，改用 `struct_namespace()`。选择器、跨字段规则和结构体回调仍填写 Rust 字段名。没有改名或展开的路径保持原样。

```rust
use halo::validator::prelude::*;

#[derive(Validate, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    #[validate(required)]
    user_name: String,
}

#[derive(Validate, serde::Serialize)]
struct User {
    #[validate(nested)]
    profile: Profile,
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let user = User { profile: Profile { user_name: String::new() } };
    let err = Validator::new()
        .partial(&user, ["profile.user_name"])
        .await
        .unwrap_err();
    let field = &err.fields().unwrap()[0];
    assert_eq!(field.field(), "userName");
    assert_eq!(field.struct_field(), "user_name");
    assert_eq!(field.namespace().as_str(), "profile.userName");
    assert_eq!(field.struct_namespace().as_str(), "User.profile.user_name");
}
```

示例中的 `serde::Serialize` 需要启用 Serde 的 `derive` 功能。若给 `profile` 加上 `#[serde(flatten)]`，外部路径会变为 `userName`，选择器仍为 `profile.user_name`。同一次校验中，展开到同一对象的子结构体会复用外层的重名检查结果。即使 `partial` 仅选择一个 Map 键，也会检查其他键是否重名。重名检查和动态 Map 的边界见[字段名称和错误路径](errors.zh-CN.md#字段名称和错误路径)。

### 升级到 0.5.31

需要在校验中读取租户或当前用户时，可以按请求绑定上下文。原有校验调用不需要调整。完整示例见第 9 节。

### 升级到 0.5.30

已有 Schema 写法保持有效。新增的数组元素、动态 Map 与多余输入字段检查均按声明启用。详见第 8 节。

### 升级到 0.5.29

- 长度比较只接受非负整数。例如在字符串或集合上使用 `max=-1`、`length(exact=-1)` 会在预检时返回 `Error::InvalidRuleExpression`。如需取消上限，请移除该上限参数或规则。有符号数的 `min=-1` 和字符串的 `eq=-1` 仍然有效。
- `number`、`numeric` 校验原生浮点数时，NaN 和正负无穷会触发字段错误。`check_serde` 仍在序列化阶段返回 `Error::InvalidData`。`unique` 的浮点去重语义保持不变。

### 升级到 0.5.28

- 跨字段规则引用的动态 JSON 数字超出 `i128`、`u128` 或有限 `f64` 的相应范围时会返回 `Error::InvalidData`。只校验 `reason` 时，`required_without("amount")` 也会检查 `amount` 的数值范围。
- `containsrune` 和 `excludesrune` 只接受单个 Unicode 标量值。空串或多个标量值会在预检时报 `Error::InvalidRuleExpression`。如需检查一组字符，请用 `containsany` 或 `excludesall`。
- 子结构只需派生 `Validate` 即可组合条件与 `nested`，也可在 `dive(nested)` 前检查容器长度。原有 `Value` 实现仍然生效。

### 升级到 0.5.26

- JSON Schema 中的数字参数 `{"min": 3e23}` 与表达式 `min=3e23` 使用相同的浮点边界。项目启用 `serde_json/float_roundtrip`，Cargo 也会为依赖图中共享同一版本的 `serde_json` 启用该功能。比较仍然精确，不引入容差。
- `fieldexcludes` 对文本字段检查目标字符串是否出现。目标缺失或为 `null` 时通过。两侧有值时，任一侧不能提供文本都会返回字段错误，例如目标为整数 `1`。
- `required_if`、`required_unless`、`excluded_if`、`excluded_unless`、`skip_unless` 对时间或 `Kind::Other` 字段使用非空值条件时，预检返回 `Error::InvalidRuleExpression`。例如 `IpAddr` 不能直接跟字符串做条件比较。判断是否缺失时仍可写 `required_if(ip = "null")`。需要按 IP 地址匹配时，可在结构体级 `check` 中直接比较 Rust 值。

### 升级到 0.5.17

- 自定义跨字段规则使用 `Signature::field("other")` 时，写 `#[validate(field(name = "same", param = "other", target = "left"))]`。目标字段无需额外注解。目标路径拼错会在编译时报告。从 `0.5.21` 起，同一个 `field(...)` 中重复指定 `name`、`param` 或 `target` 也会产生编译错误，编译器会标出重复的参数。
- 对 `Vec<serde_json::Value>` 等动态集合，`dive` 在每个选中元素执行规则前检查该元素的全部直接规则参数。例如 `dive(omitempty, eq = "oops")` 遇到整数 `0` 时返回 `Error::InvalidRuleExpression`。Map 的键和值分别预检。
- `oneofci` 和 `noneofci` 对整数与 `oneof` 和 `noneof` 使用相同的精确比较。整数候选列表中出现 `nope` 等非法参数时会返回配置错误。字符串仍按 Unicode 小写形式比较。

### 升级到 0.5.12

- `#[validate(skip_unless(status = "published"), min = 3)]` 只在已发布时要求字段有值并检查最小长度。其他状态会跳过当前字段的后续规则、集合项和子树。若仍需在其他状态检查长度，请改用 `required_if(status = "published")`。
- Schema 中 `omitempty` 命中时也会跳过子树。例如空对象不再触发其内部字段的必填错误。已有错误会保留，参数预检和当前字段的类型检查仍然生效。
- 邮箱和 URL 规则拒绝原始控制字符。邮箱本地部分也会拒绝逗号、尖括号等分隔符。结构体回调可以直接命名为 `valid`、`context` 或 `errors`。

## 3. 常用规则

规则分为几组：

- 必填：`required`、`isdefault`、`omitempty`
- 长度和数值：`length`、`min`、`max`、`range`
- 比较：`eq`、`ne`、`gt`、`gte`、`lt`、`lte`
- 字符串：`contains`、`startswith`、`endswith`、`alpha`、`numeric`、`lowercase`
- 格式：`email`、`regex`、`json`、`datetime`、`jwt`、`semver`、`hexcolor`
- 网络：`url`、`uri`、`ip`、`cidr`、`hostname`、`port`、`uuid`、`ulid`
- 集合：`unique`
- 选项：`oneof`、`oneofci`、`noneof`、`noneofci`

完整规则表见[规则参考](rules.zh-CN.md)。

### 字符串长度

`unit` 只用于字符串的 `length` 规则。默认按 Unicode 标量值计数，与 Rust 的 `str::chars().count()` 一致。若要限制 UTF-8 字节数，选 `bytes`。若要让带组合重音的字母和家庭表情各算一个，选 `graphemes`。校验器按原文计数，不做 Unicode 规范化。

| 输入 | `chars` | `bytes` | `graphemes` |
| --- | ---: | ---: | ---: |
| `中` | 1 | 3 | 1 |
| `é` | 1 | 2 | 1 |
| `e\u{301}`（字母 e 加组合重音） | 2 | 3 | 1 |
| 🇨🇳 | 2 | 8 | 1 |
| 👨‍👩‍👧‍👦 | 7 | 25 | 1 |

例如，限制昵称的字素簇数量，同时限制其存储字节数。先在 `Cargo.toml` 中开启字素簇支持。

```toml
[dependencies]
halo = { package = "halo-validator", version = "0.5.36", features = ["graphemes"] }
```

```rust
use halo::validator::prelude::*;

#[derive(Validate)]
struct Profile {
    #[validate(length(min = 1, max = 20, unit = "graphemes"), length(max = 80, unit = "bytes"))]
    nickname: String,
}
```

单值校验和预编译计划使用相同的规则表达式。

```rust
use halo::validator::prelude::*;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let v = Validator::new();
    v.value(&"中", "length(exact=3,unit=bytes)").await?;
    let rule = v.compile::<String>("length(min=1,max=20,unit=chars)")?;
    rule.check(&"中".to_owned()).await
}
```

JSON Schema 可以使用 `"rules": "length(max=80,unit=bytes)"`。YAML 也支持命名参数。

```yaml
fields:
  nickname:
    type: string
    rules:
      - length: { min: 1, max: 20, unit: graphemes }
      - length: { max: 80, unit: bytes }
```

`exact` 不能与 `min` 或 `max` 同时使用。显式指定单位时，边界必须是非负整数。单位错误、未开启 `graphemes` 却使用它、上下限倒置，或在已知的非字符串类型上指定单位，都会在预检时返回 `Error::InvalidRuleExpression`。未声明类型的 JSON 数据会在实际类型确定后检查。长度超出限制时返回 `Error::Failed`，错误参数保留 `unit`。

集合本身继续用 `length(max = 10)` 限制元素数量。限制每个字符串元素的长度可用 `dive(length(max = 80, unit = "bytes"))`。单独的 `min`、`max` 和 `range` 规则保持原有含义。

### UUID v7 和时长文本

`uuid7` 检查小写、带连字符的 UUID 文本，要求版本位为 7，变体位为二进制 `10`。它只验证格式，不校验时间戳是否接近当前时间。

`duration` 校验有符号的时长文本。支持单独的 `0` 和 `ns`、`us`、`µs`、`μs`、`ms`、`s`、`m`、`h` 的组合。开头可以带一个正负号，每段都要能精确表示成整数纳秒，总和必须落在有符号 64 位纳秒范围内。`-1h30m` 表示负 90 分钟。`1d`、`0.1ns`、`1 h` 和 `9223372036854775808ns` 均无法通过。已有 `cron` 的定时间隔语法保持不变。

```rust
use halo::validator::prelude::*;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let v = Validator::new();
    v.value(&"017f22e2-79b0-7cc3-98c4-dc0c0c07398f", "uuid7").await?;
    v.value(&"1h30m0.5s", "duration").await
}
```

这两条规则都不接受参数，也能直接用于 derive、预编译计划、别名和 Schema。

## 4. 嵌套结构体和集合

嵌套校验需要显式写 `nested`：

```rust
#[derive(Debug, Validate)]
struct Profile {
    #[validate(required)]
    display_name: String,
}

#[derive(Debug, Validate)]
struct Account {
    enabled: bool,
    #[validate(required_if(enabled = true), nested)]
    profile: Option<Profile>,
    #[validate(min = 1, dive(nested))]
    contacts: Vec<Profile>,
}
```

当 `enabled` 为 `false` 时，`profile` 可以省略。传入的 `profile` 仍会校验。如果此时要跳过校验，可改为 `#[validate(skip_unless(enabled = true), nested)]`。无论开关如何，`contacts` 都至少要有一项。

使用 `dive(...)` 逐项校验集合元素。

```rust
#[derive(Debug, Validate)]
struct Form {
    #[validate(required, min = 1, dive(required))]
    tags: Vec<String>,
}
```

错误路径会包含索引，例如 `Form.tags[1]`。Map 可以分别校验 key 和 value：

```rust
#[validate(dive(keys(max = 10), values(required)))]
labels: std::collections::HashMap<String, String>,
```

## 5. 跨字段和选择性校验

跨字段规则使用 `*_field`：

```rust
#[derive(Debug, Validate)]
struct Signup {
    password: String,

    #[validate(eq_field = "password")]
    confirm_password: String,
}
```

只校验部分字段：

```rust
let validator = Validator::new();
validator.partial(&user, ["name", "profile.email"]).await?;
validator.except(&user, ["password_hash"]).await?;
validator.filter(&user, |namespace| namespace.as_str().starts_with("profile")).await?;
```

选择路径使用相对结构体字段名，不包含根类型名。`except` 可以同时排除父子路径，
例如 `["profile", "profile.email"]`。拼错字段、下标越界或 Map 键不存在时，完整遍历会返回
`Error::UnknownField`。结构体回调上报的错误路径不会改变选择路径的合法性。

对使用 `dive` 的 Vec、数组和切片，可以写 `validator.partial(&batch, ["ids[99]", "ids[2]"]).await?`。
只选少量位置时会直接定位元素。校验顺序仍按下标从小到大，同一下标重复指定只访问一次。
选中父级 `ids` 会检查整个集合。下标从零开始，不能带正号或多余的前导零。

Map 键要写成 JSON 字符串。例如 `validator.partial(&batch, [r#"items["a.b"]"#]).await?` 只检查键名为 `a.b` 的项。
数字键也要加引号，例如 `items["2"]`。同一个键重复指定只检查一次。多键校验遵循原 Map 的迭代顺序，`BTreeMap` 按键排序，`HashMap` 不保证固定顺序。
从 `0.5.25` 起，`partial` 从标准 `HashMap` 选取少量字符串、整数、布尔值或字符键时，只为候选项生成路径。多键命中时仍需遍历以保留错误顺序，`fail_fast` 也按这个顺序返回首个错误。

### 命名校验场景

如果登录和编辑资料共用一个表单，用 `Config::scene` 给常用的字段集合命名。`Validator::scene` 每次只执行指定场景的字段规则。完整校验仍使用 `validate`。

```rust
use halo::validator::prelude::*;

#[derive(Validate)]
struct Account {
    #[validate(required)]
    login: String,
    #[validate(length(min = 8))]
    password: String,
    #[validate(required)]
    nickname: String,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let config = Config::new()
        .scene("login", ["login", "password"])?
        .scene("edit", ["nickname"])?;
    let validator = Validator::from(config);
    let form = Account {
        login: "alice".into(),
        password: "long-enough".into(),
        nickname: String::new(),
    };

    validator.scene(&form, "login").await?;
    let err = validator.scene(&form, "edit").await.unwrap_err();
    assert_eq!(err.into_fields().unwrap()[0].field(), "nickname");
    Ok(())
}
```

- 场景名在同一个 `Config` 中唯一，区分大小写，允许 ASCII 字母、数字、下划线和连字符。它与规则名和别名独立。重名返回 `Error::DuplicateName`。
- 名称非法、列表为空或包含空白路径时，注册返回 `Error::InvalidSchema`。执行未注册的场景也返回该错误。
- 使用 `partial` 的相对 Rust 路径，例如 `profile.name`、`roles[1]`、`labels["a.b"]` 或 `Password.login`。路径针对本次输入解析，未知字段和提前停止行为与 `partial` 一致。输出路径沿用 Serde 映射。
- 同一场景可以用于具有相同路径的不同派生类型。每次调用独立记录命中状态，不会保留请求数据。场景适用于支持字段选择的结构体和枚举。动态 Schema 仍使用 `check_map` 或 `check_serde`。

## 6. 单值校验

不需要定义结构体时，可以直接传入值和规则表达式：

```rust
let validator = Validator::new();
validator.value(&"team@example.com", "required,email").await?;
validator.value(&"192.168.0.0/24", "cidr").await?;
validator.value(&"550e8400-e29b-41d4-a716-446655440000", "uuid4").await?;
```

规则表达式支持逗号分隔、参数和 alternative：

```text
required,length(min=3,max=20)
oneof("draft","published")
required,email|url
```

反复检查同一组选项时，可复用同一个 `Validator` 或 `compile` 返回的句柄。对超过 32 项的字符串列表，`oneof` 和 `noneof` 在重复查询时按需建立索引。首项命中时无需建索引。`oneofci` 和 `noneofci` 按需缓存小写候选值。错误中的 `params().list("values")` 会保留原始顺序、大小写和重复项。克隆 `Params` 后修改副本不会影响原错误或后续校验。

## 7. 错误处理

```rust
match Validator::new().validate(&user).await {
    Ok(()) => println!("valid"),
    Err(Error::Failed(fields)) => {
        for field in fields {
            println!(
                "{} failed: {} ({})",
                field.namespace(),
                field.rule(),
                field.reason()
            );
        }
    }
    Err(error) => return Err(error.into()),
}
```

`FieldError` 提供以下信息：namespace、字段名、字段类型、规则名、底层失败原因和参数。

配置类错误包括未知规则、非法参数、Schema 错误、递归 Alias 和缺少字段上下文。

### 首个错误即返回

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

- `a|b` 会在 `a` 失败后继续尝试 `b`。如果 `a` 是别名，只有所有分支都失败时才构造这条候选表达式的字段错误。规则返回的执行错误仍会直接传递给调用方。当前字段的参数预检仍会先执行。Schema 在读取数据前检查整棵规则树。未声明类型的字段或条件目标，在访问相应字段时还会按当前行的实际类型预检参数。
- 结构体按声明顺序访问，Schema 同层字段按名称排序，集合按迭代顺序访问。`HashMap` 的首个错误可能随迭代顺序改变。
- `partial` 和 `except` 提前返回时不检查剩余选择路径。完整遍历仍会报告未知路径。
- 已经开始的自定义回调会运行到结束。结构体回调上报多个错误时，先按选择范围过滤，再保留第一个匹配的错误。手写 `Validate` 实现内部的提前退出由实现者控制。

## 8. Schema 校验

规则可以放在 YAML 或 JSON 中：

```rust
use serde_json::json;
use halo::validator::prelude::*;

let schema = Schema::from_yaml(r#"
fields:
  email:
    type: string
    rules: [required, email]
  age:
    type: uint
    rules:
      - range: {min: 0, max: 150}
"#)?;

let data = json!({
    "email": "team@example.com",
    "age": 30
});

Validator::with_schema(schema).check_map(&data).await?;
```

如果数据实现了 `serde::Serialize`，可以直接调用：

```rust
Validator::with_schema(schema).check_serde(&user).await?;
```

从 `0.5.14` 起，`check_serde` 在一次 Serde 遍历中按 Schema 保留需要的数据。大型对象里有许多未声明字段时，可以减少临时内存。未声明字段仍会执行其 `Serialize` 实现，重复键、非有限浮点数、深度超限或序列化错误仍会导致 `Error::InvalidData`。即使开启 `fail_fast(true)`，也会在运行规则前检查输入。已有 `serde_json::Value` 时可直接使用 `check_map`。

从 `0.5.35` 起，`items.fields` 也能按需保留数组元素中的字段。例如每行只校验 `id` 时，未声明的大段文本无需保存在临时 JSON 对象里。数组下标和严格模式下的未知字段错误保持原样。若元素规则需要对象长度，或自定义规则可能读取完整数据，校验器会保留相应内容。

内置跨字段规则按实际读取需求保留目标值。例如 `name` 使用 `eq_field=copy` 时，同级数组 `rows` 仍能按子字段筛选。自定义规则可能读取任意同级字段，因此其所在作用域仍会保留所有已声明字段的完整值。

使用 `serde(flatten)` 或 `serde(rename)` 时，请确保同一对象内的 JSON 键唯一。从 `0.5.10` 起，`check_serde` 遇到重复键会返回 `Error::InvalidData`。请直接传入原始对象，`check_map` 无法发现转换成 JSON 值时已被覆盖的字段。

从 `0.5.11` 起，`check_serde` 也检查 `serde_json::value::RawValue` 内部的重复键。若 JSON 使用超出 64 位范围的整数 ID，请在应用中配置 `serde_json = { version = "1", features = ["arbitrary_precision"] }`，再解析数据。这样比较和 `unique` 可以精确处理到 `i128`、`u128`。已经转换为浮点数的 ID 无法恢复原始精度。

从 `0.5.19` 起，YAML Schema 和 `json` 规则会将 `$serde_json::private::RawValue` 和 `$serde_json::private::Number` 当作普通键名。下游项目启用 `raw_value` 或 `arbitrary_precision` 时，键的顺序也不会改变这一行为。

从 `0.5.15` 起，开启 `serde_json/arbitrary_precision` 时，`check_serde` 在运行任何规则之前检查 JSON 数字的范围，包含未声明的子树和 `RawValue`。整数超出 `i128` 和 `u128` 可表示的范围，或小数和指数写法无法表示为有限 `f64` 时，返回 `Error::InvalidData`。开启 `fail_fast(true)` 也不会跳过这项检查。

若省略 `type`，`check_map` 和 `check_serde` 会在执行当前字段的 `omitempty`、别名和候选分支之前检查实际类型。例如对整数 `1` 使用 `required|eq=oops` 会返回 `Error::InvalidRuleExpression`。若希望在 `prepare()` 阶段发现这类错误，请显式声明字段类型。

Schema 的 `gt`、`gte`、`lt` 和 `lte` 需要比较值，例如 `gt=0`。即使字段没有声明类型或规则藏在别名、候选分支中，`prepare()` 也会拒绝缺少比较值的配置。原生 `SystemTime` 仍支持与当前时间进行无参数比较。

浮点规则的边界值和条件参数必须是声明精度下的有限数。`max=1e999` 或 `ne=NaN` 等配置会返回 `Error::InvalidRuleExpression`。

如果业务字段可能出现 NaN 或无穷大，直接将原始对象传给 `check_serde`。这些值会返回 `Error::InvalidData`。提前转为 JSON 可能丢失非有限数与空值的区别。

从 `0.5.23` 起，`check_serde` 按 `serde_json` 输出的原始 `f32` 十进制形式处理字段值和 Map 键。例如 `1e-6_f32` 与字符串键 `"0.000001"` 同时出现时会报告重复键。`check_map` 遇到超范围的根数字或对象数组中的超范围数字时会返回 `Error::InvalidData`。同一位置的普通数字仍会触发 `type` 校验错误。

从 `0.5.24` 起，`check_serde` 对 `f32` 字段的十进制文本按 `f64` 精度解析。例如两个字段分别为 `3e23_f32` 和 `3e23_f64`，序列化文本相同，`eq_field` 能通过。比较仍然精确，`check_map` 使用传入的 JSON 中已有的数值。

从 `0.5.25` 起，`check_serde` 使用栈缓冲区转换 `f32` 数值，避免为数组的每个元素分配临时十进制字符串。Map 键仍会保留字符串。

Schema 的 JSON 配置禁止重复键。避免同时声明 `a.b` 和对象 `a` 的子字段 `b`，两者会生成相同的错误路径。

Schema 类型支持 `string`、`boolean`、`int`、`uint`、`float`、`array` 和 `object`。

### 逐项校验数组和 Map

```rust
use halo::validator::prelude::*;
use serde_json::json;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let schema = Schema::from_yaml(r#"
deny_unknown_fields: true
fields:
  emails:
    items: {type: string, rules: [required, email]}
  attributes:
    keys: {rules: lowercase}
    values: {type: string, rules: required}
"#)?;
    let validator = Validator::with_schema(schema);
    validator.prepare()?;
    let input = json!({"emails":["team@example.com"], "attributes":{"color":"blue"}});
    validator.check_map(&input).await?;
    validator.check_serde(&input).await?;
    Ok(())
}
```

`items` 校验每个数组元素，`keys` 和 `values` 分别校验 Map 的键和值。错误路径保留下标和键名，例如 `emails[1]`、`attributes["color"]`。开启 `deny_unknown_fields` 后，当前对象的额外字段会返回 `unknown` 错误。该选项默认关闭，不向下继承。详见 [Schema 校验](schema.zh-CN.md)。

## 9. Alias 和自定义规则

Alias 用于复用规则组合：

```rust
let validator = Validator::new()
    .alias("username", "required,length(min=3,max=20)")?;
validator.validate(&user).await?;
```

自定义规则实现 `Rule`：

```rust
struct Slug;

impl Rule for Slug {
    async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
        Ok(field.value().string().is_some_and(|value| {
            value.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
        }))
    }
}

let validator = Validator::new().rule("slug", Slug)?;
```

参数化规则可以通过 `signature()` 声明参数，并在 `validate_params()` 中检查参数语义。参数预检不应依赖当前数据值，因为它可能在空值或 Schema 预编译阶段执行。

### 请求级上下文

将规则和预编译计划保存在应用中。每次请求从可信的业务数据构造一个 `Arc<T>`，用 `with_context` 得到本次使用的校验器。下面的规则要求发票的租户编号与当前租户一致。未绑定租户或类型错误时，该规则会返回校验失败。

```rust
use halo::validator::prelude::*;
use std::sync::Arc;

struct Tenant {
    id: i64,
}

struct Owns;
impl Rule for Owns {
    async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
        Ok(field
            .context::<Tenant>()
            .is_some_and(|tenant| field.value().int() == Some(i128::from(tenant.id))))
    }
}

#[derive(Validate)]
struct Invoice {
    #[validate(owns)]
    tenant_id: i64,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let validator = Validator::new().rule("owns", Owns)?;
    let plan = validator.compile::<i64>("owns")?;

    let tenant = Arc::new(Tenant { id: 7 });
    let request = validator.with_context(Arc::clone(&tenant));
    request.validate(&Invoice { tenant_id: 7 }).await?;
    assert!(request.value(&8_i64, "owns").await.unwrap_err().is_failed());
    plan.with_context(tenant).check(&7).await?;
    assert!(validator.context::<Tenant>().is_none());
    Ok(())
}
```

`T` 需要满足 `Send + Sync + 'static`。传入 `Arc<Tenant>` 后，取值时写 `context::<Tenant>()`。需要多项数据时，把用户、租户和服务句柄放进同一个业务结构体。

- 字段规则使用 `field.context::<T>()`。结构体级检查使用 `valid.context::<T>()`。手写 `Validate` 时使用 `validator.context::<T>()`。
- `validate`、`partial`、`except`、`filter`、`value`、`check_map` 和 `check_serde` 都传递当前请求的数据。嵌套校验和集合项使用同一个上下文。
- `prepare()`、`compile()` 和 `Rule::validate_params` 都不读取请求数据。预编译计划需要在执行时单独调用 `plan.with_context(tenant).check(&value).await`。
- 重复调用 `with_context` 只会替换新句柄的上下文。应用长期保存基础校验器和未绑定的计划，绑定后的句柄和它的副本只在请求内使用。

## 10. 国际化

项目内置中文和英文消息：

```rust
let messages = halo::validator::i18n::new()
    .zh_cn()
    .en()
    .fallback("zh-CN")
    .locale("zh-CN")
    .render(fields);
```

也可以从 YAML 或 JSON 加载自定义 locale。业务层负责根据请求选择 locale 和响应格式。

## 11. 初始化和可复现构建

常规使用：

```rust
let validator = Validator::new();
```

需要显式处理内置注册表初始化错误时：

```rust
let validator = Validator::try_new()?;
```

使用自定义配置绑定 Schema 时，Provider 注册的规则和缓存设置也会生效。以下示例让 YAML 中的 `present` 复用必填规则。

```rust
use halo::validator::prelude::*;

struct Business;

impl Provider for Business {
    fn register(&self, config: Config) -> Result<Config, Error> {
        config.alias("present", "required")
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let config = Config::default().provider(Business)?.cache(128);
    let schema = Schema::from_yaml("fields:\n  enabled: {type: boolean, rules: [present]}")?;
    let validator = Validator::with_schema(config.bind(schema));
    validator.check_map(&serde_json::json!({"enabled": false})).await?;
    Ok(())
}
```

### 启动检查和递归限制

先完成 Provider、规则和别名注册。启动时调用 `compile::<T>()` 检查单值表达式，保留返回值供请求复用。调用 `prepare()` 可以提前发现已绑定 Schema 的错误并预热缓存。两者都不会执行实际校验。

自定义规则在 `signature()` 或 `validate_params()` 中递归初始化同一个 Validator 时，同一线程上的内层调用会返回 `Error::InvalidSchema`。初始化失败后可以重试。启用缓存时，其他线程会等待初始化完成，因此回调中应避免等待依赖同一次初始化的线程。

从 `0.5.20` 起，`Config::cache(capacity)` 也设置正则缓存容量。频繁使用同一条正则时可保留 `compile::<String>()` 返回的计划。即使该模式已被缓存淘汰，执行已有计划也无需重新编译。`cache(0)` 关闭跨绑定复用，反复调用 `value` 会重新编译正则。大量动态模式应限制长期持有的计划数量。

省略 `unit` 时，内置字符串长度按 Unicode 标量值计算。每个标量占 1 至 4 个 UTF-8 字节，内置字符串可据此提前判断长度是否满足条件。边界不确定时，`length(min=2,max=20)` 和 `range(min=2,max=20)` 最多扫描一次字符串。自定义 `Value` 在省略单位时使用自己的 `len()`。显式指定单位时需要 `Kind::String` 和 `string()` 返回的文本。单独写成 `min=2,max=20` 仍会执行两条独立规则。`containsany` 和 `excludesall` 按单个 Unicode 标量值精确匹配，保留大小写和组合字符的区别。

`lowercase` 和 `uppercase` 直接扫描非空 ASCII 字符串。`eq_ignore_case` 和 `ne_ignore_case` 在两侧都是 ASCII 时直接比较，遇到非 ASCII 字符时按整串 Unicode 小写形式比较。复用校验计划时只缓存固定参数的小写形式，不保存请求值。错误信息中的参数保留原始拼写。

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

根节点为第 0 层。每进入一个嵌套结构体或 Schema 子对象增加一层，集合中的对象也只增加一层。兄弟节点互不影响。`Config::depth(8)` 允许进入 8 层，默认值和硬上限均为 32，设置为 0 只允许根作用域。结构体校验遇到超限子节点返回 `Error::InvalidData`，缺失或未选中的子节点不占层数。Schema 会在编译时检查所有声明的子作用域，包括空的 `fields`，超限返回 `Error::InvalidSchema`。

从 `0.5.29` 起，若 `rows` 声明为 `{"type":"array","rules":"min=1"}`，同级字段使用 `required_with=rows` 或 `required_if(rows=2)` 时，`check_serde` 可直接复用数组计数。每个元素仍会经过序列化和输入检查。需要校验子字段、去重或使用扩展规则时，保留原有写法即可，校验器会自动保留所需数据。`check_map` 始终读取原数组。

`ip`、`ipv4` 和 `ipv6` 可直接校验 `IpAddr`、`Ipv4Addr`、`Ipv6Addr` 及其 `Option` 包装，无需提前调用 `to_string()`。普通字符串继续按原规则解析。`f32` 和 `f64` Map 键均沿用 `serde_json` 的十进制拼写。

`check_serde` 需要先序列化输入。为防止极深的输入在校验前耗尽栈，序列化适配器另设 128 层调用上限，计入容器、可选值等包装层。仅在适配器接收到序列化调用时计数，自定义实现内部的递归由实现者负责。

生产构建建议固定具体版本，并提交 `Cargo.lock`，避免依赖内容无提示变化。

## 12. 进一步阅读

- [校验指南](guide.zh-CN.md)
- [规则参考](rules.zh-CN.md)
- [Schema 校验](schema.zh-CN.md)
- [扩展能力](extensions.zh-CN.md)
- [国际化](i18n.zh-CN.md)
- [错误模型](errors.zh-CN.md)
- [架构说明](architecture.zh-CN.md)
