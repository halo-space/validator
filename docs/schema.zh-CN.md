# Schema 校验

[English](schema.md)

## 动态 Schema 校验

当规则来自 YAML / JSON 配置，而不是 Rust 字段属性时，可以使用 `Schema`。

```rust
use serde_json::json;
use halo::validator::prelude::*;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let schema = Schema::from_yaml(
        r#"
fields:
  email:
    type: string
    rules:
      - required
      - email
  password:
    type: string
  confirm_password:
    type: string
    rules:
      - eq_field: password
"#,
    )?;
    let data = json!({
        "email": "team@example.com",
        "password": "secret",
        "confirm_password": "secret"
    });

    Validator::with_schema(schema).check_map(&data).await?;
    Ok(())
}
```
这条路径复用同一套规则注册表、alias、`Value` 类型分派、`Error` 和 `Namespace` 模型，不是另一套校验引擎。

Schema 的单目标字段规则使用同一套相对点分语法：

```yaml
fields:
  profile:
    type: object
    fields:
      email:
        type: string
  email:
    type: string
    rules:
      - eq_field: profile.email
```

每个中间 Schema 段都必须声明为 `object`；这项能力不会穿过 array。运行时中间段缺失或为 null 时，目标按缺失处理，同时保留终点字段声明的 `Kind`。Schema alias 可以包含点分字段规则，因为 alias 展开和路径校验都发生在 Schema Tree 编译阶段。单段目标按序列化字段名精确匹配，因此 `source-url` 这类名称仍然有效；包含 `.` 的目标固定表示嵌套路径。如果同一层还声明了同名字面点分字段，Schema 编译会直接拒绝歧义配置，而不是按查找优先级选择其中一个。

Schema 配置采用严格模式：顶层要求 `fields`，可选 `deny_unknown_fields`。字段可使用 `type`、`rules`、`fields`、`items`、`keys`、`values` 和 `deny_unknown_fields`。`type` 只接受 `string`、`boolean`、`int`、`uint`、`float`、`array`、`object`，只有 `object` 和 `array` 可以定义嵌套 `fields`。即使 `fields: {}` 为空，它仍然表示结构声明：省略 `type` 时推断为 `object`，标量类型配置空 `fields` 仍会报错，array 配置空 `fields` 时每个元素仍必须是 object；同时没有 `fields` 和 `items` 的 array 不限制元素类型。未知键或未知类型返回 `Error::InvalidSchema`；不符合 Rule `Signature` 的参数在 Schema 编译时返回 `Error::InvalidRuleExpression`。语义参数也会在缓存 Schema Tree 构建时完成预检，早于根数据或字段数据的类型检查短路。

Schema 面向 JSON/YAML 数据。它支持把 `datetime` 当成字符串规则使用，但不支持原生 `SystemTime` 值，也不支持 `type: time`。即使省略 `type`，`gt`、`gte`、`lt` 和 `lte` 也必须指定比较值，例如 `gt=0`。直接规则、别名和候选分支中缺少比较值时，`prepare()` 会返回 `Error::InvalidRuleExpression`。

数字规则按 Schema 声明族执行：`int` 使用有符号整数，`uint` 使用无符号整数，`float` 只接受浮点形式。整数值不能通过 `type: float`，浮点值也不能通过 `type: int`。

JSON 整数超出常规 `i64`、`u64` 范围时，请在应用中启用 `serde_json/arbitrary_precision` 后再解析输入。校验库保留调用方的依赖配置。比较和 `unique` 按整数精度处理，支持到 `i128` 和 `u128`。待校验的整数超出支持范围，或浮点数的指数导致 `f64` 溢出时，返回 `Error::InvalidData`。已经舍入成浮点数的输入无法恢复原始整数。

`type: float` 用于声明浮点类型。`number` 和 `numeric` 是写在 `rules` 中的校验规则，都接受整数和有限浮点数。对于字符串，`number` 只接受 ASCII 数字，例如 `"12345"`。`numeric` 还允许前导正负号和小数部分，例如 `"-12.5"`。

