use std::borrow::Cow;
use std::time::SystemTime;

use super::{FloatKind, IntKind, Kind, UintKind, Value};

impl<T: Value> Value for Option<T> {
    fn kind(&self) -> Kind {
        self.as_ref().map_or(Kind::Option, Value::kind)
    }

    fn declared_kind() -> Option<Kind> {
        T::declared_kind()
    }

    fn __input_error(&self) -> Option<crate::Error> {
        self.as_ref().and_then(Value::__input_error)
    }

    fn is_none(&self) -> bool {
        self.as_ref().is_none_or(Value::is_none)
    }

    fn required(&self) -> bool {
        // A present optional may hold JSON null or another absent option.
        // Zero, false and empty strings still count as present.
        !Value::is_none(self)
    }

    fn is_default(&self) -> bool {
        self.as_ref().is_none_or(Value::is_default)
    }

    fn is_empty_value(&self) -> bool {
        self.as_ref().is_none_or(Value::is_empty_value)
    }

    #[cfg(feature = "network")]
    fn __ip(&self) -> Option<std::net::IpAddr> {
        self.as_ref().and_then(Value::__ip)
    }

    fn string(&self) -> Option<Cow<'_, str>> {
        self.as_ref().and_then(Value::string)
    }

    fn len(&self) -> Option<usize> {
        self.as_ref().and_then(Value::len)
    }

    fn __length_in(&self, min: i128, max: i128) -> bool {
        self.as_ref()
            .is_some_and(|value| value.__length_in(min, max))
    }

    fn int(&self) -> Option<i128> {
        self.as_ref().and_then(Value::int)
    }

    fn uint(&self) -> Option<u128> {
        self.as_ref().and_then(Value::uint)
    }

    fn number(&self) -> Option<super::Number> {
        self.as_ref().and_then(Value::number)
    }

    fn float(&self) -> Option<f64> {
        self.as_ref().and_then(Value::float)
    }

    fn boolean(&self) -> Option<bool> {
        self.as_ref().and_then(Value::boolean)
    }

    fn time(&self) -> Option<SystemTime> {
        self.as_ref().and_then(Value::time)
    }

    fn array_items(&self) -> Option<Box<dyn Iterator<Item = &dyn Value> + '_>> {
        self.as_ref().and_then(Value::array_items)
    }

    fn map_values(&self) -> Option<Box<dyn Iterator<Item = &dyn Value> + '_>> {
        self.as_ref().and_then(Value::map_values)
    }
}

// Each Unicode scalar occupies 1..=4 bytes. Only count when the possible
// lengths overlap a boundary. The standard count scans both bounds once.
fn length_in(text: &str, min: i128, max: i128) -> bool {
    let shortest = text.len().div_ceil(4) as i128;
    let longest = text.len() as i128;
    if longest < min || shortest > max {
        return false;
    }
    (shortest >= min && longest <= max) || (min..=max).contains(&(text.chars().count() as i128))
}

impl Value for String {
    fn kind(&self) -> Kind {
        Kind::String
    }

    fn declared_kind() -> Option<Kind> {
        Some(Kind::String)
    }

    fn required(&self) -> bool {
        !self.as_str().is_empty()
    }

    fn string(&self) -> Option<Cow<'_, str>> {
        Some(Cow::Borrowed(self.as_str()))
    }

    fn len(&self) -> Option<usize> {
        Some(self.chars().count())
    }

    fn __length_in(&self, min: i128, max: i128) -> bool {
        length_in(self, min, max)
    }
}

impl Value for str {
    fn kind(&self) -> Kind {
        Kind::String
    }

    fn required(&self) -> bool {
        !str::is_empty(self)
    }

    fn string(&self) -> Option<Cow<'_, str>> {
        Some(Cow::Borrowed(self))
    }

    fn len(&self) -> Option<usize> {
        Some(self.chars().count())
    }

    fn __length_in(&self, min: i128, max: i128) -> bool {
        length_in(self, min, max)
    }
}

impl Value for &str {
    fn kind(&self) -> Kind {
        Kind::String
    }

    fn declared_kind() -> Option<Kind> {
        Some(Kind::String)
    }

    fn required(&self) -> bool {
        !str::is_empty(self)
    }

    fn string(&self) -> Option<Cow<'_, str>> {
        Some(Cow::Borrowed(*self))
    }

    fn len(&self) -> Option<usize> {
        Some(self.chars().count())
    }

    fn __length_in(&self, min: i128, max: i128) -> bool {
        length_in(self, min, max)
    }
}

impl Value for bool {
    fn kind(&self) -> Kind {
        Kind::Bool
    }

    fn declared_kind() -> Option<Kind> {
        Some(Kind::Bool)
    }

    fn required(&self) -> bool {
        true
    }

    fn is_default(&self) -> bool {
        !*self
    }

    fn is_empty_value(&self) -> bool {
        !*self
    }

    fn boolean(&self) -> Option<bool> {
        Some(*self)
    }
}

macro_rules! impl_signed_value {
    ($($ty:ty => $kind:ident),* $(,)?) => {
        $(
            impl Value for $ty {
                fn kind(&self) -> Kind {
                    Kind::Int(IntKind::$kind)
                }

                fn declared_kind() -> Option<Kind> {
                    Some(Kind::Int(IntKind::$kind))
                }

                fn required(&self) -> bool {
                    *self != 0
                }

                fn int(&self) -> Option<i128> {
                    Some(*self as i128)
                }
            }
        )*
    };
}

macro_rules! impl_unsigned_value {
    ($($ty:ty => $kind:ident),* $(,)?) => {
        $(
            impl Value for $ty {
                fn kind(&self) -> Kind {
                    Kind::Uint(UintKind::$kind)
                }

                fn declared_kind() -> Option<Kind> {
                    Some(Kind::Uint(UintKind::$kind))
                }

                fn required(&self) -> bool {
                    *self != 0
                }

                fn uint(&self) -> Option<u128> {
                    Some(*self as u128)
                }
            }
        )*
    };
}

impl_signed_value!(
    i8 => I8,
    i16 => I16,
    i32 => I32,
    i64 => I64,
    i128 => I128,
    isize => Isize,
);

impl_unsigned_value!(
    u8 => U8,
    u16 => U16,
    u32 => U32,
    u64 => U64,
    u128 => U128,
    usize => Usize,
);

impl Value for f32 {
    fn kind(&self) -> Kind {
        Kind::Float(FloatKind::F32)
    }

    fn declared_kind() -> Option<Kind> {
        Some(Kind::Float(FloatKind::F32))
    }

    fn required(&self) -> bool {
        *self != 0.0
    }

    fn float(&self) -> Option<f64> {
        Some(*self as f64)
    }
}

impl Value for f64 {
    fn kind(&self) -> Kind {
        Kind::Float(FloatKind::F64)
    }

    fn declared_kind() -> Option<Kind> {
        Some(Kind::Float(FloatKind::F64))
    }

    fn required(&self) -> bool {
        *self != 0.0
    }

    fn float(&self) -> Option<f64> {
        Some(*self)
    }
}

impl Value for SystemTime {
    fn kind(&self) -> Kind {
        Kind::Time
    }

    fn declared_kind() -> Option<Kind> {
        Some(Kind::Time)
    }

    fn required(&self) -> bool {
        true
    }

    fn time(&self) -> Option<SystemTime> {
        Some(*self)
    }
}
