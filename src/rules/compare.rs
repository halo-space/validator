mod eq;
mod eq_ignore_case;
mod gt;
mod gte;
mod lt;
mod lte;
mod ne;
mod ne_ignore_case;

use std::cmp::Ordering;

use crate::{Error, Field, FloatKind, Kind};

pub(super) use eq::Eq;
pub(super) use eq_ignore_case::EqIgnoreCase;
pub(super) use gt::Gt;
pub(super) use gte::Gte;
pub(super) use lt::Lt;
pub(super) use lte::Lte;
pub(super) use ne::Ne;
pub(super) use ne_ignore_case::NeIgnoreCase;

#[derive(Clone, Copy, Debug)]
pub(super) enum Relation {
    Eq,
    Gt,
    Gte,
    Lt,
    Lte,
}

// Count Unicode scalars once for both bounds. Never retain an input's
// length on the compiled plan, which can be shared across concurrent calls.
pub(super) fn within(field: &Field<'_>) -> Result<bool, Error> {
    match field.value().kind() {
        Kind::String | Kind::Vec | Kind::Array | Kind::Slice | Kind::Map => {
            let min = signed_limit(field, "min")?;
            let max = signed_limit(field, "max")?;
            Ok(field.value().__length_in(min, max))
        }
        _ => Ok(satisfies(field, "min", Relation::Gte)? && satisfies(field, "max", Relation::Lte)?),
    }
}

pub(super) fn equals(field: &Field<'_>) -> Result<bool, Error> {
    equality(field, "eq")
}

pub(super) fn not_equals(field: &Field<'_>) -> Result<bool, Error> {
    equality(field, "ne").map(|equal| !equal)
}

fn equality(field: &Field<'_>, rule: &str) -> Result<bool, Error> {
    if field.value().kind() == Kind::Time {
        return Err(invalid_time_equality(rule));
    }

    value_equals(
        field,
        field
            .params()
            .text("value")
            .ok_or_else(|| missing_limit("value"))?,
    )
}

pub(super) fn validate_equality(field: &Field<'_>, rule: &str) -> Result<(), Error> {
    let value = field.params().text("value");
    match field.value().kind() {
        Kind::Time => {
            if let Some(value) = value {
                Err(invalid_time_parameter("value", value))
            } else {
                Err(invalid_time_equality(rule))
            }
        }
        Kind::String | Kind::Option => value.map_or_else(
            || {
                Err(Error::InvalidRuleExpression {
                    expression: rule.to_owned(),
                    reason: "rule requires exactly one 'value' parameter".to_owned(),
                })
            },
            |_| Ok(()),
        ),
        Kind::Bool => parse_limit("value", value, |value| value.parse::<bool>(), "boolean"),
        Kind::Vec | Kind::Array | Kind::Slice | Kind::Map => validate_length(field, "value"),
        Kind::Int(_) => signed_limit(field, "value").map(|_| ()),
        Kind::Uint(_) => unsigned_limit(field, "value").map(|_| ()),
        Kind::Float(FloatKind::F32) => f32_limit(field, "value").map(|_| ()),
        Kind::Float(FloatKind::F64) => f64_limit(field, "value").map(|_| ()),
        Kind::Other => Err(invalid_kind("value", field.value().kind())),
    }
}

pub(super) fn validate_satisfies(field: &Field<'_>, name: &str) -> Result<(), Error> {
    let value = field.params().text(name);
    match field.value().kind() {
        Kind::Time => match value {
            Some(value) => Err(invalid_time_parameter(name, value)),
            None if name == "value" => Ok(()),
            None => Err(missing_limit(name)),
        },
        Kind::String | Kind::Vec | Kind::Array | Kind::Slice | Kind::Map => {
            validate_length(field, name)
        }
        Kind::Int(_) => signed_limit(field, name).map(|_| ()),
        Kind::Uint(_) => unsigned_limit(field, name).map(|_| ()),
        Kind::Float(FloatKind::F32) => f32_limit(field, name).map(|_| ()),
        Kind::Float(FloatKind::F64) => f64_limit(field, name).map(|_| ()),
        Kind::Option => {
            let Some(value) = value else {
                return Ok(());
            };
            if field
                .params()
                .limits(name)
                .is_some_and(|v| v.signed.is_some() || v.unsigned.is_some() || v.double.is_some())
            {
                Ok(())
            } else {
                Err(invalid_limit(name, value, "number"))
            }
        }
        Kind::Bool | Kind::Other => Err(invalid_kind(name, field.value().kind())),
    }
}

