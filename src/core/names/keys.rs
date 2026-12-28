use std::collections::{BTreeMap, HashMap, hash_map::Entry as Slot};
use std::fmt::Display;

use super::{Entry, Key, Names, Variant};
use crate::core::{Context, Error, Map};
use crate::traits::Selective;

// Only dynamic keys need storage. Static names include the fields of
// flattened nested records and are checked during const evaluation.
pub struct Keys {
    fixed: &'static [Entry],
    dynamic: HashMap<String, ()>,
}

impl Keys {
    pub(crate) fn new(fixed: &'static [Entry]) -> Self {
        Self {
            fixed,
            dynamic: HashMap::new(),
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
        let duplicate = |key: &str| Error::InvalidData {
            reason: format!("duplicate flattened field {key:?}"),
        };
        if Key::Flat(self.fixed).contains(&key) {
            return Err(duplicate(&key));
        }
        // Entry retains the original spelling for diagnostics with a
        // single lookup. Traversal order still comes from the input.
        match self.dynamic.entry(key) {
            Slot::Occupied(slot) => Err(duplicate(slot.key())),
            Slot::Vacant(slot) => {
                slot.insert(());
                Ok(())
            }
        }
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
        keys.dynamic.reserve(self.0.len());
        self.0
            .keys()
            .try_for_each(|key| keys.insert(key.to_string()))
    }
}

impl<K: Display, V, S> Flatten for Map<'_, HashMap<K, V, S>> {
    fn register(self, keys: &mut Keys) -> Result<(), Error> {
        keys.dynamic.reserve(self.0.len());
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

    pub(in crate::core) fn registered(
        &self,
        arm: Option<(&Context<'_>, &str)>,
        field: &str,
    ) -> bool {
        let variant = arm.map(|(outer, name)| (outer, self.variant(name)));
        let scope = variant.map_or(self, |(_, v)| &v.fields);
        match scope.entry(field).map(|e| &e.key) {
            Some(Key::Flat(_)) => true,
            // Internally tagged newtypes register the record with their tag.
            // An untagged newtype only forwards registration from its parent.
            // Follow that chain through the bounded traversal, never a wrapper.
            Some(Key::Slot(None)) => variant.is_some_and(|(outer, v)| {
                v.wrapper.is_none() && (v.tag.is_some() || (!v.skip && outer.keys_registered()))
            }),
            _ => false,
        }
    }

    pub fn payload(&self, name: &str, registered: bool) -> Result<Option<Keys>, Error> {
        let Variant {
            fields,
            tag,
            wrapper,
            skip,
        } = self.variant(name);
        // Keys::variant registers only the wrapper for externally and
        // adjacently tagged variants. The payload still needs its own check.
        if registered && wrapper.is_none() && !skip {
            return Ok(None);
        }
        let mut keys = Keys::new(fields.entries);
        if let (Some(tag), None) = (tag, wrapper) {
            keys.tag(tag)?;
        }
        Ok(Some(keys))
    }
}
