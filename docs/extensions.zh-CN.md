# 扩展能力

[English](extensions.md)

## Alias 规则

Alias 用来给一组规则起名字，适合复用常见校验组合。

```rust
use halo::validator::prelude::*;

#[derive(Debug, Validate)]
struct Account {
    #[validate(alias = "username")]
    name: String,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let account = Account {
        name: "al".to_owned(),
    };

    let error = Validator::new()
        .alias("username", "required,length(min=3,max=20)")?
        .validate(&account)
        .await
        .unwrap_err();

    assert_eq!(error.fields().unwrap().len(), 1);
    Ok(())
}
```

默认内置 alias `iscolor` 可直接使用：

```rust
#[derive(Debug, Validate)]
struct Theme {
    #[validate(alias = "iscolor")]
    color: String,
}
```

Rule 和 Alias 共用同一个名称空间。`.rule(...)` 与 `.alias(...)` 只能注册新名称，不能覆盖内置项或已有项；名称冲突返回 `Error::DuplicateName`。Alias 可以引用其他 Alias，但直接或间接循环引用会返回 `Error::RecursiveAlias`，空 Alias 会被拒绝。多层 Alias 失败时，`rule` 保留最外层 Alias，`reason` 保留实际失败规则。

运行时 Alias 的内容对 derive 宏不可见，因此 derive Alias 不能隐藏 `*_field` 等需要字段访问的规则，应直接在字段属性上写出该规则。Schema 编译执行树时已经拥有字段定义，所以 Schema Alias 可以包含跨字段规则。

## 请求级上下文

`with_context` 接收 `Arc<T>` 并返回共享缓存的新句柄，其中 `T: Send + Sync + 'static`。以下示例中的 `Tenant` 来自请求所属的业务会话。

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

在自定义规则中调用 `field.context::<Tenant>()`，结构体级回调使用 `valid.context::<Tenant>()`。手写 `Validate` 可以从传入的 `validator` 读取相同的数据。没有绑定或类型不匹配时会得到 `None`。规则应明确处理这种情况。

签名、参数预检和编译与请求无关。业务判断放在异步 `check` 中，`validate_params` 的上下文始终为 `None`。即使在绑定后的校验器上调用 `compile`，得到的计划也不包含请求数据。只需在执行前为计划绑定本次上下文。

## 自定义规则

自定义规则实现 `Rule` trait，然后注册到 `Validator` 上。

```rust
use halo::validator::prelude::*;

struct Slug;

impl Rule for Slug {
    async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
        Ok(field
            .value()
            .string()
            .map(|value| {
                value
                    .chars()
                    .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
            })
            .unwrap_or(false))
    }
}

#[derive(Debug, Validate)]
struct Post {
    #[validate(slug)]
    slug: String,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let post = Post {
        slug: "hello-rust".to_owned(),
    };

    Validator::new()
        .rule("slug", Slug)?
        .validate(&post).await?;

    Ok(())
}
```

默认 `Rule::signature()` 是无参数规则。带参数的自定义规则必须显式声明 `Signature`，所有 derive、单值和 Schema 入口都会先按该契约严格绑定参数；未知、缺少、多余或类型不匹配的参数会作为 `Error::InvalidRuleExpression` 返回，不会进入 `check(...)`。

如果参数还有取值语义约束，Rule 应实现 `validate_params(&Field) -> Result<(), Error>`。所有入口都会在 `omitempty`、`Option::None`、alternative 成功或前序规则停止执行之前，递归预检每条 Rule、Alias 和 alternative。这个方法只检查 `Params`、声明类型和字段元数据，不能依赖当前数据值；数据是否通过仍然只由 `check(...)` 判断。

```rust
struct StartsWith;

impl Rule for StartsWith {
    fn signature(&self) -> Signature {
        Signature::text("prefix")
    }

    fn validate_params(&self, field: &Field<'_>) -> Result<(), Error> {
        let prefix = field.params().text("prefix").expect("Signature binds prefix");
        if prefix.is_empty() {
            return Err(Error::InvalidRuleExpression {
                expression: "starts_with".to_owned(),
                reason: "prefix must not be empty".to_owned(),
            });
        }
        Ok(())
    }

    async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
        let Some(prefix) = field.params().text("prefix") else {
            return Ok(false);
        };
        Ok(field
            .value()
            .string()
            .is_some_and(|value| value.starts_with(prefix)))
    }
}
```

注册后可以直接写 `#[validate(starts_with = "post-")]`。列表参数使用 `#[validate(custom("a", "b"))]`，命名参数使用 `#[validate(custom(min = 1, max = 10))]`；最终允许哪种参数形态由该 Rule 的 `Signature` 决定。

`Signature` 支持无参数、单个文本、可选文本、列表、固定命名参数和字段条件对。绑定后的 `Params` 保留结构边界，通过 `text(...)`、`list(...)` 和 `pairs(...)` 读取，不需要按逗号拆分字符串。

自定义单目标跨字段规则统一使用 `*_field` 后缀和显式字段 Signature：

```rust
struct SameField;

impl Rule for SameField {
    fn signature(&self) -> Signature {
        Signature::field("compare")
    }

    async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
        let target = field.params().text("compare").unwrap();
        Ok(field.sibling(target).and_then(Value::string) == field.value().string())
    }
}

#[derive(Validate)]
struct Pair {
    left: String,
    #[validate(same_field = "left")]
    right: String,
}
```

通过 `.rule("same_field", SameField)?` 注册。单值入口没有同级字段，会返回 `MissingFieldContext`；derive 和 Schema 会提供显式声明的目标字段。涉及多个字段的复杂自定义逻辑继续使用 struct-level `check`。

自定义字段规则也可以使用显式语法，不依赖 `_field` 命名约定：

```rust
#[derive(Validate)]
struct Pair {
    left: String,
    #[validate(field(name = "same", target = "left"))]
    right: String,
}
```

默认目标参数名是 `compare`。规则声明 `Signature::field("other")` 时，使用
`#[validate(field(name = "same", param = "other", target = "left"))]`。
`target` 可以直接引用未添加校验注解的字段，也可以写成 `profile.email` 等嵌套路径。
derive 在编译时检查目标路径。

Rule 统一通过异步 `check` 执行，并使用 `Validator::value(...)` 进入单值
校验。所有校验路径都采用默认异步执行模型。
