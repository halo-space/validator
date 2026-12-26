//! Intercept serde_json's raw struct before its Value serializer drops
//! duplicate keys. Ordinary maps and fields with this spelling stay ordinary.
use serde::ser::{Error as _, Serialize, SerializeStruct, Serializer};

use super::object::{Fields, Object};
use super::{Checked, MAX_FRAMES};
use crate::schema::json;

const TOKEN: &str = "$serde_json::private::RawValue";

pub(super) enum Struct<S: Serializer> {
    Regular(Object<S::SerializeStruct, Fields>),
    Raw {
        serializer: S,
        depth: usize,
        parsed: Option<serde_json::Value>,
    },
}

impl<S: Serializer> Struct<S> {
    pub(super) fn new(
        serializer: S,
        depth: usize,
        name: &'static str,
        len: usize,
    ) -> Result<Self, S::Error> {
        if name == TOKEN {
            return Ok(Self::Raw {
                serializer,
                depth,
                parsed: None,
            });
        }
        Ok(Self::Regular(Object {
            inner: serializer.serialize_struct(name, len)?,
            depth,
            keys: Fields::default(),
        }))
    }
}

impl<S: Serializer> SerializeStruct for Struct<S> {
    type Ok = S::Ok;
    type Error = S::Error;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), S::Error> {
        match self {
            Self::Regular(object) => object.serialize_field(key, value),
            Self::Raw { depth, parsed, .. } => {
                if key != TOKEN || parsed.is_some() {
                    return Err(S::Error::custom("invalid raw JSON wrapper"));
                }
                let text =
                    serde_json::to_value(Checked(value, *depth)).map_err(S::Error::custom)?;
                let text = text
                    .as_str()
                    .ok_or_else(|| S::Error::custom("expected raw JSON text"))?;
                *parsed = Some(
                    json::parse_with_limit(text, MAX_FRAMES - *depth).map_err(S::Error::custom)?,
                );
                Ok(())
            }
        }
    }

    fn end(self) -> Result<Self::Ok, S::Error> {
        match self {
            Self::Regular(object) => object.end(),
            Self::Raw {
                serializer, parsed, ..
            } => parsed
                .ok_or_else(|| S::Error::custom("missing raw JSON text"))?
                .serialize(serializer),
        }
    }
}
