//! Serde JSON transports raw text and arbitrary-precision numbers through
//! special structs. Ordinary map keys with the same spelling stay ordinary.
use serde::ser::{Error as _, Serialize, SerializeStruct, SerializeStructVariant, Serializer};
use serde_json::{Error, Result, Value, value::Serializer as Json};

use super::object::{Fields, Record};
use super::{MAX_FRAMES, Output, Plan};
use crate::schema::json;

pub(super) enum Struct<'a> {
    Regular(Record<'a>),
    Raw {
        output: Output<'a>,
        parsed: Option<Value>,
    },
    Number {
        output: Output<'a>,
        inner: <Json as Serializer>::SerializeStruct,
        keys: Fields,
    },
}

const RAW: &str = "$serde_json::private::RawValue";
const NUMBER: &str = "$serde_json::private::Number";

impl<'a> Struct<'a> {
    #[inline(always)]
    pub(super) fn new(output: Output<'a>, name: &'static str, len: usize) -> Result<Self> {
        Ok(match name {
            RAW => Self::Raw {
                output,
                parsed: None,
            },
            NUMBER => Self::Number {
                output,
                inner: Json.serialize_struct(name, len)?,
                keys: Fields::default(),
            },
            _ => Self::Regular(Record::new(output, None)),
        })
    }
}

impl SerializeStruct for Struct<'_> {
    type Ok = Value;
    type Error = Error;

    #[inline(always)]
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<()> {
        match self {
            Self::Regular(record) => record.serialize_field(key, value),
            Self::Raw { output, parsed } => {
                if key != RAW || parsed.is_some() {
                    return Err(Error::custom("invalid raw JSON wrapper"));
                }
                let text = Output {
                    plan: Plan::Full,
                    ..*output
                }
                .write(value)?;
                let text = text
                    .as_str()
                    .ok_or_else(|| Error::custom("expected raw JSON text"))?;
                *parsed = Some(json::parse_with_limit::<true>(
                    text,
                    MAX_FRAMES - output.depth,
                    output.plan,
                )?);
                Ok(())
            }
            Self::Number {
                output,
                inner,
                keys,
            } => {
                if !keys.insert(key) {
                    return Err(Error::custom("duplicate serialized object key"));
                }
                let part = Output {
                    plan: Plan::Full,
                    ..*output
                }
                .write(value)?;
                inner.serialize_field(key, &part)
            }
        }
    }

    #[inline(always)]
    fn end(self) -> Result<Value> {
        match self {
            Self::Regular(record) => record.end(),
            Self::Raw { parsed, .. } => {
                parsed.ok_or_else(|| Error::custom("missing raw JSON text"))
            }
            Self::Number { inner, keys, .. } => {
                if keys.is_empty() {
                    return Err(Error::custom("missing JSON number"));
                }
                json::checked_number(SerializeStruct::end(inner)?)
            }
        }
    }
}
