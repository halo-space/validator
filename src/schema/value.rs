use std::borrow::Cow;

use serde_json::Value as JsonValue;

use crate::core::{Kind, Value as CoreValue};

use super::Type;

pub(super) struct Field<'a> {
    value: Option<&'a JsonValue>,
    ty: Option<Type>,
    counted: bool,
}

impl<'a> Field<'a> {
    pub(super) fn new(value: Option<&'a JsonValue>, ty: Option<Type>) -> Self {
        Self {
            value,
            ty,
            counted: false,
        }
    }

    pub(super) fn counted(self) -> Self {
        Self {
            counted: true,
            ..self
        }
    }

    pub(super) fn raw(&self) -> Option<&'a JsonValue> {
        self.value
    }
}

impl CoreValue for Field<'_> {
    fn kind(&self) -> Kind {
        self.ty
            .map(Type::kind)
            .or_else(|| self.value.map(CoreValue::kind))
            .unwrap_or(Kind::Option)
    }

    fn __input_error(&self) -> Option<crate::Error> {
        self.value.and_then(CoreValue::__input_error)
    }

    fn is_none(&self) -> bool {
        self.value.is_none_or(JsonValue::is_null)
    }

    fn required(&self) -> bool {
        self.value.is_some_and(CoreValue::required)
    }

    fn is_default(&self) -> bool {
        self.value.is_none_or(CoreValue::is_default)
    }

    fn is_empty_value(&self) -> bool {
        self.value.is_none_or(CoreValue::is_empty_value)
    }

    fn string(&self) -> Option<Cow<'_, str>> {
        self.value.and_then(CoreValue::string)
    }

    fn len(&self) -> Option<usize> {
        if self.counted {
            return super::serialize::count(self.value?);
        }
        self.value.and_then(CoreValue::len)
    }

    fn __length_in(&self, min: i128, max: i128) -> bool {
        if self.counted {
            return self
                .len()
                .is_some_and(|n| (min..=max).contains(&(n as i128)));
        }
        self.value.is_some_and(|value| value.__length_in(min, max))
    }

    fn int(&self) -> Option<i128> {
        self.value.and_then(CoreValue::int)
    }

    fn uint(&self) -> Option<u128> {
        self.value.and_then(CoreValue::uint)
    }

    fn number(&self) -> Option<crate::Number> {
        match self.ty {
            Some(Type::Uint) => self.uint().map(crate::Number::Uint),
            Some(Type::Int) => self.int().map(crate::Number::Int),
            _ => self.value.and_then(CoreValue::number),
        }
    }

    fn float(&self) -> Option<f64> {
        self.value.and_then(CoreValue::float)
    }

    fn boolean(&self) -> Option<bool> {
        self.value.and_then(CoreValue::boolean)
    }

    fn array_items(&self) -> Option<Box<dyn Iterator<Item = &dyn CoreValue> + '_>> {
        if self.counted {
            return None;
        }
        self.value.and_then(CoreValue::array_items)
    }

    fn map_values(&self) -> Option<Box<dyn Iterator<Item = &dyn CoreValue> + '_>> {
        self.value.and_then(CoreValue::map_values)
    }
}
