#![allow(missing_docs)]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Display;

use super::{Error, Map, Namespace, selection::segments};

pub struct Names {
    pub ty: &'static str,
    pub entries: &'static [Entry],
    pub mapped: bool,
}

pub struct Entry {
    pub rust: &'static str,
    pub key: Key,
    pub child: Option<fn() -> &'static Names>,
}

pub enum Key {
    Field(&'static str),
    Flat(&'static [Entry]),
    Skip,
}

impl Key {
    const fn contains(&self, name: &str) -> bool {
        match self {
            Self::Field(key) => {
                let left = key.as_bytes();
                let right = name.as_bytes();
                if left.len() != right.len() {
                    return false;
                }
                let mut i = 0;
                while i < left.len() {
                    if left[i] != right[i] {
                        return false;
                    }
                    i += 1;
                }
                true
            }
            Self::Flat(entries) => {
                let mut i = 0;
                while i < entries.len() {
                    if entries[i].key.contains(name) {
                        return true;
                    }
                    i += 1;
                }
                false
            }
            Self::Skip => false,
        }
    }

    const fn overlaps(&self, other: &Self) -> bool {
        match self {
            Self::Field(name) => other.contains(name),
            Self::Flat(entries) => {
                let mut i = 0;
                while i < entries.len() {
                    if entries[i].key.overlaps(other) {
                        return true;
                    }
                    i += 1;
                }
                false
            }
            Self::Skip => false,
        }
    }
}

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

#[derive(Clone, Eq, PartialEq)]
pub(crate) struct External {
    pub namespace: Namespace,
    pub field: String,
}

impl Names {
    #[track_caller]
    pub const fn check(&self) {
        let mut i = 0;
        while i < self.entries.len() {
            let mut j = 0;
            while j < i {
                assert!(
                    !self.entries[i].key.overlaps(&self.entries[j].key),
                    "duplicate serialized field name in flattened object"
                );
                j += 1;
            }
            i += 1;
        }
    }

    fn entry(&self, part: &str) -> Option<&Entry> {
        let i = self.entries.binary_search_by_key(&part, |e| e.rust).ok()?;
        Some(&self.entries[i])
    }

    // Keep the prefix borrowed until a mapped scope is actually reached.
    // The input contains only Rust names and already escaped map keys.
    pub(crate) fn project(&self, path: &str, field: &str) -> Option<Box<External>> {
        if !self.mapped && !path.contains('.') {
            return None;
        }
        let mut scope = Some(self);
        let mut cursor = 0;
        let mut output = None;
        let mut start = 0;
        let mut label = None;
        let mut flat = false;
        for part in segments(path) {
            let offset = cursor + usize::from(path[cursor..].starts_with('.'));
            cursor = offset + part.len();
            if part.starts_with('[') {
                if let Some(output) = &mut output {
                    if flat && let Some(key) = map_key(part) {
                        append(output, &key);
                        if cursor == path.len() && field.ends_with(part) {
                            label = Some(key);
                        }
                    } else {
                        output.push_str(part);
                    }
                }
                flat = false;
                continue;
            }
            if output.is_none() && scope.is_some_and(|names| names.mapped) {
                output = Some(path[..offset].trim_end_matches('.').to_owned());
            }
            let entry = scope.and_then(|names| names.entry(part));
            let key = entry.map(|e| &e.key);
            if matches!(key, Some(Key::Skip)) {
                return None;
            }
            scope = entry.and_then(|e| e.child).map(|next| next());
            let Some(output) = &mut output else { continue };
            let local = path.len() - offset == field.len();
            if local {
                start = output.len();
            }
            flat = false;
            let name = match key {
                Some(Key::Field(name)) => *name,
                Some(Key::Flat(_)) if cursor != path.len() => {
                    flat = true;
                    continue;
                }
                // A flattened wrapper has no serialized name of its own.
                Some(Key::Flat(_)) => return None,
                _ => part,
            };
            if local && cursor == path.len() {
                label = Some(name.to_owned());
            }
            append(output, name);
        }
        let output = output?;
        let field = label.unwrap_or_else(|| output[start..].trim_start_matches('.').to_owned());
        Some(Box::new(External {
            namespace: Namespace::new(output),
            field,
        }))
    }
}

fn map_key(part: &str) -> Option<String> {
    let key = part.strip_prefix('[')?.strip_suffix(']')?;
    serde_json::from_str(key).ok()
}

fn append(output: &mut String, name: &str) {
    if name.is_empty()
        || name.contains(['.', '[', ']', '"', '\\'])
        || name.chars().any(char::is_control)
    {
        output.push('[');
        output.push_str(&serde_json::to_string(name).expect("string key"));
        output.push(']');
    } else {
        if !output.is_empty() {
            output.push('.');
        }
        output.push_str(name);
    }
}
