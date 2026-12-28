# 规则参考

[English](rules.md)

## 内置规则

当前内置规则：

- 必填/可选: `required`, `isdefault`, `omitempty`
- Size: `length`, `min`, `max`, `range`
- Compare: `eq`, `ne`, `eq_ignore_case`, `ne_ignore_case`, `gt`, `gte`, `lt`, `lte`
- Field-aware: `eq_field`, `ne_field`, `gt_field`, `gte_field`, `lt_field`, `lte_field`, `fieldcontains`, `fieldexcludes`, `required_if`, `required_unless`, `skip_unless`, `required_with`, `required_with_all`, `required_without`, `required_without_all`, `excluded_if`, `excluded_unless`, `excluded_with`, `excluded_with_all`, `excluded_without`, `excluded_without_all`，用于 derive 和 Schema 校验
- Collection: `unique`
- Choice: `oneof`, `oneofci`, `noneof`, `noneofci`
- String: `contains`, `containsany`, `containsrune`, `excludes`, `excludesall`, `excludesrune`, `startswith`, `endswith`, `startsnotwith`, `endsnotwith`, `ascii`, `printascii`, `multibyte`, `alpha`, `alphaspace`, `alphaunicode`, `alphanum`, `alphanumspace`, `alphanumunicode`, `numeric`, `number`, `lowercase`, `uppercase`, `boolean`

  对于字符串，`number` 只接受 ASCII 数字，`numeric` 还允许前导正负号和小数部分。对于原生数值，两者都接受整数和有限浮点数。NaN 及正负无穷会使这两条规则校验失败，返回 `Error::Failed`。`check_serde` 在执行规则前就会拒绝非有限浮点数，返回 `Error::InvalidData`。
- Format: `email`, `regex`, `json`, `datetime`, `e164`, `base32`, `base64`, `base64url`, `base64rawurl`, `hexadecimal`, `url_encoded`, `html`, `html_encoded`, `jwt`, `mac`, `semver`, `origin`, `datauri`, `latitude`, `longitude`, `ssn`, `md4`, `md5`, `sha256`, `sha384`, `sha512`, `ripemd128`, `ripemd160`, `tiger128`, `tiger160`, `tiger192`, `eth_addr`, `mongodb`, `mongodb_connection_string`, `dns_rfc1035_label`, `cve`, `cron`, `duration`, `ein`, `bic_iso_9362_2014`, `bic`, `isbn`, `isbn10`, `isbn13`, `issn`, `credit_card`, `luhn_checksum`, `hexcolor`, `rgb`, `rgba`, `hsl`, `hsla`, `cmyk`
- Network: `url`, `uri`, `http`, `https`, `ip`, `ipv4`, `ipv6`, `cidr`, `cidrv4`, `cidrv6`, `hostname`, `hostname_port`, `hostname_rfc1123`, `fqdn`, `port`, `uuid`, `uuid3`, `uuid4`, `uuid5`, `uuid7`, `uuid_rfc4122`, `uuid3_rfc4122`, `uuid4_rfc4122`, `uuid5_rfc4122`, `ulid`, `tcp4`, `tcp6`, `tcp`, `udp4`, `udp6`, `udp`
- Alias: `iscolor`

原生布尔值、JSON 和 Schema 共用布尔语义。`false` 和 `true` 都满足 `required`，只有 `false` 是默认值并会被 `omitempty` 跳过。缺失字段和 `null` 不满足 `required`。跨字段存在性检查同样遵循此约定。

`omitempty` 在表达式、别名和 Schema 中都不接受参数。字段为空时，`omitempty` 跳过后续规则和子树。`skip_unless` 在任一键值条件不匹配时执行相同的跳过操作，全部匹配时要求字段有值。参数预检和 Schema 字段类型检查仍然生效。

`email` 拒绝空白和控制字符，@ 前的部分不允许逗号、尖括号、引号等分隔符，支持加号和 Unicode 字符。`url`、`uri`、`http` 和 `https` 在解析前检查整个输入，包括片段，拒绝原始空白和控制字符。百分号编码的 `%20` 和 `%0A` 可用于路径。

`datetime` 的日期、时间和时区各分量均要求 ASCII 数字，正负号只能出现在时区偏移开头。

### 单字符参数

`containsrune` 和 `excludesrune` 的参数必须恰好是一个 Unicode 标量值。`好`、`🎯` 均合法。空串、`ab`、由 `e` 加 U+0301 组成的字符和多码点 emoji 会在预检时返回 `Error::InvalidRuleExpression`，即使前面有 `omitempty` 也一样。需要匹配一组字符时使用 `containsany` 或 `excludesall`。

### 格式校验边界

