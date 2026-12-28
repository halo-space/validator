//! Project Serde events onto the compiled tree in a single traversal.
//! Discarding a value suppresses storage, never its input checks.
mod key;
mod object;
mod raw;
mod sequence;

use serde::ser::{Error as _, Serialize, Serializer};
use serde_json::{Error, Result, Value, value::Serializer as Json};

use super::Entries;
use super::compile::{Node, Projection, Scope};
use object::{Object, Record};
use sequence::Sequence;
pub(super) use sequence::{Buffer, count};

// Count wrapper and container calls separately from logical schema scopes.
const MAX_FRAMES: usize = 128;

pub(super) fn convert<T: Serialize + ?Sized>(data: &T, root: &Scope) -> Result<Value> {
    Output {
        plan: Plan::Object(root),
        depth: 0,
    }
    .write(data)
}

#[derive(Clone, Copy)]
pub(super) enum Plan<'a> {
    Full,
    Object(&'a Scope),
    Array(&'a Scope),
    Items(&'a Node),
    Count,
    Discard,
    // Preserve the key of an undeclared field for a later validation error.
    Unknown,
}

impl<'a> Plan<'a> {
    pub(super) fn contents(self) -> Self {
        if matches!(self, Self::Unknown) {
            Self::Discard
        } else {
            self
        }
    }

    pub(super) fn keep(self) -> bool {
        !matches!(self, Self::Discard)
    }

    #[inline(always)]
    pub(super) fn field(self, key: &str) -> Self {
        let scope = match self {
            Self::Object(scope) => scope,
            // A map supplied in place of an array must keep its keys for
            // sibling presence and length checks until the type error is emitted.
            Self::Count | Self::Items(_) => return Self::Full,
            _ => return self,
        };
        // Most rows have a handful of fields. Equality can reject different
        // lengths immediately, without ordering each pair of names.
        let fields = &scope.fields;
        let found = if fields.len() <= 8 {
            fields.iter().find(|(name, _)| name == key)
        } else {
            fields
                .binary_search_by(|(name, _)| name.as_str().cmp(key))
                .ok()
                .map(|i| &fields[i])
        };
        let Some((_, node)) = found else {
            return if scope.strict {
                Self::Unknown
            } else {
                Self::Discard
            };
        };
        Self::node(node)
    }

    fn node(node: &'a Node) -> Self {
        match node.projection {
            Projection::Items => {
                let Some(Entries::Array(item)) = node.entries.as_deref() else {
                    unreachable!("compiled array item")
                };
                Self::Items(item)
            }
            Projection::Count => Self::Count,
            Projection::Full => Self::Full,
            Projection::Fields => {
                let children = node.children.declared().expect("compiled child fields");
                if node.ty == Some(super::Type::Array) {
                    Self::Array(children)
                } else {
                    Self::Object(children)
                }
            }
        }
    }

    pub(super) fn item(self) -> Self {
        match self {
            Self::Array(scope) => Self::Object(scope),
            Self::Items(item) => Self::node(item),
            Self::Count | Self::Discard => Self::Discard,
            _ => Self::Full,
        }
    }
}

#[derive(Clone, Copy)]
struct Output<'a> {
    plan: Plan<'a>,
    depth: usize,
}

fn next(depth: usize) -> Result<usize> {
    if depth >= MAX_FRAMES {
        return Err(Error::custom(format_args!(
            "serialization exceeds depth limit of {MAX_FRAMES} frames"
        )));
    }
    Ok(depth + 1)
}

// A finite f32 needs at most nine significant digits. Leave room for
// the sign, decimal point, leading zeros and exponent in the JSON form.
const DECIMAL: usize = 32;

#[inline]
fn decimal(value: f32, buffer: &mut [u8; DECIMAL]) -> Result<&str> {
    // Display can round decimal ties differently. Preserve the JSON encoder's
    // original f32 spelling, including its exponent thresholds for map keys.
    let mut rest = &mut buffer[..];
    serde_json::to_writer(&mut rest, &value)?;
    let len = DECIMAL - rest.len();
    std::str::from_utf8(&buffer[..len]).map_err(Error::custom)
}

impl<'a> Output<'a> {
    #[inline]
    fn write<T: Serialize + ?Sized>(self, value: &T) -> Result<Value> {
        value.serialize(Self {
            plan: self.plan.contents(),
            depth: next(self.depth)?,
        })
    }

    #[inline(always)]
    fn field(self, name: &str) -> Self {
        Self {
            plan: self.plan.field(name),
            ..self
        }
    }

    fn variant(self, name: &'static str, value: Value) -> Value {
        let mut object = serde_json::Map::new();
        if self.plan.keep() {
            object.insert(name.into(), value);
        }
        Value::Object(object)
    }
}

macro_rules! scalar {
    ($($method:ident($ty:ty)),* $(,)?) => {$(
        #[inline]
        fn $method(self, value: $ty) -> Result<Value> {
            if self.plan.keep() { Json.$method(value) } else { Ok(Value::Null) }
        }
    )*};
}

impl<'a> Serializer for Output<'a> {
    type Ok = Value;
    type Error = Error;
    type SerializeSeq = Sequence<'a>;
    type SerializeTuple = Sequence<'a>;
    type SerializeTupleStruct = Sequence<'a>;
    type SerializeTupleVariant = Sequence<'a>;
    type SerializeMap = Object<'a>;
    type SerializeStruct = raw::Struct<'a>;
    type SerializeStructVariant = Record<'a>;

    scalar! {
        serialize_bool(bool), serialize_char(char), serialize_str(&str),
        serialize_i8(i8), serialize_i16(i16), serialize_i32(i32), serialize_i64(i64),
        serialize_u8(u8), serialize_u16(u16), serialize_u32(u32), serialize_u64(u64),
    }

    fn serialize_bytes(self, value: &[u8]) -> Result<Value> {
        match self.plan {
            Plan::Count => Ok(Buffer::Count(value.len()).finish()),
            Plan::Discard => Ok(Value::Null),
            _ => Json.serialize_bytes(value),
        }
    }

    // Delegate range checks to serde_json even for discarded values. Its
    // supported range depends on the consuming application's features.
    fn serialize_i128(self, value: i128) -> Result<Value> {
        Json.serialize_i128(value)
    }
    fn serialize_u128(self, value: u128) -> Result<Value> {
        Json.serialize_u128(value)
    }
    fn serialize_f32(self, value: f32) -> Result<Value> {
        if !value.is_finite() {
            return Err(Error::custom("non-finite f32"));
        }
        if !self.plan.keep() {
            return Ok(Value::Null);
        }
        // Use the same correctly rounded conversion as f64 rule parameters.
        // The default JSON number parser can round the same decimal differently.
        let number = decimal(value, &mut [0; DECIMAL])?
            .parse::<f64>()
            .map_err(Error::custom)?;
        Json.serialize_f64(number)
    }
    #[inline]
    fn serialize_f64(self, value: f64) -> Result<Value> {
        if !value.is_finite() {
            return Err(Error::custom("non-finite f64"));
        }
        if self.plan.keep() {
            Json.serialize_f64(value)
        } else {
            Ok(Value::Null)
        }
    }
    fn serialize_none(self) -> Result<Value> {
        Ok(Value::Null)
    }
    fn serialize_unit(self) -> Result<Value> {
        Ok(Value::Null)
    }
    fn serialize_unit_struct(self, _: &'static str) -> Result<Value> {
        Ok(Value::Null)
    }
    fn serialize_unit_variant(self, _: &'static str, _: u32, name: &'static str) -> Result<Value> {
        self.serialize_str(name)
    }
    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<Value> {
        self.write(value)
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        value: &T,
    ) -> Result<Value> {
        self.write(value)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        name: &'static str,
        value: &T,
    ) -> Result<Value> {
        let output = self.field(name);
        Ok(output.variant(name, output.write(value)?))
    }
    #[inline]
    fn serialize_seq(self, len: Option<usize>) -> Result<Sequence<'a>> {
        Ok(Sequence::new(self, len, None))
    }
    fn serialize_tuple(self, len: usize) -> Result<Sequence<'a>> {
        self.serialize_seq(Some(len))
    }
    fn serialize_tuple_struct(self, _: &'static str, len: usize) -> Result<Sequence<'a>> {
        self.serialize_seq(Some(len))
    }
    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        name: &'static str,
        len: usize,
    ) -> Result<Sequence<'a>> {
        Ok(Sequence::new(self.field(name), Some(len), Some(name)))
    }
    #[inline]
    fn serialize_map(self, len: Option<usize>) -> Result<Object<'a>> {
        Ok(Object::new(self, len))
    }
    #[inline(always)]
    fn serialize_struct(self, name: &'static str, len: usize) -> Result<raw::Struct<'a>> {
        raw::Struct::new(self, name, len)
    }
    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        name: &'static str,
        _: usize,
    ) -> Result<Record<'a>> {
        Ok(Record::new(self.field(name), Some(name)))
    }
}
