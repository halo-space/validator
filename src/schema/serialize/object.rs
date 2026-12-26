use std::collections::HashSet;

use serde::ser::{self, Error as _, Serialize};
use serde_json::{Error, Map, Result, Value};

use super::{Output, Plan, key::Key, next};

const DUPLICATE: &str = "duplicate serialized object key";

#[inline]
fn insert<T: Serialize + ?Sized>(
    values: &mut Map<String, Value>,
    name: impl Into<String>,
    output: Output<'_>,
    value: &T,
) -> Result<()> {
    let serde_json::map::Entry::Vacant(slot) = values.entry(name) else {
        return Err(Error::custom(DUPLICATE));
    };
    slot.insert(output.write(value)?);
    Ok(())
}

// A retained key is owned only by the output map. Only discarded keys
// need independent storage for duplicate detection.
pub(super) struct Object<'a> {
    output: Output<'a>,
    values: Map<String, Value>,
    keys: HashSet<String>,
    hint: usize,
    pending: Option<(Option<String>, Output<'a>)>,
}

impl<'a> Object<'a> {
    pub(super) fn new(output: Output<'a>, len: Option<usize>) -> Self {
        Self {
            output,
            values: Map::new(),
            keys: HashSet::new(),
            hint: match output.plan {
                Plan::Object(scope) => len
                    .unwrap_or(0)
                    .saturating_sub(scope.fields.len())
                    .min(4096),
                Plan::Discard => len.unwrap_or(0).min(4096),
                _ => 0,
            },
            pending: None,
        }
    }

    fn discard(&mut self, name: String) -> Result<()> {
        if self.keys.is_empty() {
            self.keys.reserve(self.hint);
        }
        if !self.keys.insert(name) {
            return Err(Error::custom(DUPLICATE));
        }
        Ok(())
    }

    fn key<T: Serialize + ?Sized>(&self, key: &T) -> Result<String> {
        if self.pending.is_some() {
            return Err(Error::custom("map key without value"));
        }
        key.serialize(Key(next(self.output.depth)?))
    }
}

impl ser::SerializeMap for Object<'_> {
    type Ok = Value;
    type Error = Error;

    // Serde maps normally provide a pair together. Use the vacant
    // entry directly, keeping separate key/value calls for custom formats.
    fn serialize_entry<K: Serialize + ?Sized, V: Serialize + ?Sized>(
        &mut self,
        key: &K,
        value: &V,
    ) -> Result<()> {
        let name = self.key(key)?;
        let output = self.output.field(&name);
        if output.plan.keep() {
            insert(&mut self.values, name, output, value)?;
        } else {
            self.discard(name)?;
            output.write(value)?;
        }
        Ok(())
    }

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<()> {
        let name = self.key(key)?;
        let output = self.output.field(&name);
        let key = if output.plan.keep() {
            if self.values.contains_key(&name) {
                return Err(Error::custom(DUPLICATE));
            }
            Some(name)
        } else {
            self.discard(name)?;
            None
        };
        self.pending = Some((key, output));
        Ok(())
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        let (name, output) = self
            .pending
            .take()
            .ok_or_else(|| Error::custom("map value without key"))?;
        let value = output.write(value)?;
        if let Some(name) = name {
            self.values.insert(name, value);
        }
        Ok(())
    }

    fn end(self) -> Result<Value> {
        if self.pending.is_some() {
            return Err(Error::custom("map key without value"));
        }
        Ok(Value::Object(self.values))
    }
}

// Struct names are static, so even discarded keys can be tracked by
// reference. They do not consume a separate map-key depth frame.
pub(super) struct Record<'a> {
    output: Output<'a>,
    values: Map<String, Value>,
    keys: Option<Fields>,
    variant: Option<&'static str>,
}

impl<'a> Record<'a> {
    #[inline]
    pub(super) fn new(output: Output<'a>, variant: Option<&'static str>) -> Self {
        Self {
            output,
            values: Map::new(),
            keys: None,
            variant,
        }
    }
}

impl ser::SerializeStructVariant for Record<'_> {
    type Ok = Value;
    type Error = Error;

    #[inline(always)]
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        name: &'static str,
        value: &T,
    ) -> Result<()> {
        let output = self.output.field(name);
        if output.plan.keep() {
            insert(&mut self.values, name, output, value)?;
        } else {
            if !self.keys.get_or_insert_with(Fields::default).insert(name) {
                return Err(Error::custom(DUPLICATE));
            }
            output.write(value)?;
        }
        Ok(())
    }

    #[inline(always)]
    fn end(self) -> Result<Value> {
        let object = Value::Object(self.values);
        Ok(match self.variant {
            Some(name) => self.output.variant(name, object),
            None => object,
        })
    }
}

// Count emitted fields, not the length hint. A skipped field can share a
// serialized name with a present one.
#[derive(Default)]
pub(super) struct Fields {
    inline: [Option<&'static str>; 8],
    extra: Option<HashSet<&'static str>>,
}

impl Fields {
    pub(super) fn is_empty(&self) -> bool {
        self.inline[0].is_none()
    }
    #[inline]
    pub(super) fn insert(&mut self, name: &'static str) -> bool {
        for slot in &mut self.inline {
            match slot {
                Some(key) if *key == name => return false,
                Some(_) => continue,
                None => {
                    *slot = Some(name);
                    return true;
                }
            }
        }
        self.extra.get_or_insert_with(HashSet::new).insert(name)
    }
}
