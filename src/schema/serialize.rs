//! Check numbers and object keys before JSON conversion loses information.
mod key;
mod object;
mod raw;

use std::collections::HashSet;

use object::{Fields, Object};
use serde::ser::{self, Error as _, Serialize, Serializer};

pub(crate) fn convert<T: Serialize + ?Sized>(data: &T) -> serde_json::Result<serde_json::Value> {
    serde_json::to_value(Checked(data, 0))
}

// Serialization precedes schema traversal. Count wrapper and container
// calls separately from logical object scopes, including undeclared data.
const MAX_FRAMES: usize = 128;

struct Checked<T>(T, usize);

impl<T: Serialize + ?Sized> Serialize for Checked<&T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.1 >= MAX_FRAMES {
            return Err(S::Error::custom(format_args!(
                "serialization exceeds depth limit of {MAX_FRAMES} frames"
            )));
        }
        self.0.serialize(Checked(serializer, self.1 + 1))
    }
}

macro_rules! forward {
    ($($method:ident($($arg:ident: $ty:ty),*)),*) => {$(
        fn $method(self, $($arg: $ty),*) -> Result<Self::Ok, Self::Error> {
            self.0.$method($($arg),*)
        }
    )*};
}

macro_rules! container {
    ($($ty:ident => $method:ident($($arg:ident: $arg_ty:ty),*)),*) => {$(
        type $ty = Checked<S::$ty>;
        fn $method(self, $($arg: $arg_ty),*) -> Result<Self::$ty, Self::Error> {
            self.0.$method($($arg),*).map(|inner| Checked(inner, self.1))
        }
    )*};
}

macro_rules! object {
    ($($ty:ident($keys:ty) => $method:ident($($arg:ident: $arg_ty:ty),*)),*) => {$(
        type $ty = Object<S::$ty, $keys>;
        fn $method(self, $($arg: $arg_ty),*) -> Result<Self::$ty, Self::Error> {
            self.0.$method($($arg),*).map(|inner| Object {
                inner, depth: self.1, keys: Default::default(),
            })
        }
    )*};
}

impl<S: Serializer> Serializer for Checked<S> {
    type Ok = S::Ok;
    type Error = S::Error;

    forward! {
        serialize_bool(v: bool), serialize_char(v: char), serialize_str(v: &str),
        serialize_bytes(v: &[u8]), serialize_none(), serialize_unit(),
        serialize_i8(v: i8), serialize_i16(v: i16), serialize_i32(v: i32), serialize_i64(v: i64), serialize_i128(v: i128),
        serialize_u8(v: u8), serialize_u16(v: u16), serialize_u32(v: u32), serialize_u64(v: u64), serialize_u128(v: u128),
        serialize_unit_struct(name: &'static str),
        serialize_unit_variant(name: &'static str, index: u32, variant: &'static str)
    }

    container! {
        SerializeSeq => serialize_seq(len: Option<usize>),
        SerializeTuple => serialize_tuple(len: usize),
        SerializeTupleStruct => serialize_tuple_struct(name: &'static str, len: usize),
        SerializeTupleVariant => serialize_tuple_variant(name: &'static str, index: u32, variant: &'static str, len: usize)
    }

    object! {
        SerializeMap(HashSet<String>) => serialize_map(len: Option<usize>),
        SerializeStructVariant(Fields) => serialize_struct_variant(name: &'static str, index: u32, variant: &'static str, len: usize)
    }

    type SerializeStruct = raw::Struct<S>;

    fn serialize_struct(
        self,
        name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        raw::Struct::new(self.0, self.1, name, len)
    }

    fn serialize_f32(self, v: f32) -> Result<Self::Ok, Self::Error> {
        if !v.is_finite() {
            return Err(S::Error::custom("non-finite f32"));
        }
        // Use the same decimal as JSON text, without widening the binary approximation.
        let decimal = v.to_string().parse::<f64>().map_err(S::Error::custom)?;
        self.0.serialize_f64(decimal)
    }
    fn serialize_f64(self, v: f64) -> Result<Self::Ok, Self::Error> {
        if !v.is_finite() {
            return Err(S::Error::custom("non-finite f64"));
        }
        self.0.serialize_f64(v)
    }
    fn serialize_some<T: Serialize + ?Sized>(self, v: &T) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_some(&Checked(v, self.1))
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        name: &'static str,
        v: &T,
    ) -> Result<Self::Ok, Self::Error> {
        self.0.serialize_newtype_struct(name, &Checked(v, self.1))
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        name: &'static str,
        index: u32,
        variant: &'static str,
        v: &T,
    ) -> Result<Self::Ok, Self::Error> {
        self.0
            .serialize_newtype_variant(name, index, variant, &Checked(v, self.1))
    }
    fn is_human_readable(&self) -> bool {
        self.0.is_human_readable()
    }
}

macro_rules! compound {
    ($trait:ident, $($method:ident($($arg:ident: $ty:ty),*)),+) => {
        impl<C: ser::$trait> ser::$trait for Checked<C> {
            type Ok = C::Ok;
            type Error = C::Error;
            $(fn $method<T: Serialize + ?Sized>(&mut self, $($arg: $ty,)* v: &T) -> Result<(),Self::Error> {
                self.0.$method($($arg,)* &Checked(v, self.1))
            })+
            fn end(self) -> Result<Self::Ok, Self::Error> { self.0.end() }
        }
    }
}

compound!(SerializeSeq, serialize_element());
compound!(SerializeTuple, serialize_element());
compound!(SerializeTupleStruct, serialize_field());
compound!(SerializeTupleVariant, serialize_field());
