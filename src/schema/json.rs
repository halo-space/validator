use super::serialize::Plan;
use crate::Value as _;
use serde::de::{Deserialize, DeserializeSeed, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Deserializer, Map, Value};
use std::collections::HashSet;
use std::fmt;

pub(super) fn parse(input: &str) -> serde_json::Result<Value> {
    Strict::schema(Source::Json).parse(input)
}

// Schema numbers become rule parameters. Only serialized data uses
// the validator's input range, including numbers outside the projection.
pub(super) fn checked_number<E: Error>(value: Value) -> Result<Value, E> {
    if let Some(crate::Error::InvalidData { reason }) = value.__input_error() {
        return Err(E::custom(reason));
    }
    Ok(value)
}

// Only serde_json can emit the synthetic map for an arbitrary-precision
// number. YAML mappings always carry literal keys, including the first one.
#[derive(Clone, Copy)]
enum Source {
    Json,
    Yaml,
    Input,
}

pub(super) struct Yaml(pub(super) Value);

impl<'de> Deserialize<'de> for Yaml {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Strict::schema(Source::Yaml).deserialize(d).map(Self)
    }
}

pub(super) fn parse_input(
    input: &str,
    remaining: usize,
    plan: Plan<'_>,
) -> serde_json::Result<Value> {
    Strict {
        remaining,
        plan,
        source: Source::Input,
    }
    .parse(input)
}

// Check keys before materializing each object. A Value alone loses duplicates.
#[derive(Clone, Copy)]
struct Strict<'a> {
    remaining: usize,
    plan: Plan<'a>,
    source: Source,
}

impl<'a> Strict<'a> {
    fn schema(source: Source) -> Self {
        Self {
            remaining: usize::MAX,
            plan: Plan::Full,
            source,
        }
    }

    fn parse(self, input: &str) -> serde_json::Result<Value> {
        let mut parser = Deserializer::from_str(input);
        let value = self.deserialize(&mut parser)?;
        parser.end()?;
        Ok(value)
    }

    fn child(self, plan: Plan<'a>) -> Self {
        Self {
            remaining: self.remaining - 1,
            plan,
            ..self
        }
    }
}

impl<'de> DeserializeSeed<'de> for Strict<'_> {
    type Value = Value;
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
        if self.remaining == 0 {
            return Err(D::Error::custom("serialization exceeds depth limit"));
        }
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Strict<'_> {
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
        Ok(if self.plan.keep() {
            v.into()
        } else {
            Value::Null
        })
    }
    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_i128<E: Error>(self, v: i128) -> Result<Value, E> {
        serde_json::Number::from_i128(v)
            .map(Value::Number)
            .ok_or_else(|| E::custom("integer out of range"))
    }
    fn visit_u128<E: Error>(self, v: u128) -> Result<Value, E> {
        serde_json::Number::from_u128(v)
            .map(Value::Number)
            .ok_or_else(|| E::custom("integer out of range"))
    }
    fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        let item = self.plan.item();
        while let Some(value) = seq.next_element_seed(self.child(item))? {
            if item.keep() {
                values.push(value);
            }
        }
        Ok(Value::Array(values))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut values = Map::new();
        let mut discarded = HashSet::new();
        while let Some(key) = match self.source {
            Source::Yaml => map.next_key::<String>()?.map(Some),
            Source::Json | Source::Input => map.next_key_seed(Key)?,
        } {
            let Some(key) = key else {
                let text = map.next_value::<String>()?;
                let value = Value::Number(text.parse().map_err(A::Error::custom)?);
                return if matches!(self.source, Source::Input) {
                    checked_number(value)
                } else {
                    Ok(value)
                };
            };
            let plan = self.plan.field(&key);
            if values.contains_key(&key) || discarded.contains(&key) {
                return Err(A::Error::custom(format!(
                    "duplicate JSON object key '{key}'"
                )));
            }
            let value = map.next_value_seed(self.child(plan))?;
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
