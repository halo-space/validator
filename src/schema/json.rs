use super::serialize::Plan;
use crate::Value as _;
use serde::de::{Deserialize, DeserializeSeed, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Deserializer, Map, Value};
use std::collections::HashSet;
use std::fmt;

pub(super) fn parse(input: &str) -> serde_json::Result<Value> {
    parse_with_limit::<false>(input, usize::MAX, Plan::Full)
}

// Schema numbers become rule parameters. Only serialized data uses
// the validator's input range, including numbers outside the projection.
pub(super) fn checked_number<E: Error>(value: Value) -> Result<Value, E> {
    if let Some(crate::Error::InvalidData { reason }) = value.__input_error() {
        return Err(E::custom(reason));
    }
    Ok(value)
}

pub(super) fn parse_with_limit<const INPUT: bool>(
    input: &str,
    remaining: usize,
    plan: Plan<'_>,
) -> serde_json::Result<Value> {
    let mut parser = Deserializer::from_str(input);
    let value = Strict::<INPUT>(remaining, plan).deserialize(&mut parser)?;
    parser.end()?;
    Ok(value)
}

// Check keys before materializing each object. A Value alone loses duplicates.
struct Strict<'a, const INPUT: bool>(usize, Plan<'a>);

impl<'de, const INPUT: bool> DeserializeSeed<'de> for Strict<'_, INPUT> {
    type Value = Value;
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
        if self.0 == 0 {
            return Err(D::Error::custom("serialization exceeds depth limit"));
        }
        d.deserialize_any(self)
    }
}

impl<'de, const INPUT: bool> Visitor<'de> for Strict<'_, INPUT> {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value with unique object keys")
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_str<E>(self, v: &str) -> Result<Value, E> {
        Ok(if self.1.keep() { v.into() } else { Value::Null })
    }
    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        let item = self.1.item();
        while let Some(value) = seq.next_element_seed(Self(self.0 - 1, item))? {
            if item.keep() {
                values.push(value);
            }
        }
        Ok(Value::Array(values))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut values = Map::new();
        let mut discarded = HashSet::new();
        while let Some(key) = map.next_key_seed(Key)? {
            let Some(key) = key else {
                let text = map.next_value::<String>()?;
                let value = Value::Number(text.parse().map_err(A::Error::custom)?);
                return if INPUT {
                    checked_number(value)
                } else {
                    Ok(value)
                };
            };
            let plan = self.1.field(&key);
            if values.contains_key(&key) || discarded.contains(&key) {
                return Err(A::Error::custom(format!(
                    "duplicate JSON object key '{key}'"
                )));
            }
            let value = map.next_value_seed(Self(self.0 - 1, plan))?;
            if plan.keep() {
                values.insert(key, value);
            } else {
                discarded.insert(key);
            }
        }
        Ok(Value::Object(values))
    }
}

// With arbitrary_precision, serde_json sends a number through a synthetic
// one-entry map. A real JSON key always goes through visit_some, even if
// its spelling matches the private number token. The synthetic key instead
// forwards deserialize_option to visit_str. Never infer a number from user text.
struct Key;

impl<'de> DeserializeSeed<'de> for Key {
    type Value = Option<String>;

    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        d.deserialize_option(self)
    }
}

impl<'de> Visitor<'de> for Key {
    type Value = Option<String>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON object key or number marker")
    }

    fn visit_some<D: serde::Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        String::deserialize(d).map(Some)
    }

    fn visit_str<E: Error>(self, _: &str) -> Result<Self::Value, E> {
        Ok(None)
    }
}
