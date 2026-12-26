use std::sync::OnceLock;

use serde_json::{Map, Value};

use crate::core::{Access, FieldRef};

use super::compile::{Node, Scope};
use super::path::resolve;
use super::value::Field;

type Entry<'a> = (&'a str, Field<'a>);

/// Traverse the compiled slice directly. Only rules that read many
/// distinct siblings need a full row index.
pub(super) struct Row<'a> {
    scope: &'a Scope,
    object: Option<&'a Map<String, Value>>,
    // Access::field lends stable references, including across awaits.
    // Keep small sibling sets inline. For larger sets reuse a sorted row.
    inline: [OnceLock<Entry<'a>>; 4],
    rest: OnceLock<Vec<Entry<'a>>>,
}

impl<'a> Row<'a> {
    pub(super) fn new(scope: &'a Scope) -> Self {
        Self {
            scope,
            object: None,
            inline: Default::default(),
            rest: OnceLock::new(),
        }
    }

    pub(super) fn reset(&mut self, scope: &'a Scope) {
        self.scope = scope;
        self.object = None;
        self.rest.take();
    }

    pub(super) fn load(&mut self, object: &'a Map<String, Value>) {
        self.object = Some(object);
        for slot in &mut self.inline {
            if slot.take().is_none() {
                break;
            }
        }
        if let Some(entries) = self.rest.get_mut() {
            Self::fill(self.scope, object, entries);
        }
    }

    // Slice before mapping so resuming a parent never looks up earlier siblings again.
    pub(super) fn fields(
        &self,
        from: usize,
    ) -> impl Iterator<Item = (&'a str, &'a Node, Field<'a>)> {
        let object = self.object.expect("loaded row");
        self.scope.fields[from..].iter().map(move |(name, field)| {
            (name.as_str(), field, Field::new(object.get(name), field.ty))
        })
    }

    fn fill(scope: &'a Scope, object: &'a Map<String, Value>, entries: &mut Vec<Entry<'a>>) {
        entries.clear();
        entries.extend(
            scope
                .fields
                .iter()
                .map(|(name, field)| (name.as_str(), Field::new(object.get(name), field.ty))),
        );
        entries.extend(scope.paths.iter().map(|(name, path)| {
            (
                name.as_str(),
                Field::new(resolve(object, &path.segments), path.ty),
            )
        }));
    }

    fn lookup(&self, name: &str) -> Option<Entry<'a>> {
        let object = self.object?;
        if let Some((key, path)) = self.scope.paths.get_key_value(name) {
            return Some((key, Field::new(resolve(object, &path.segments), path.ty)));
        }
        let fields = &self.scope.fields;
        let index = fields
            .binary_search_by(|(key, _)| key.as_str().cmp(name))
            .ok()?;
        let (key, field) = &fields[index];
        Some((key, Field::new(object.get(key), field.ty)))
    }

    fn get(&self, name: &str) -> Option<&Field<'a>> {
        for slot in &self.inline {
            let entry = match slot.get() {
                Some(entry) => entry,
                None => {
                    let item = self.lookup(name)?;
                    slot.get_or_init(|| item)
                }
            };
            if entry.0 == name {
                return Some(&entry.1);
            }
        }
        let entries = self.rest.get_or_init(|| {
            let mut entries = Vec::with_capacity(self.scope.fields.len() + self.scope.paths.len());
            Self::fill(self.scope, self.object.expect("loaded row"), &mut entries);
            entries
        });
        let (fields, paths) = entries.split_at(self.scope.fields.len());
        find(paths, name).or_else(|| find(fields, name))
    }
}

impl Access for Row<'_> {
    fn field<'a>(&'a self, name: &'a str) -> Option<FieldRef<'a>> {
        self.get(name).map(|value| FieldRef::new(name, value))
    }
}

fn find<'a, 'data>(values: &'a [Entry<'data>], name: &str) -> Option<&'a Field<'data>> {
    values
        .binary_search_by(|(candidate, _)| candidate.cmp(&name))
        .ok()
        .map(|index| &values[index].1)
}
