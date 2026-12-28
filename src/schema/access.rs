use std::sync::OnceLock;

use serde_json::{Map, Value};

use crate::core::{Access, FieldRef};

use super::compile::{Node, Projection, Scope};
use super::path::resolve;
use super::value::Field;

type Entry<'a> = (&'a str, Field<'a>);

// Positions in the two sorted schema slices are stable across rows.
// Allocate a page only when a rule actually reads one of its fields.
const PAGE: usize = 32;
type Page<'a> = OnceLock<Box<[OnceLock<Field<'a>>; PAGE]>>;

pub(super) struct Row<'a> {
    scope: &'a Scope,
    pub(super) projected: bool,
    object: Option<&'a Map<String, Value>>,
    // Access::field lends stable references, including across awaits.
    // Keep the first four distinct siblings inline.
    inline: [OnceLock<Entry<'a>>; 4],
    rest: OnceLock<Vec<Page<'a>>>,
}

impl<'a> Row<'a> {
    pub(super) fn new(scope: &'a Scope, projected: bool) -> Self {
        Self {
            scope,
            projected,
            object: None,
            inline: Default::default(),
            rest: OnceLock::new(),
        }
    }

    pub(super) fn reset(&mut self, scope: &'a Scope, projected: bool) {
        self.scope = scope;
        self.projected = projected;
        self.object = None;
        self.inline = Default::default();
        self.rest.take();
    }

    pub(super) fn load(&mut self, object: &'a Map<String, Value>) {
        self.object = Some(object);
        for slot in &mut self.inline {
            if slot.take().is_none() {
                break;
            }
        }
        if let Some(pages) = self.rest.get_mut() {
            for page in pages.iter_mut().filter_map(OnceLock::get_mut) {
                for slot in page.iter_mut() {
                    slot.take();
                }
            }
        }
    }

    // Slice before mapping so resuming a parent never looks up earlier siblings again.
    pub(super) fn fields(
        &self,
        from: usize,
    ) -> impl Iterator<Item = (&'a str, &'a Node, Field<'a>)> {
        let object = self.object.expect("loaded row");
        self.scope.fields[from..]
            .iter()
            .map(move |(name, field)| (name.as_str(), field, self.direct(object.get(name), field)))
    }

    pub(super) fn unknown(&self) -> impl Iterator<Item = &'a str> {
        let scope = self.scope;
        self.object
            .filter(|_| scope.strict)
            .into_iter()
            .flat_map(|object| object.keys())
            .filter(move |name| {
                scope
                    .fields
                    .binary_search_by(|(key, _)| key.cmp(name))
                    .is_err()
            })
            .map(String::as_str)
    }

    fn direct(&self, value: Option<&'a Value>, node: &Node) -> Field<'a> {
        Field::new(
            value,
            node.ty,
            self.projected && node.projection == Projection::Count,
        )
    }

    fn position(&self, name: &str) -> Option<usize> {
        let paths = &self.scope.paths;
        if let Ok(index) = paths.binary_search_by(|(key, _)| key.as_str().cmp(name)) {
            return Some(index);
        }
        self.scope
            .fields
            .binary_search_by(|(key, _)| key.as_str().cmp(name))
            .ok()
            .map(|i| paths.len() + i)
    }

    fn lookup(&self, index: usize) -> Entry<'a> {
        let object = self.object.expect("loaded row");
        let paths = &self.scope.paths;
        if let Some((key, path)) = paths.get(index) {
            return (
                key,
                Field::new(
                    resolve(object, &path.segments),
                    path.ty,
                    self.projected && path.counted,
                ),
            );
        }
        let (key, field) = &self.scope.fields[index - paths.len()];
        (key, self.direct(object.get(key), field))
    }

    fn get(&self, name: &str) -> Option<&Field<'a>> {
        for slot in &self.inline {
            let entry = match slot.get() {
                Some(entry) => entry,
                None => {
                    let item = self.lookup(self.position(name)?);
                    slot.get_or_init(|| item)
                }
            };
            if entry.0 == name {
                return Some(&entry.1);
            }
        }
        let index = self.position(name)?;
        let pages = self.rest.get_or_init(|| {
            let count = self.scope.paths.len() + self.scope.fields.len();
            (0..count.div_ceil(PAGE)).map(|_| OnceLock::new()).collect()
        });
        let page = pages[index / PAGE].get_or_init(Box::default);
        Some(page[index % PAGE].get_or_init(|| self.lookup(index).1))
    }
}

impl Access for Row<'_> {
    fn field<'a>(&'a self, name: &'a str) -> Option<FieldRef<'a>> {
        self.get(name).map(|value| FieldRef::new(name, value))
    }
}