pub(super) fn validate_bounds(field: &Field<'_>, rule: &str) -> Result<(), Error> {
    let min = field
        .params()
        .text("min")
        .ok_or_else(|| missing_limit("min"))?;
    let max = field
        .params()
        .text("max")
        .ok_or_else(|| missing_limit("max"))?;
    let ordered = match field.value().kind() {
        Kind::String | Kind::Vec | Kind::Array | Kind::Slice | Kind::Map | Kind::Int(_) => {
            signed_limit(field, "min")? <= signed_limit(field, "max")?
        }
        Kind::Uint(_) => unsigned_limit(field, "min")? <= unsigned_limit(field, "max")?,
        Kind::Float(FloatKind::F32) => f32_limit(field, "min")? <= f32_limit(field, "max")?,
        Kind::Float(FloatKind::F64) => f64_limit(field, "min")? <= f64_limit(field, "max")?,
        Kind::Option => unknown_bounds_are_ordered(field)?,
        Kind::Bool | Kind::Time | Kind::Other => {
            return Err(invalid_kind("min", field.value().kind()));
        }
    };

    if ordered {
        Ok(())
    } else {
        Err(Error::InvalidRuleExpression {
            expression: rule.to_owned(),
            reason: format!("minimum '{min}' must not be greater than maximum '{max}'"),
        })
    }
}

fn unknown_bounds_are_ordered(field: &Field<'_>) -> Result<bool, Error> {
    let min = field
        .params()
        .limits("min")
        .ok_or_else(|| missing_limit("min"))?;
    let max = field
        .params()
        .limits("max")
        .ok_or_else(|| missing_limit("max"))?;
    if let (Some(a), Some(b)) = (min.signed, max.signed) {
        return Ok(a <= b);
    }
    if let (Some(a), Some(b)) = (min.unsigned, max.unsigned) {
        return Ok(a <= b);
    }
    Ok(matches!((min.double,max.double),(Some(a),Some(b)) if a<=b))
}

fn parse_limit<T, E>(
    name: &str,
    value: Option<&str>,
    parse: impl FnOnce(&str) -> Result<T, E>,
    expected: &str,
) -> Result<(), Error> {
    let value = value.ok_or_else(|| missing_limit(name))?;
    parse(value)
        .map(|_| ())
        .map_err(|_| invalid_limit(name, value, expected))
}

fn missing_limit(name: &str) -> Error {
    Error::InvalidRuleExpression {
        expression: name.to_owned(),
        reason: format!("rule requires exactly one '{name}' parameter for this field type"),
    }
}

fn value_equals(field: &Field<'_>, limit: &str) -> Result<bool, Error> {
    match field.value().kind() {
        Kind::String => field
            .value()
            .string()
            .map(|value| value == limit)
            .ok_or_else(|| invalid_kind("value", field.value().kind())),
        Kind::Bool => {
            let limit = limit
                .parse::<bool>()
                .map_err(|_| invalid_limit("value", limit, "boolean"))?;
            field
                .value()
                .boolean()
                .map(|value| value == limit)
                .ok_or_else(|| invalid_kind("value", field.value().kind()))
        }
        Kind::Vec | Kind::Array | Kind::Slice | Kind::Map => {
            let limit = signed_limit(field, "value")?;
            field
                .value()
                .len()
                .map(|length| length as i128 == limit)
                .ok_or_else(|| invalid_kind("value", field.value().kind()))
        }
        Kind::Int(_) => {
            let limit = signed_limit(field, "value")?;
            field
                .value()
                .int()
                .map(|value| value == limit)
                .ok_or_else(|| invalid_kind("value", field.value().kind()))
        }
        Kind::Uint(_) => {
            let limit = unsigned_limit(field, "value")?;
            field
                .value()
                .uint()
                .map(|value| value == limit)
                .ok_or_else(|| invalid_kind("value", field.value().kind()))
        }
        Kind::Float(FloatKind::F32) => {
            let limit = f32_limit(field, "value")?;
            field
                .value()
                .float()
                .map(|value| value == limit)
                .ok_or_else(|| invalid_kind("value", field.value().kind()))
        }
        Kind::Float(FloatKind::F64) => {
            let limit = f64_limit(field, "value")?;
            field
                .value()
                .float()
                .map(|value| value == limit)
                .ok_or_else(|| invalid_kind("value", field.value().kind()))
        }
        Kind::Option | Kind::Time | Kind::Other => Err(invalid_kind("value", field.value().kind())),
    }
}

