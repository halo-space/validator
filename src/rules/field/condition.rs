use crate::core::{Error, Metadata, Outcome, Registry};
use crate::rules::Handler;
use crate::{Field, Kind, Signature, Value};

#[derive(Clone, Copy, Debug)]
enum Condition {
    RequiredIf,
    RequiredUnless,
    SkipUnless,
    RequiredWith,
    RequiredWithAll,
    RequiredWithout,
    RequiredWithoutAll,
    ExcludedIf,
    ExcludedUnless,
    ExcludedWith,
    ExcludedWithAll,
    ExcludedWithout,
    ExcludedWithoutAll,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Check(Condition);

impl Metadata for Check {
    fn signature(&self) -> Signature {
        match self.0 {
            Condition::RequiredIf
            | Condition::RequiredUnless
            | Condition::SkipUnless
            | Condition::ExcludedIf
            | Condition::ExcludedUnless => Signature::field_pairs("conditions"),
            Condition::RequiredWith
            | Condition::RequiredWithAll
            | Condition::RequiredWithout
            | Condition::RequiredWithoutAll
            | Condition::ExcludedWith
            | Condition::ExcludedWithAll
            | Condition::ExcludedWithout
            | Condition::ExcludedWithoutAll => Signature::field_list("fields"),
        }
    }

    fn validates_none(&self) -> bool {
        true
    }

    fn validate_params(&self, field: &Field<'_>) -> Result<(), Error> {
        if matches!(
            self.0,
            Condition::RequiredIf
                | Condition::RequiredUnless
                | Condition::SkipUnless
                | Condition::ExcludedIf
                | Condition::ExcludedUnless
        ) {
            validate_conditions(field, self.0)?;
        }
        Ok(())
    }
}

impl Check {
    pub(crate) async fn check(&self, field: &Field<'_>) -> Result<Outcome, Error> {
        let required = field.value().required();
        let any_satisfies_required =
            || fields(field).any(|value| value.is_some_and(Value::required));
        let all_satisfy_required = || fields(field).all(|value| value.is_some_and(Value::required));
        let any_fails_required = || fields(field).any(|value| !value.is_some_and(Value::required));
        let all_fail_required = || fields(field).all(|value| !value.is_some_and(Value::required));

        Ok(match self.0 {
            Condition::SkipUnless => {
                if !conditions_match(field, self.0, true)? {
                    return Ok(Outcome::Stop);
                }
                required
            }
            Condition::RequiredIf => !conditions_match(field, self.0, true)? || required,
            Condition::RequiredUnless => conditions_match(field, self.0, false)? || required,
            Condition::RequiredWith => !any_satisfies_required() || required,
            Condition::RequiredWithAll => !all_satisfy_required() || required,
            Condition::RequiredWithout => !any_fails_required() || required,
            Condition::RequiredWithoutAll => !all_fail_required() || required,
            Condition::ExcludedIf => !conditions_match(field, self.0, true)? || !required,
            Condition::ExcludedUnless => conditions_match(field, self.0, false)? || !required,
            Condition::ExcludedWith => !any_satisfies_required() || !required,
            Condition::ExcludedWithAll => !all_satisfy_required() || !required,
            Condition::ExcludedWithout => !any_fails_required() || !required,
            Condition::ExcludedWithoutAll => !all_fail_required() || !required,
        }
        .into())
    }
}

pub(super) fn load(registry: &mut Registry) -> Result<(), Error> {
    for condition in [
        Condition::RequiredIf,
        Condition::RequiredUnless,
        Condition::SkipUnless,
        Condition::RequiredWith,
        Condition::RequiredWithAll,
        Condition::RequiredWithout,
        Condition::RequiredWithoutAll,
        Condition::ExcludedIf,
        Condition::ExcludedUnless,
        Condition::ExcludedWith,
        Condition::ExcludedWithAll,
        Condition::ExcludedWithout,
        Condition::ExcludedWithoutAll,
    ] {
        registry.handler(
            condition.name().into(),
            Handler::Condition(Check(condition)),
        )?;
    }
    Ok(())
}

fn fields<'a>(field: &'a Field<'a>) -> impl Iterator<Item = Option<&'a dyn Value>> + 'a {
    field
        .params()
        .list("fields")
        .into_iter()
        .flatten()
        .map(|name| field.sibling(name))
}

