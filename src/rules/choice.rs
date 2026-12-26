mod none_of;
mod none_of_ci;
mod one_of;
mod one_of_ci;

use crate::{Field, Kind};

pub(super) use none_of::NoneOf;
pub(super) use none_of_ci::NoneOfCi;
pub(super) use one_of::OneOf;
pub(super) use one_of_ci::OneOfCi;

enum Choices<'a> {
    Signed(&'a [i128]),
    Unsigned(&'a [u128]),
    Text,
}

fn choices<'a>(field: &'a Field<'_>, rule: &str) -> Result<Choices<'a>, crate::Error> {
    let params = field.params();
    let missing = || invalid(rule, "rule requires 'values' parameters");
    let bad = |candidate: &str, kind: &str| {
        invalid(
            rule,
            format!("candidate '{candidate}' must be a valid {kind}"),
        )
    };
    match field.value().kind() {
        Kind::Int(_) => params
            .signed("values")
            .ok_or_else(missing)?
            .map(Choices::Signed)
            .map_err(|candidate| bad(candidate, "int")),
        Kind::Uint(_) => params
            .unsigned("values")
            .ok_or_else(missing)?
            .map(Choices::Unsigned)
            .map_err(|candidate| bad(candidate, "uint")),
        _ => params
            .list("values")
            .map(|_| Choices::Text)
            .ok_or_else(missing),
    }
}

fn validate(field: &Field<'_>, rule: &str) -> Result<(), crate::Error> {
    choices(field, rule).map(|_| ())
}

fn contains(field: &Field<'_>, rule: &str) -> Result<Option<bool>, crate::Error> {
    let value = field.value();
    if value.kind() == Kind::String {
        return Ok(value
            .string()
            .and_then(|s| field.params().contains_exact("values", &s)));
    }
    Ok(match choices(field, rule)? {
        Choices::Signed(values) => value.int().map(|n| values.binary_search(&n).is_ok()),
        Choices::Unsigned(values) => value.uint().map(|n| values.binary_search(&n).is_ok()),
        Choices::Text => None,
    })
}

fn contains_ignore_case(field: &Field<'_>, rule: &str) -> Result<Option<bool>, crate::Error> {
    // Case folding only applies to text. Keep numeric comparisons exact
    // and share the same candidate index as oneof and noneof.
    if matches!(field.value().kind(), Kind::Int(_) | Kind::Uint(_)) {
        return contains(field, rule);
    }
    Ok(field
        .value()
        .string()
        .and_then(|value| field.params().contains_ignore_case("values", &value)))
}

fn invalid(rule: &str, reason: impl Into<String>) -> crate::Error {
    crate::Error::InvalidRuleExpression {
        expression: rule.to_owned(),
        reason: reason.into(),
    }
}
