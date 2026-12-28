use serde_json::{Map, Value};

use super::{Depth, FieldDef, Type, invalid};
use crate::Error;

// A dynamic collection has one declaration per position, independent of
// input size. Keep these off the hot path for ordinary named fields.
#[derive(Debug, Clone)]
pub(super) enum Entries<T> {
    Array(T),
    Map { keys: Option<T>, values: Option<T> },
}

impl Entries<FieldDef> {
    pub(super) fn parse(
        parent: &str,
        object: &Map<String, Value>,
        level: usize,
        depth: &mut Depth,
    ) -> Result<Option<Box<Self>>, Error> {
        let mut parse = |key: &str| {
            object
                .get(key)
                .map(|v| FieldDef::from_value(&format!("{parent}.{key}"), v, level, depth))
                .transpose()
        };
        if let Some(item) = parse("items")? {
            return Ok(Some(Box::new(Self::Array(item))));
        }
        let mut keys = parse("keys")?;
        let values = parse("values")?;
        if let Some(key) = &mut keys {
            if *key.ty.get_or_insert(Type::String) != Type::String {
                return Err(invalid(format!(
                    "field '{parent}' map keys must be strings"
                )));
            }
        } else if values.is_none() {
            return Ok(None);
        }
        Ok(Some(Box::new(Self::Map { keys, values })))
    }
}
