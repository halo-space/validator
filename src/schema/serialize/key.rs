//! Normalize a map key once, before serde_json can overwrite an earlier entry.
//! Keys share the value serializer’s depth and decimal checks.
use serde::ser::{Error as _, Impossible, Serialize, Serializer};
use serde_json::{Error, Result};

pub(super) struct Key(pub(super) usize);

fn invalid() -> Error {
    Error::custom("key must be a string")
}

macro_rules! scalar {
    ($($method:ident($ty:ty)),* $(,)?) => {$(
        fn $method(self, value: $ty) -> Result<String> {
            Ok(value.to_string())
        }
    )*};
}

macro_rules! unsupported {
    ($($ty:ident => $method:ident($($arg:ty),*)),* $(,)?) => {$(
        type $ty = Impossible<String, Error>;
        fn $method(self, $(_: $arg),*) -> Result<Self::$ty> {
            Err(invalid())
        }
    )*};
}

impl Serializer for Key {
    type Ok = String;
    type Error = Error;

    scalar! {
        serialize_str(&str), serialize_char(char), serialize_bool(bool),
        serialize_i8(i8), serialize_i16(i16), serialize_i32(i32), serialize_i64(i64), serialize_i128(i128),
        serialize_u8(u8), serialize_u16(u16), serialize_u32(u32), serialize_u64(u64), serialize_u128(u128),
    }

    unsupported! {
        SerializeSeq => serialize_seq(Option<usize>),
        SerializeTuple => serialize_tuple(usize),
        SerializeTupleStruct => serialize_tuple_struct(&'static str, usize),
        SerializeTupleVariant => serialize_tuple_variant(&'static str, u32, &'static str, usize),
        SerializeMap => serialize_map(Option<usize>),
        SerializeStruct => serialize_struct(&'static str, usize),
        SerializeStructVariant => serialize_struct_variant(&'static str, u32, &'static str, usize),
    }

    #[inline]
    fn serialize_f32(self, value: f32) -> Result<String> {
        if !value.is_finite() {
            return Err(Error::custom("non-finite f32"));
        }
        super::decimal(value, &mut [0; super::DECIMAL]).map(str::to_owned)
    }

    #[inline]
    fn serialize_f64(self, value: f64) -> Result<String> {
        if !value.is_finite() {
            return Err(Error::custom("non-finite f64"));
        }
        // Write directly into the final key. Reserve space for 17 significant
        // digits, a sign, a decimal point and a signed exponent.
        let mut key = Vec::with_capacity(24);
        serde_json::to_writer(&mut key, &value)?;
        String::from_utf8(key).map_err(Error::custom)
    }

    fn serialize_unit_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
    ) -> Result<String> {
        Ok(variant.to_owned())
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        value: &T,
    ) -> Result<String> {
        value.serialize(Self(super::next(self.0)?))
    }

    fn serialize_bytes(self, _: &[u8]) -> Result<String> {
        Err(invalid())
    }
    fn serialize_unit(self) -> Result<String> {
        Err(invalid())
    }
    fn serialize_unit_struct(self, _: &'static str) -> Result<String> {
        Err(invalid())
    }
    fn serialize_none(self) -> Result<String> {
        Err(invalid())
    }
    fn serialize_some<T: Serialize + ?Sized>(self, _: &T) -> Result<String> {
        Err(invalid())
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: &T,
    ) -> Result<String> {
        Err(invalid())
    }
}