fn validate_conditions(field: &Field<'_>, condition: Condition) -> Result<(), Error> {
    for (name, expected) in field.params().pairs("conditions").into_iter().flatten() {
        Expected::parse(condition, name, field.sibling_kind(name)?, expected)?;
    }
    Ok(())
}

fn conditions_match(field: &Field<'_>, condition: Condition, all: bool) -> Result<bool, Error> {
    let pairs = field.params().pairs("conditions").into_iter().flatten();
    if all {
        for (name, expected) in pairs {
            if !matches_value(condition, name, field.sibling(name), expected)? {
                return Ok(false);
            }
        }
        Ok(true)
    } else {
        for (name, expected) in pairs {
            if matches_value(condition, name, field.sibling(name), expected)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

fn matches_value(
    condition: Condition,
    name: &str,
    value: Option<&dyn Value>,
    expected: &str,
) -> Result<bool, Error> {
    let Some(value) = value else {
        return Ok(false);
    };
    let expected = Expected::parse(condition, name, Some(value.kind()), expected)?;
    Ok(expected.matches(value))
}

// Preflight and execution share one conversion, including the precision
// of float conditions. A dynamic kind can be unknown until a row is read.
enum Expected<'a> {
    Null,
    Unknown,
    Text(&'a str),
    Bool(bool),
    Int(i128),
    Uint(u128),
    Float(f64),
    Length(usize),
}

impl<'a> Expected<'a> {
    fn parse(
        condition: Condition,
        name: &str,
        kind: Option<Kind>,
        expected: &'a str,
    ) -> Result<Self, Error> {
        if expected == "null" {
            return Ok(Self::Null);
        }
        let Some(kind) = kind else {
            return Ok(Self::Unknown);
        };
        let invalid = |ty: &str| Error::InvalidRuleExpression {
            expression: condition.name().to_owned(),
            reason: format!("condition for field '{name}' must be a valid {ty}, got '{expected}'"),
        };
        Ok(match kind {
            Kind::Option => Self::Unknown,
            Kind::String => Self::Text(expected),
            Kind::Bool => Self::Bool(expected.parse().map_err(|_| invalid("boolean"))?),
            Kind::Int(_) => Self::Int(expected.parse().map_err(|_| invalid("int"))?),
            Kind::Uint(_) => Self::Uint(expected.parse().map_err(|_| invalid("uint"))?),
            Kind::Float(precision) => Self::Float(
                precision
                    .limit(expected)
                    .ok_or_else(|| invalid("finite float"))?,
            ),
            Kind::Vec | Kind::Array | Kind::Slice | Kind::Map => {
                Self::Length(expected.parse().map_err(|_| invalid("collection length"))?)
            }
            Kind::Time | Kind::Other => {
                return Err(Error::InvalidRuleExpression {
                    expression: condition.name().to_owned(),
                    reason: format!(
                        "field '{name}' with kind {kind:?} does not support non-null condition values"
                    ),
                });
            }
        })
    }

    fn matches(self, value: &dyn Value) -> bool {
        if value.is_none() {
            return matches!(self, Self::Null);
        }
        match self {
            Self::Null | Self::Unknown => false,
            Self::Text(text) => value.string().is_some_and(|value| value == text),
            Self::Bool(b) => value.boolean() == Some(b),
            Self::Int(n) => value.int() == Some(n),
            Self::Uint(n) => value.uint() == Some(n),
            Self::Float(n) => value.float() == Some(n),
            Self::Length(n) => value.len() == Some(n),
        }
    }
}

impl Condition {
    fn name(self) -> &'static str {
        match self {
            Self::RequiredIf => "required_if",
            Self::RequiredUnless => "required_unless",
            Self::SkipUnless => "skip_unless",
            Self::RequiredWith => "required_with",
            Self::RequiredWithAll => "required_with_all",
            Self::RequiredWithout => "required_without",
            Self::RequiredWithoutAll => "required_without_all",
            Self::ExcludedIf => "excluded_if",
            Self::ExcludedUnless => "excluded_unless",
            Self::ExcludedWith => "excluded_with",
            Self::ExcludedWithAll => "excluded_with_all",
            Self::ExcludedWithout => "excluded_without",
            Self::ExcludedWithoutAll => "excluded_without_all",
        }
    }
}
