# Error Model

[中文](errors.zh-CN.md)

## Error Reporting

All public validation entry points return `Error`. Validation failures use
`Error::Failed(Vec<FieldError>)`; configuration errors use other `Error`
variants for unknown rules, duplicate names, invalid parameters, missing field
context, recursive aliases, invalid schemas, or invalid data.
Configuration preflight always completes before data-dependent rule flow, so
invalid parameters are returned even for absent, empty, or otherwise skipped
values.

`FieldError::code()` returns the stable machine-readable rule code for API and
logging adapters. `rule()` remains the display rule name, including an outer
Alias when present.

With `fail_fast(true)`, `Error::Failed` contains the first selected failure.
Later struct fields skip preflight. See [stopping at the first error](guide.md#stopping-at-the-first-error).

| Variant | Meaning |
| --- | --- |
| `Failed` | One or more fields failed validation. |
| `UnknownRule` | A runtime expression or alias references an unregistered rule. |
| `UnknownField` | A selector or struct-level error references an undeclared root field. |
| `InvalidRuleExpression` | Rule syntax, parameter shape, or parameter semantics are invalid. |
| `InvalidRuleName`, `InvalidAliasName` | A registered name contains unsupported characters. |
| `DuplicateName` | A rule, alias, or reserved control name is already registered. |
| `MissingFieldContext` | A field-aware rule was used by direct value validation. |
| `RecursiveAlias` | Alias expansion encountered a cycle. |
| `MissingSchema` | Schema validation was requested without a configured schema. |
| `InvalidSchema` | A Schema resource is malformed or internally inconsistent. |
| `InvalidData` | Serialization or locale resource parsing failed. |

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

Each `FieldError` exposes:

- `namespace`
- `struct_namespace`
- `field`
- `struct_field`
- `kind`
- `rule`
- `reason`
- `params`

## Field names and error paths

Suppose `User.profile` uses `#[validate(nested)]` and its child uses `#[serde(rename_all = "camelCase")]`.

| Method | Nested | With `#[serde(flatten)]` on `profile` |
| --- | --- | --- |
| `field()` | `userName` | `userName` |
| `struct_field()` | `user_name` | `user_name` |
| `namespace()` | `profile.userName` | `userName` |
| `struct_namespace()` | `User.profile.user_name` | `User.profile.user_name` |

A field-level `rename` overrides `rename_all`. Both use the serialization direction. Deserialize-only names and aliases have no effect. The attributes work with `Validate` alone. Paths through a struct with a serialization rename or flatten omit the root type. Other paths retain the original Rust spelling. Array indices and ordinary map keys stay in place. Empty names and names containing path delimiters use JSON quoting, such as `["a.b"]`.

Use Rust names in `partial`, `except`, `filter`, sibling references and `valid.field(...)`. Parameters retain their original values. Both `Field` and `FieldError` expose the two names. Fields marked `skip` or `skip_serializing` still run their rules and keep Rust diagnostics, as do errors on the flattened wrapper itself.

A custom rule on an array element sees the same full Rust path as the returned error, such as `Order.places[1].line`. With `dive(keys(nested), values(nested))`, each side uses its own Serde names. If a parent callback supplies a path through a map with two nested sides, the suffix keeps its Rust spelling because the selector alone cannot identify the side.

### Flattening and collisions

Pair `#[serde(flatten)]` with `#[validate(nested)]` for a nested record. Duplicate serialized names in one object, including statically known flattened fields, fail compilation. Optional and conditionally serialized fields reserve their declared names.

A struct reserves its `#[serde(tag = "kind")]` key when flattened. For an enum with a tag and a content key, a unit variant emits only the tag. Both `Empty {}` and `Tuple()` reserve the content key as well. A collision with a parent field returns `Error::InvalidData`.

Flattened `BTreeMap` and `HashMap` keys use their `Display` text. Entering the record checks these maps for collisions before running rules, even for a partial selection. Duplicate keys return `Error::InvalidData`. This requires scanning the flattened maps. Ordinary maps retain selective lookup.

For opaque objects without `nested`, keys without a visible `Display` implementation, or custom serialization, use a bound schema and `check_serde` to check the actual output keys.