pub(super) fn satisfies(field: &Field<'_>, name: &str, relation: Relation) -> Result<bool, Error> {
    match field.value().kind() {
        Kind::String | Kind::Vec | Kind::Array | Kind::Slice | Kind::Map => {
            let limit = signed_limit(field, name)?;
            let (min, max) = match relation {
                Relation::Eq => (limit, limit),
                Relation::Gt => (limit.saturating_add(1), i128::MAX),
                Relation::Gte => (limit, i128::MAX),
                Relation::Lt => (i128::MIN, limit.saturating_sub(1)),
                Relation::Lte => (i128::MIN, limit),
            };
            Ok(field.value().__length_in(min, max))
        }
        Kind::Int(_) => {
            let limit = signed_limit(field, name)?;
            Ok(field
                .value()
                .int()
                .is_some_and(|value| signed_satisfies(value, limit, relation)))
        }
        Kind::Uint(_) => {
            let limit = unsigned_limit(field, name)?;
            Ok(field
                .value()
                .uint()
                .is_some_and(|value| unsigned_satisfies(value, limit, relation)))
        }
        Kind::Float(FloatKind::F32) => {
            let limit = f32_limit(field, name)?;
            Ok(field
                .value()
                .float()
                .is_some_and(|value| float_satisfies(value, limit, relation)))
        }
        Kind::Float(FloatKind::F64) => {
            let limit = f64_limit(field, name)?;
            Ok(field
                .value()
                .float()
                .is_some_and(|value| float_satisfies(value, limit, relation)))
        }
        Kind::Time => match field.params().text(name) {
            Some(limit) => Err(invalid_time_parameter(name, limit)),
            None => Ok(name == "value" && time_satisfies_now(field, relation)),
        },
        kind => Err(invalid_kind(name, kind)),
    }
}

fn time_satisfies_now(field: &Field<'_>, relation: Relation) -> bool {
    field
        .value()
        .time()
        .and_then(|value| value.partial_cmp(&field.now()))
        .is_some_and(|ordering| ordering_satisfies(ordering, relation))
}

fn signed_satisfies(value: i128, limit: i128, relation: Relation) -> bool {
    ordering_satisfies(value.cmp(&limit), relation)
}

fn unsigned_satisfies(value: u128, limit: u128, relation: Relation) -> bool {
    ordering_satisfies(value.cmp(&limit), relation)
}

fn float_satisfies(value: f64, limit: f64, relation: Relation) -> bool {
    value
        .partial_cmp(&limit)
        .is_some_and(|ordering| ordering_satisfies(ordering, relation))
}

fn ordering_satisfies(ordering: Ordering, relation: Relation) -> bool {
    match relation {
        Relation::Eq => ordering == Ordering::Equal,
        Relation::Gt => ordering == Ordering::Greater,
        Relation::Gte => matches!(ordering, Ordering::Greater | Ordering::Equal),
        Relation::Lt => ordering == Ordering::Less,
        Relation::Lte => matches!(ordering, Ordering::Less | Ordering::Equal),
    }
}

// Validate the domain during typed preflight, without changing the shared
// parsed limit. A dynamic plan may see an integer on the next call.
fn validate_length(field: &Field<'_>, name: &str) -> Result<(), Error> {
    if signed_limit(field, name)? < 0 {
        return Err(invalid_limit(
            name,
            field.params().text(name).unwrap_or_default(),
            "non-negative length",
        ));
    }
    Ok(())
}

fn signed_limit(field: &Field<'_>, name: &str) -> Result<i128, Error> {
    field
        .params()
        .limits(name)
        .ok_or_else(|| missing_limit(name))?
        .signed
        .ok_or_else(|| invalid_limit(name, field.params().text(name).unwrap_or_default(), "int"))
}

fn unsigned_limit(field: &Field<'_>, name: &str) -> Result<u128, Error> {
    field
        .params()
        .limits(name)
        .ok_or_else(|| missing_limit(name))?
        .unsigned
        .ok_or_else(|| invalid_limit(name, field.params().text(name).unwrap_or_default(), "uint"))
}

fn f32_limit(field: &Field<'_>, name: &str) -> Result<f64, Error> {
    field
        .params()
        .limits(name)
        .ok_or_else(|| missing_limit(name))?
        .single
        .ok_or_else(|| invalid_limit(name, field.params().text(name).unwrap_or_default(), "f32"))
}

fn f64_limit(field: &Field<'_>, name: &str) -> Result<f64, Error> {
    field
        .params()
        .limits(name)
        .ok_or_else(|| missing_limit(name))?
        .double
        .ok_or_else(|| invalid_limit(name, field.params().text(name).unwrap_or_default(), "f64"))
}

fn invalid_limit(name: &str, value: &str, expected: &str) -> Error {
    Error::InvalidRuleExpression {
        expression: format!("{name}={value}"),
        reason: format!("parameter '{name}' must be a valid {expected}"),
    }
}

fn invalid_kind(name: &str, kind: Kind) -> Error {
    Error::InvalidRuleExpression {
        expression: name.to_owned(),
        reason: format!("field kind {kind:?} does not support this comparison"),
    }
}

fn invalid_time_parameter(name: &str, value: &str) -> Error {
    Error::InvalidRuleExpression {
        expression: format!("{name}={value}"),
        reason: "SystemTime comparison does not support literal parameters; use lt/lte/gt/gte without a value or compare two fields with *_field".to_owned(),
    }
}

fn invalid_time_equality(rule: &str) -> Error {
    Error::InvalidRuleExpression {
        expression: rule.to_owned(),
        reason: "SystemTime eq/ne against the current time is unsupported; use eq_field/ne_field for time equality".to_owned(),
    }
}
