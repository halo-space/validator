use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Display;

use super::{Entry, Key, Names, Variant};
use crate::core::{Error, Map};
use crate::traits::Selective;

// Only dynamic keys need storage. Static names include the fields of
// flattened nested records and are checked during const evaluation.
pub struct Keys {
    fixed: &'static [Entry],
    dynamic: BTreeSet<String>,
}

impl Keys {
    pub(crate) fn new(fixed: &'static [Entry]) -> Self {
        Self {
            fixed,
            dynamic: BTreeSet::new(),
        }
    }

    // A flattened enum contributes only the keys of its selected arm.
    pub fn variant(&mut self, names: &Names, name: &str) -> Result<bool, Error> {
        let Variant {
            tag,
            wrapper,
            fields,
            skip,
        } = names.variant(name);
        if *skip {
            return Ok(false);
        }
        if let Some(tag) = tag {
            self.tag(tag)?;
        }
        if let Some(wrapper) = wrapper {
            self.insert((*wrapper).to_owned())?;
            return Ok(false);
        }
        self.extend(fields.entries)?;
        Ok(true)
    }

    // A tagged struct contributes this key even when it has no fields.
    // Reserve it in whichever object the struct is flattened into.
    pub fn tag(&mut self, name: &'static str) -> Result<(), Error> {
        self.insert(name.to_owned())
    }

    pub fn record<T: Selective>(&mut self, value: &T) -> Result<(), Error> {
        self.extend(T::__NAMES.entries)?;
        value.__keys(self)
    }

    fn extend(&mut self, entries: &[Entry]) -> Result<(), Error> {
        for entry in entries {
            match &entry.key {
                Key::Field(key) => self.insert((*key).to_owned())?,
                Key::Flat(fields) => self.extend(fields)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn insert(&mut self, key: String) -> Result<(), Error> {
        if Key::Flat(self.fixed).contains(&key) || self.dynamic.contains(&key) {
            return Err(Error::InvalidData {
                reason: format!("duplicate flattened field {key:?}"),
            });
        }
        self.dynamic.insert(key);
        Ok(())
    }
}

// Use the same Display spelling as Path::key. An opaque map without dive
// must not acquire a Display bound solely because it uses serde(flatten).
pub trait Flatten {
    fn register(self, keys: &mut Keys) -> Result<(), Error>;
}

impl<T> Flatten for &Map<'_, T> {
    fn register(self, _: &mut Keys) -> Result<(), Error> {
        Ok(())
    }
}

impl<K: Display, V> Flatten for Map<'_, BTreeMap<K, V>> {
    fn register(self, keys: &mut Keys) -> Result<(), Error> {
        self.0
            .keys()
            .try_for_each(|key| keys.insert(key.to_string()))
    }
}

impl<K: Display, V, S> Flatten for Map<'_, HashMap<K, V, S>> {
    fn register(self, keys: &mut Keys) -> Result<(), Error> {
        self.0
            .keys()
            .try_for_each(|key| keys.insert(key.to_string()))
    }
}

impl Names {
    fn variant(&self, name: &str) -> &'static Variant {
        let Key::Variant(variant) = self.entry(name).expect("derived variant metadata").key else {
            unreachable!("variant metadata is generated together with its match arm")
        };
        variant
    }

    pub fn payload(&self, name: &str) -> Result<Keys, Error> {
        let Variant {
            fields,
            tag,
            wrapper,
            ..
        } = self.variant(name);
        let mut keys = Keys::new(fields.entries);
        if let (Some(tag), None) = (tag, wrapper) {
            keys.tag(tag)?;
        }
        Ok(keys)
    }
}