`type: array` 下的 `fields` 描述对象元素，可以直接按元素字段去重：

```yaml
fields:
  users:
    type: array
    rules:
      - unique: [tenant_id, profile.email]
    fields:
      tenant_id:
        type: uint
      profile:
        type: object
        fields:
          email:
            type: string
            rules: email
```

元素字段错误使用 `users[0].email` namespace；包括 `null` 在内的非对象元素使用 `users[0]` namespace 返回 `type` 错误。`unique: email` 是单字段列表简写。如果单字段或复合字段投影到的输入不符合子字段类型，unique 会跳过该元素的完整键，由子字段返回带索引的 `type` 错误；错误输入不会被误判成规则配置错误。

### 字符串长度

限制字符串最多占用 80 个 UTF-8 字节，JSON 可以写 `"rules": "length(max=80,unit=bytes)"`，YAML 可以写 `rules: [{length: {max: 80, unit: bytes}}]`。校验数组时，将这条规则放在 `items` 上限制每个字符串，在数组上用 `length(max=10)` 限制元素数量。`prepare()` 会检查单位、上下限和声明类型。按字素簇计数的配置见[字符串长度](rules.zh-CN.md#字符串长度)。

### 数组元素、动态 Map 和未知字段

从 `0.5.30` 起，`items` 描述数组中的每一项，`keys` 和 `values` 分别描述动态 Map 的键和值。
以下示例需要默认的 `format` 功能。

```yaml
deny_unknown_fields: true
fields:
  emails:
    type: array
    rules: min=1
    items: { type: string, rules: [required, email] }
  attributes:
    type: object
    keys: { rules: [required, lowercase] }
    values: { type: string, rules: required }
```

- 数组本身的规则先执行，随后按下标校验元素。例如第二个邮箱出错时，路径是 `emails[1]`。可以省略 `type: array`，由 `items` 推断。
- Map 的键固定为字符串。可以单独使用 `keys` 或 `values`，两者都声明时每项先检查键，再检查值。两种错误使用相同路径，例如 `attributes["a.b"]`。引号和反斜杠按 JSON 转义。Map 默认推断为 `object`。
- `items` 和 `values` 还可以包含 `fields` 或更深层的集合。元素声明了类型时，显式的 `null` 会触发 `type` 错误。未声明类型时可使用 `required` 拒绝 `null`。普通具名字段仍将 `null` 视为缺失。
- 同一个节点只能选用 `fields`、`items`、`keys` 与 `values` 组合这三种方式之一。数组使用 `fields` 时，仍按对象数组校验，并支持 `unique(id)`。元素本身没有具名兄弟字段，元素内部的 `fields` 可以互相引用。
- 默认允许业务数据中存在额外字段。顶层或包含 `fields` 的节点可设置 `deny_unknown_fields: true`，只检查当前对象。对象数组逐个检查。校验完已声明字段后，多余键产生 `unknown` 字段错误。拼错 Schema 配置键始终返回 `InvalidSchema`。
- `prepare()` 在读取数据前检查静态规则和参数，即使集合为空也能发现配置错误。`check_map` 和 `check_serde` 使用同一套规则。开启 `fail_fast` 后遇到首个字段错误即停止。

### 编译与序列化

可在启动时执行 `validator.prepare()?` 检查并缓存已绑定的 Schema。解析时最多允许 32 层子作用域，编译时再检查 `Config::depth` 配置的更低上限。每层 `fields`、`items` 或 Map 声明计为一层。同层的 `keys` 和 `values` 共用这一层。底层解析器的限制也会生效。

`check_serde` 对序列化适配器的递归调用另设 128 层上限，包括未声明数据中的容器和包装层，超限返回 `Error::InvalidData`。自定义序列化代码内部的递归由实现者负责。

如果数据已经实现了 `serde::Serialize`，可以直接使用 `check_serde(...)`。
Schema 字段名跟随序列化后的数据结构，包括 `serde(rename)`、`serde(rename_all)`、`serde(skip_serializing_if)` 和 `serde(flatten)`。
`check_serde` 会先取得并编译 Schema，再调用用户的序列化实现，因此 `MissingSchema` 或非法 Schema 配置不会被自定义 serializer 错误遮住。

从 0.5.35 起，`items.fields` 会按每一项的声明筛选字段。只校验 `id` 时，未使用的长文本仍经过序列化检查，但不必写入临时 JSON 对象。元素级规则需要完整对象或扩展规则可能读取整行时，校验器会保留相应内容。元素下标和严格模式下的未知键错误保持原样。

声明 `type: array`、省略 `fields` 和 `items`，并且只检查非空或长度时，`check_serde` 可以只记录实际序列化的元素个数。即使 `min=1` 已经通过，后续元素中的非法数值和重复键仍会报错。显式写出 `fields: {}` 时，每一项仍须是对象。`unique` 等读取数组内容的规则会保留所需数据。

同一对象中有两个字段序列化为相同的 JSON 键时，`check_serde` 返回 `Error::InvalidData`。这包括 `serde(flatten)`、`serde(rename)` 造成的同名字段，以及整数 `1` 和字符串 `"1"` 这样的 Map 键。不同对象可以使用相同键名，跳过序列化的字段不参与检查。提前转换成 `serde_json::Value` 后，`check_map` 无法发现已被覆盖的键。

顶层和嵌套的 `serde_json::value::RawValue` 同样检查重复键，内部 JSON 与外层对象共用序列化深度上限。键名按 JSON 转义解码后的文本比较，`"a"` 和 `"\u0061"` 视为同名。

`check_serde` 遇到 NaN 或正负无穷会返回 `Error::InvalidData`，包括嵌套容器中的浮点数。真实的空值和 `None` 保持原有语义。对 `f32` 字段，`check_serde` 将 `serde_json` 输出的十进制文本直接解析成 `f64`，使十进制表示相同的 `f32` 和 `f64` 字段在精确比较时相等。Map 键保留原来的十进制文本。`check_map` 使用输入中已有的数值，无法还原之前的舍入损失或已变为空值的非有限数。

`Schema::from_json` 会拒绝任意层级的重复键。即使其他依赖启用了
`serde_json/arbitrary_precision`，也可直接使用 `{"min": 0.5}` 这样的数字参数。
浮点规则仍按声明的浮点类型比较。

从 0.5.26 起，JSON Schema 中 `{"min": 3e23}` 与 `min=3e23` 使用相同的浮点边界。校验库启用 `serde_json/float_roundtrip`，Cargo 会合并共享同一版本的 `serde_json` 的功能。应用仍可自行选择是否启用 `arbitrary_precision` 和 `raw_value`。

即使没有跨字段规则，编译时也会检查错误路径冲突。字面字段 `a.b` 不能和对象 `a` 下的子字段 `b` 共存。对象数组会保留 `rows[0].name` 这类带下标的路径。

从 0.5.34 起，`check_map` 和 `check_serde` 在错误路径中对空名称、含点号或含 `["` 的声明字段名使用 JSON 引号。空键下的子字段显示为 `[""].name`，字面键 `a.b` 显示为 `["a.b"]`，与嵌套路径 `a.b` 区分。对象 `data` 下的字面键 `[0]` 仍显示为 `data.[0]`。Schema 和输入继续使用原始键名，声明字段的 `field()` 也保留原名。

```rust
use serde::Serialize;
use halo::validator::prelude::*;

#[derive(Serialize)]
struct User {
    #[serde(rename = "user_name")]
    name: String,
    email: String,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let schema = Schema::from_yaml(
        r#"
fields:
  user_name:
    type: string
    rules:
      - required
  email:
    type: string
    rules:
      - email
"#,
    )?;
    let user = User {
        name: "alice".to_owned(),
        email: "alice@example.com".to_owned(),
    };

    Validator::with_schema(schema).check_serde(&user).await?;
    Ok(())
}
```