- `datetime` 的第 60 秒仅在换算到 UTC 后对应已公布的正闰秒时有效。例如 `2016-12-31T23:59:60Z` 和 `2017-01-01T07:59:60+08:00` 表示同一时刻。内置日期表依据 [IERS 公告](https://hpiers.obspm.fr/iers/bul/bulc/Leap_Second.dat) 更新到第 72 期，不会在运行时联网。
- `ulid` 接受 26 个大小写不敏感的 Crockford Base32 字符，首字符只能是 `0` 至 `7`，以免超出 128 位。
- `hostname`、`hostname_rfc1123`、`hostname_port` 和 `fqdn` 的主机名部分最多 253 字节，每段最多 63 字节。`fqdn` 可另带一个末尾的根点，端口不计入主机名长度。
- `email` 允许在 `@` 前使用 `~`，域名中不允许使用。
- `origin` 接受 HTTP(S) 源，例如 `https://example.com` 和 `https://[2001:db8::1]:443`。方括号只能包住 IPv6 地址。域名和 IPv4 地址直接填写，端口范围为 1 到 65535。
- `datauri` 支持 Base64 编码的 Data URI，例如 `data:;base64,SGk=` 和 `data:text/plain;charset=utf-8;base64,SGk=`。媒体类型可省略。参数按 `名称=值` 书写，值中的空格和分隔符使用百分号编码。从 `0.5.19` 起，逗号前必须以 `;base64` 结束，逗号后必须有符合 `base64` 规则的载荷。
- `json` 检查完整 JSON 文本的语法，允许重复键。对象键始终按普通文本处理，包括与 Serde 内部标记同名的键。Schema 解析和 `check_serde` 仍会拒绝重复键。

## 参数签名

规则参数采用严格模式：同一条规则不能混用位置参数和命名参数，未知参数名会被拒绝，
参数语义校验早于数据相关的短路逻辑。

| 规则 | 参数 | 支持的数据 |
| --- | --- | --- |
| `required`, `isdefault`, `omitempty` | 无参数 | 任意 `Value` |
| `length` | 命名参数 `exact`、`min`、`max`，可选 `unit` | 字符串、集合和数值，仅字符串接受 `unit` |
| `min`, `max` | 一个文本参数 | 字符串、集合、`int`、`uint`、`float` |
| `range` | 必填命名参数 `min`, `max` | 字符串、集合、`int`、`uint`、`float` |
| `eq`, `ne`, `gt`, `gte`, `lt`, `lte` | 可选 `value`；有序时间规则可以省略 | 字符串、集合、数值及受支持的时间比较 |
| `eq_ignore_case`, `ne_ignore_case` | 必填 `value` | 字符串 |
| `*_field`, `fieldcontains`, `fieldexcludes` | 一个名为 `compare` 的目标字段 | derive 和 Schema 字段上下文 |
| `required_if`, `required_unless`, `excluded_if`, `excluded_unless`, `skip_unless` | 一个或多个 `field=value` | derive 和 Schema 字段上下文 |
| `required_with*`, `required_without*`, `excluded_with*`, `excluded_without*` | 一个或多个字段名 | derive 和 Schema 字段上下文 |
| `unique` | 可选字段列表 `fields` | 集合；参数化形式要求元素字段访问 |
| `oneof`, `oneofci`, `noneof`, `noneofci` | 一个或多个 `values` | 字符串、`int`、`uint` |
| `contains*`, `excludes*`, `startswith`, `endswith`, `startsnotwith`, `endsnotwith` | 必填 `value` | 字符串 |
| `regex` | 必填 `pattern` | 字符串 |

对整数，`oneofci` 和 `noneofci` 与 `oneof` 和 `noneof` 使用相同的精确比较。预检会按照输入的有符号或无符号类型检查所有候选值，即使首项命中也会拒绝非法候选。只有字符串会进行大小写转换。

等价的表达式写法包括：

```text
min=3
range(min=1,max=10)
oneof("draft","published")
required_if(status="draft")
unique(email,profile.id)
```

表中未列出的规则不接受参数。它们支持的数据类型由下面的规则族说明决定；不支持的
类型会校验失败，配置本身不可能成立时则返回 `InvalidRuleExpression`。

有序比较和尺寸类规则会根据字段类型分派：

- 字符串默认按 Unicode 标量值数量比较。
- `Vec`、数组、切片、Map 按元素数量比较。
- 有符号整数、无符号整数、浮点数分别按自己的数值族处理。
- `std::time::SystemTime` 支持无参数时间比较，也支持同类型 `*_field` 字段间比较。
- `None`、`Some(None)` 和 `Some(serde_json::Value::Null)` 都表示缺失，无法通过 `required`，匹配 `null` 条件，在 `unique` 中视作相同的键。`Some(false)`、`Some(0)` 和 `Some()` 都满足 `required`。

长度参数必须是非负整数。该约束适用于字符串和集合的 `length`、`min`、`max`、`range`、`gt`、`gte`、`lt`、`lte`，以及集合的 `eq`、`ne`。负长度会在预检时返回 `Error::InvalidRuleExpression`。字符串的 `eq=-1` 仍按字面量匹配 `"-1"`。有符号整数和浮点数仍可使用负数边界。未声明类型的 JSON 字段会在实际类型确定后检查。

对文本字段，`fieldcontains` 和 `fieldexcludes` 要求目标能提供文本。目标缺失或为 `null` 时，前者失败，后者通过。目标存在却不能提供文本时，两者都失败。被校验字段本身缺失时，沿用普通规则的跳过行为。

`required_if`、`required_unless`、`excluded_if`、`excluded_unless` 和 `skip_unless` 支持按文本、布尔值、数值和集合长度匹配。对 `Kind::Time` 或 `Kind::Other`（包括 `IpAddr`），只支持 `null` 条件。其他条件在预检时返回 `Error::InvalidRuleExpression`，即使前面的条件已经能决定匹配结果。

浮点比较、范围和跨字段条件的参数必须在声明精度下为有限数。`ne=NaN`、`lt=inf`、`max=1e999` 会在参数预检时返回 `Error::InvalidRuleExpression`。`1e39` 可以用作 `f64` 的边界，转换成 `f32` 时会溢出。字符串仍然可以按字面量匹配 `"NaN"`。

Equality 规则比较字符串内容，不比较长度。`length` 不允许空参数，也不允许 `exact` 与 `min` / `max` 混用；`length` 和 `range` 会在参数预检阶段拒绝倒置边界。

Choice 类规则会根据字段类型分派，当前支持字符串、有符号整数和无符号整数。
URL 和 URI 使用结构化解析器。`hostname` 遵循 RFC952，`hostname_rfc1123` 允许数字开头。`fqdn` 至少包含两段，最后一段以字母开头。各段均不能以连字符开头或结尾，末尾可以有一个根域点。`api.example.com.` 可以通过，`example-.com` 会失败。
`port` 和 `hostname_port` 中的端口只能使用 ASCII 数字，取值范围为 1 到 65535。CIDR 前缀长度也只能使用 ASCII 数字。允许前导零，`+80` 和 `10.0.0.0/+8` 会校验失败。`uri` 拒绝原始空白字符和控制字符，包括 `#` 之后的片段。空格请使用 `%20` 编码。

`cidr` 接受 IPv4 或 IPv6 address-prefix，`cidrv4` 额外要求 canonical network address。`mac` 支持 6、8、20 octet 链路层地址，`uuid4` / `uuid5` / `uuid7` 的小写规则同时检查 version 和 RFC variant。

### 字符串长度

`length(exact=3,unit=bytes)` 检查 UTF-8 字节数。`length(min=1,max=20,unit=chars)` 检查 Unicode 标量值数量。两种单位都支持最小构建。`unit=graphemes` 按扩展字素簇计数，需开启 `graphemes` 功能。校验器直接读取原文，例如 `"e\u{301}"` 有 3 个字节、2 个标量值和 1 个字素簇。

字符串字段可写 `#[validate(length(max = 80, unit = "bytes"))]`。要校验集合内的每个字符串，用 `dive(...)` 包裹该规则。限制集合元素数量时省略 `unit`。显式指定单位时，自定义 `Value` 需要提供 `Kind::String` 和 `string()`。单位无效、未开启字素簇支持却使用该单位，或已知类型不匹配时，预检返回 `Error::InvalidRuleExpression`。长度超限时，错误参数会保留 `unit`。独立的 `min`、`max` 和 `range` 规则不变。详见[完整示例](usage-manual.zh-CN.md#字符串长度)。

### UUID v7 和时长文本

`uuid7` 属于 `network` 组。它沿用小写十六进制和 8-4-4-4-12 分组格式，按 [RFC 9562](https://www.rfc-editor.org/rfc/rfc9562.html#section-5.7) 检查版本位和变体位。第三组首位须为 `7`，第四组首位须为 `8`、`9`、`a` 或 `b`。不检查时间戳是否接近当前时间。

`duration` 属于 `format` 组。开头的可选正负号作用于整个时长。支持单独的 `0` 或多段带单位的十进制数，单位为 `ns`、`us`、`µs`、`μs`、`ms`、`s`、`m` 和 `h`。小数点后必须有数字，每段都要能精确表示为整数纳秒，总和须在 `i64` 纳秒范围内。`-1h30m`、`.5s` 和 `250ms` 有效。`1d`、`0.1ns`、`1 s` 和 `9223372036854775808ns` 无效。`cron` 的间隔语法保持原样。

两条规则均不接受参数，所属功能组默认开启。若自定义规则或别名已经使用这些名称，需要给扩展改名或关闭对应功能组。

### Cron 表达式

`cron` 检查语法和各字段的取值范围，不推算实际执行日期。

- 五段依次为分钟（0–59）、小时（0–23）、日（1–31）、月（1–12）、星期（0–7）。六段在最前面加秒（0–59），七段再在最后加年份（1970–9999）。
- 支持 `*`、逗号列表、升序范围、正整数步长和不区分大小写的英文月份及星期缩写。例如 `*/15 9-17 * JAN,MAR MON-FRI`。
- 日和星期支持 `?`。日还支持 `L`、`L-2`、`LW`、`15W` 等写法，星期支持 `L`、`6L`、`MON#2` 等写法，`#` 后的序号为 1–5。
- 支持 `@annually`、`@yearly`、`@monthly`、`@weekly`、`@daily`、`@hourly`、`@reboot` 及 `@every 1h30m` 等正时长。时长单位支持 `ns`、`us`、`µs`、`ms`、`s`、`m`、`h`。
