use std::borrow::Cow;

use serde_json::Value as JsonValue;

use super::{FloatKind, IntKind, Kind, Number, UintKind, Value};

impl Value for JsonValue {
    fn kind(&self) -> Kind {
        match self {
            JsonValue::Null => Kind::Option,
            JsonValue::Bool(_) => Kind::Bool,
            JsonValue::Number(number) => {
                if number.as_i64().is_some() {
                    Kind::Int(IntKind::I64)
                } else if number.as_u64().is_some() {
                    Kind::Uint(UintKind::U64)
                } else if number.is_f64() {
                    Kind::Float(FloatKind::F64)
                } else if number.as_u128().is_some() {
                    Kind::Uint(UintKind::U128)
                } else if number.as_i128().is_some() {
                    Kind::Int(IntKind::I128)
                } else {
                    Kind::Other
                }
            }
            JsonValue::String(_) => Kind::String,
            JsonValue::Array(_) => Kind::Vec,
            JsonValue::Object(_) => Kind::Map,
        }
    }

    fn __input_error(&self) -> Option<crate::Error> {
        self.as_number()?;
        (self.kind() == Kind::Other).then(|| crate::Error::InvalidData {
            reason: "JSON number outside the supported i128, u128 or finite f64 range".into(),
        })
    }

    fn is_none(&self) -> bool {
        self.is_null()
    }

    fn required(&self) -> bool {
        match self {
            JsonValue::Null => false,
            JsonValue::Bool(value) => value.required(),
            JsonValue::Number(number) => {
                if let Some(value) = number.as_i128() {
                    value != 0
                } else if let Some(value) = number.as_u128() {
                    value != 0
                } else {
                    number.as_f64() != Some(0.0)
                }
            }
            JsonValue::String(value) => !value.is_empty(),
            JsonValue::Array(value) => !value.is_empty(),
            JsonValue::Object(value) => !value.is_empty(),
        }
    }

    fn is_default(&self) -> bool {
        match self {
            JsonValue::Bool(value) => value.is_default(),
            _ => !self.required(),
        }
    }

    fn is_empty_value(&self) -> bool {
        match self {
            JsonValue::Bool(value) => value.is_empty_value(),
            _ => !self.required(),
        }
    }

    fn string(&self) -> Option<Cow<'_, str>> {
        self.as_str().map(Cow::Borrowed)
    }

    fn len(&self) -> Option<usize> {
        match self {
            JsonValue::String(value) => Some(value.chars().count()),
            JsonValue::Array(value) => Some(value.len()),
            JsonValue::Object(value) => Some(value.len()),
            JsonValue::Null | JsonValue::Bool(_) | JsonValue::Number(_) => None,
        }
    }

    fn __length_in(&self, min: i128, max: i128) -> bool {
        match self {
            JsonValue::String(text) => text.__length_in(min, max),
            _ => self
                .len()
                .is_some_and(|n| (min..=max).contains(&(n as i128))),
        }
    }

    fn int(&self) -> Option<i128> {
        self.as_number()?.as_i128()
    }

    fn uint(&self) -> Option<u128> {
        self.as_number()?.as_u128()
    }

    fn float(&self) -> Option<f64> {
        // Preserve explicit float access for previously supported JSON
        // scalars. Wide integer keys must never fall back to a rounded f64.
        let number = self.as_number()?;
        if number.is_i64() || number.is_u64() || number.is_f64() {
            number.as_f64()
        } else {
            None
        }
    }

    fn number(&self) -> Option<Number> {
        // as_i128 can also read a u64 above i64::MAX. Keep the public
        // representation consistent with kind() for these values.
        match self.kind() {
            Kind::Int(_) => self.int().map(Number::Int),
            Kind::Uint(_) => self.uint().map(Number::Uint),
            Kind::Float(_) => self.as_f64().map(Number::Float),
            _ => None,
        }
    }

    fn boolean(&self) -> Option<bool> {
        self.as_bool()
    }

    fn array_items(&self) -> Option<Box<dyn Iterator<Item = &dyn Value> + '_>> {
        self.as_array().map(|items| {
            Box::new(items.iter().map(|item| item as &dyn Value))
                as Box<dyn Iterator<Item = &dyn Value>>
        })
    }

    fn map_values(&self) -> Option<Box<dyn Iterator<Item = &dyn Value> + '_>> {
        self.as_object().map(|object| {
            Box::new(object.values().map(|value| value as &dyn Value))
                as Box<dyn Iterator<Item = &dyn Value>>
        })
    }
}
