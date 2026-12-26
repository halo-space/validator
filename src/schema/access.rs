use serde_json::{Map, Value};

use crate::core::{Access as CoreAccess, FieldRef};

use super::compile::{Node, Scope};
use super::path::resolve;
use super::value::Field;

type Entry<'a> = (&'a str, Field<'a>);

/// A scope fixes the layout of every row. Normally only one row is live.
/// Collection rules that borrow multiple rows can use the same layout in bulk.
pub(super) struct Rows<'a> {
    scope: &'a Scope,
    entries: Vec<Entry<'a>>,
    len: usize,
}

impl<'a> Rows<'a> {
    pub(super) fn new(scope: &'a Scope) -> Self {
        Self {
            scope,
            entries: Vec::new(),
            len: 0,
        }
    }

    pub(super) fn reset(&mut self, scope: &'a Scope) {
        self.scope = scope;
        self.entries.clear();
        self.len = 0;
    }

    pub(super) fn load(&mut self, object: &'a Map<String, Value>) -> Object<'_, 'a> {
        self.reset(self.scope);
        self.push(object);
        self.row(0)
    }

    pub(super) fn push(&mut self, object: &'a Map<String, Value>) {
        self.entries.extend(
            self.scope
                .fields
                .iter()
                .map(|(name, field)| (name.as_str(), Field::new(object.get(name), field.ty))),
        );
        self.entries
            .extend(self.scope.paths.iter().map(|(name, path)| {
                (
                    name.as_str(),
                    Field::new(resolve(object, &path.segments), path.ty),
                )
            }));
        self.len += 1;
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = Object<'_, 'a>> {
        (0..self.len).map(|index| self.row(index))
    }

    pub(super) fn row(&self, index: usize) -> Object<'_, 'a> {
        let count = self.scope.fields.len();
        let width = count + self.scope.paths.len();
        let start = index * width;
        let (fields, paths) = self.entries[start..start + width].split_at(count);
        Object {
            scope: self.scope,
            fields,
            paths,
        }
    }
}

pub(super) struct Object<'a, 'data> {
    scope: &'data Scope,
    fields: &'a [Entry<'data>],
    paths: &'a [Entry<'data>],
}

impl<'a, 'data> Object<'a, 'data> {
    // load and push follow the compiled field order. Only sibling lookups
    // and projections need to search by name.
    pub(super) fn fields(
        &self,
    ) -> impl Iterator<Item = (&'data str, &'data Node, &'a Field<'data>)> {
        self.scope
            .fields
            .iter()
            .zip(self.fields)
            .map(|((_, node), (name, value))| (*name, node, value))
    }

    pub(super) fn get(&self, name: &str) -> Option<&'a Field<'a>> {
        find(self.paths, name).or_else(|| find(self.fields, name))
    }
}

impl CoreAccess for Object<'_, '_> {
    fn field<'a>(&'a self, name: &'a str) -> Option<FieldRef<'a>> {
        self.get(name).map(|value| FieldRef::new(name, value))
    }
}

fn find<'a>(values: &'a [Entry<'a>], name: &str) -> Option<&'a Field<'a>> {
    values
        .binary_search_by(|(candidate, _)| candidate.cmp(&name))
        .ok()
        .map(|index| &values[index].1)
}
