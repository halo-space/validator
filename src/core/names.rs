#![allow(missing_docs)]

mod keys;

use super::{Namespace, selection::segments};
pub use keys::{Flatten, Keys};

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
    Variant(&'static Variant),
    // Newtypes have no wire index. Tuple indices can shift after a skip.
    Slot(Option<&'static str>),
    Skip,
}

// Keep enum-specific metadata out of the common field descriptor.
pub struct Variant {
    pub wrapper: Option<&'static str>,
    pub tag: Option<&'static str>,
    pub fields: Names,
    pub skip: bool,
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
            Self::Skip | Self::Slot(_) | Self::Variant(_) => false,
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
            Self::Skip | Self::Slot(_) | Self::Variant(_) => false,
        }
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
            if let Key::Variant(variant) = self.entries[i].key {
                let Variant {
                    fields,
                    tag,
                    wrapper,
                    ..
                } = variant;
                fields.check();
                if let (Some(tag), None) = (tag, wrapper) {
                    assert!(
                        !Key::Flat(fields.entries).contains(tag),
                        "flattened field conflicts with enum tag"
                    );
                }
                i += 1;
                continue;
            }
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
    pub(crate) fn project(
        &self,
        path: &str,
        field: &str,
        scopes: &[&'static Names],
    ) -> Option<Box<External>> {
        if !self.mapped && !path.contains('.') {
            return None;
        }
        // For callbacks that report a longer path than the current scope,
        // only the remaining suffix needs static child metadata.
        let mut actual = scopes.iter().copied();
        let mut child = |entry: &Entry| actual.next().or_else(|| entry.child.map(|next| next()));
        let mut scope = Some(self);
        let mut cursor = 0;
        let mut output: Option<String> = None;
        let mut start = 0;
        let mut label = None;
        let mut flat = false;
        let mut positions: Option<&Variant> = None;
        let mut wrapper_start = 0;
        for part in segments(path) {
            let offset = cursor + usize::from(path[cursor..].starts_with('.'));
            cursor = offset + part.len();
            let payload = positions.take();
            if part.starts_with('[') {
                // Only the first index after a variant can be a tuple slot.
                // Subsequent brackets belong to dives and stay verbatim.
                if let Some(variant) = payload {
                    let slot = variant.fields.entry(part)?;
                    let Key::Slot(index) = slot.key else {
                        return None;
                    };
                    scope = child(slot);
                    let output = output.as_mut()?;
                    if path.len() - offset == field.len() {
                        start = if index.is_none() {
                            wrapper_start
                        } else {
                            output.len()
                        };
                        if index.is_none() && cursor == path.len() {
                            label = variant.wrapper.map(str::to_owned);
                        }
                    }
                    if let Some(index) = index {
                        output.push_str(index);
                    }
                    continue;
                }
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
            if !matches!(key, Some(Key::Variant(_))) {
                scope = entry.and_then(&mut child);
            }
            let Some(output) = &mut output else { continue };
            let local = path.len() - offset == field.len();
            if local {
                start = output.len();
            }
            flat = false;
            let name = match key {
                Some(Key::Field(name)) => *name,
                Some(Key::Variant(variant)) => {
                    let Variant {
                        fields,
                        wrapper,
                        skip,
                        ..
                    } = *variant;
                    if *skip {
                        return None;
                    }
                    positions = Some(variant);
                    scope = Some(fields);
                    wrapper_start = if wrapper.is_some() { output.len() } else { 0 };
                    if let Some(name) = wrapper {
                        append(output, name);
                    }
                    continue;
                }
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
        let mut output = output?;
        if output.is_empty() {
            output.push_str("$value");
        }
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
