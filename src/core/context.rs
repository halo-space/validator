#![allow(missing_docs)]

use crate::target::FieldTarget;
use std::time::SystemTime;

use super::{Error, FieldError, Fields, Namespace, Selection};

// Only application state is type-erased. Value and rule dispatch continue
// to use the validator's own types.
pub(crate) type Request = std::sync::Arc<dyn std::any::Any + Send + Sync>;

pub(crate) const MAX_DEPTH: usize = 32;
const _: () = assert!(MAX_DEPTH <= u8::MAX as usize);

#[doc(hidden)]
#[derive(Clone)]
pub struct Context<'a> {
    now: SystemTime,
    pub(crate) names: Option<&'static super::Names>,
    pub(crate) request: Option<&'a Request>,
    selection: Selection<'a>,
    // Filters, custom rules and depth diagnostics render paths on demand.
    // Borrow each segment from its suspended parent instead of copying it per row.
    trail: Option<(&'a Context<'a>, &'a str)>,
    // Capped by MAX_DEPTH. Keep depth and fail_fast in the same word.
    depth: u8,
    pub(crate) fail_fast: bool,
}

impl<'a> Context<'a> {
    pub(crate) fn bind(mut self, fail_fast: bool, request: Option<&'a Request>) -> Self {
        self.fail_fast = fail_fast;
        self.request = request;
        self
    }
}

impl Context<'_> {
    pub fn new() -> Self {
        Self {
            now: SystemTime::now(),
            names: None,
            request: None,
            selection: Selection::Full,
            trail: None,
            depth: 0,
            fail_fast: false,
        }
    }

    pub(crate) fn partial<'a>(fields: &'a Fields<'a>) -> Context<'a> {
        Context {
            selection: Selection::indexed(fields, true),
            ..Context::new()
        }
    }

    pub(crate) fn except<'a>(fields: &'a Fields<'a>) -> Context<'a> {
        Context {
            selection: Selection::indexed(fields, false),
            ..Context::new()
        }
    }

    pub fn filter(filter: &(dyn Fn(&Namespace) -> bool + Sync)) -> Context<'_> {
        Context {
            selection: Selection::Filter(filter),
            ..Context::new()
        }
    }

    // Only call at a committed failure boundary. A failed alternative may
    // still be rescued by another branch.
    pub(crate) fn proceed(&self, errors: &mut Vec<FieldError>) -> Result<(), Error> {
        if self.fail_fast && !errors.is_empty() {
            errors.truncate(1);
            return Err(Error::failed(std::mem::take(errors)));
        }
        Ok(())
    }

    pub fn keys(&self, field: &str) -> super::selection::Keys<'_> {
        self.selection.keys(field)
    }

    pub fn items<'a, T>(
        &'a self,
        field: &str,
        items: &'a [T],
    ) -> impl Iterator<Item = (usize, &'a T)> + 'a {
        self.selection
            .indices(field, items.len())
            .map(move |i| (i, &items[i]))
    }

    #[inline]
    pub fn includes(&self, field: &str) -> bool {
        match self.selection {
            Selection::Filter(filter) => self.filtered(field, filter, false),
            selection => selection.includes(field),
        }
    }

    // A callback can report a relative path, but cannot declare a field.
    pub(crate) fn accepts(&self, field: &str) -> bool {
        match self.selection {
            Selection::Filter(filter) => self.filtered(field, filter, true),
            selection => selection.child(field).active(),
        }
    }

    fn filtered(&self, field: &str, filter: &dyn Fn(&Namespace) -> bool, callback: bool) -> bool {
        // Normal traversal already checked the parent. Callback paths can
        // span several otherwise unvisited segments, so check each in turn.
        Namespace::scratch(|name| {
            if let Some((parent, segment)) = self.trail {
                parent.append_path(segment, &mut name.0);
            }
            if callback {
                super::selection::segments(field).all(|part| {
                    append(&mut name.0, part);
                    filter(name)
                })
            } else {
                append(&mut name.0, field);
                filter(name)
            }
        })
    }

    // Ask only when the child itself has dynamic keys. A parent registers
    // direct flattened fields before any selection or rule runs. A normal
    // nested field or a collection entry is a different object.
    pub fn keys_registered(&self) -> bool {
        let Some((parent, field)) = self.trail else {
            return false;
        };
        let Some(names) = parent.names else {
            return false;
        };
        let variant = parent
            .trail
            .filter(|(outer, _)| outer.depth == parent.depth);
        names.registered(variant, field)
    }

    pub fn active(&self) -> bool {
        self.selection.active()
    }

    pub fn is_full(&self) -> bool {
        matches!(self.selection, Selection::Full)
    }

    // Matching a variant selects a field scope without descending into a
    // nested value, so it must not consume a level of the recursion budget.
    pub fn variant<'a>(&'a self, name: &'a str) -> Context<'a> {
        Context {
            trail: Some((self, name)),
            selection: self.selection.child(name),
            ..self.clone()
        }
    }

    pub(crate) fn child<'a>(&'a self, field: &'a str, limit: usize) -> Result<Context<'a>, Error> {
        if usize::from(self.depth) >= limit {
            return Err(Error::InvalidData {
                reason: format!(
                    "nested validation exceeds depth limit {limit} at '{}'",
                    self.path(field)
                ),
            });
        }
        Ok(Context {
            trail: Some((self, field)),
            depth: self.depth + 1,
            fail_fast: self.fail_fast,
            now: self.now,
            names: self.names,
            request: self.request,
            selection: self.selection.child(field),
        })
    }

    pub fn now(&self) -> SystemTime {
        self.now
    }

    fn append_path(&self, field: &str, path: &mut String) {
        if let Some((parent, segment)) = self.trail {
            parent.append_path(segment, path);
        }
        append(path, field);
    }

    pub(crate) fn mapped(&self) -> bool {
        self.names
            .is_some_and(|names| names.mapped || self.trail.is_some())
    }

    // Resolve both names while the typed traversal is still available.
    // A map key and value can share every segment of their Rust path.
    pub(crate) fn paths(&self, target: FieldTarget<'_>) -> super::field::Paths {
        let Some(names) = self.names else {
            return target.namespace().into();
        };
        let field = target.field_name();
        if self.trail.is_none() {
            return super::field::Paths {
                rust: Namespace::new(format!("{}.{field}", names.ty)),
                external: names.project(field, field, &[]),
            };
        }
        self.nested_paths(names, field)
    }

    fn nested_paths(&self, names: &'static super::Names, field: &str) -> super::field::Paths {
        // Only nested values consume a slot. Enum variants select a scope
        // within the current type without incrementing the depth.
        let mut scopes = [names; MAX_DEPTH];
        let mut root = self;
        let mut capacity = field.len() + 1;
        while let Some((parent, segment)) = root.trail {
            capacity += segment.len() + 1;
            if parent.depth != root.depth {
                scopes[usize::from(parent.depth)] = root.names.expect("nested type metadata");
            }
            root = parent;
        }
        let root = root.names.expect("root type metadata");
        let mut rust = String::with_capacity(root.ty.len() + capacity);
        rust.push_str(root.ty);
        self.append_path(field, &mut rust);
        let path = &rust[root.ty.len() + 1..];
        let external = root.project(path, field, &scopes[..usize::from(self.depth)]);
        super::field::Paths {
            rust: Namespace::new(rust),
            external,
        }
    }

    pub(crate) fn path(&self, field: &str) -> String {
        let mut path = String::new();
        self.append_path(field, &mut path);
        path
    }
}

fn append(path: &mut String, field: &str) {
    if !path.is_empty() && !field.starts_with('[') {
        path.push('.');
    }
    path.push_str(field);
}

impl Default for Context<'_> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{Context, Fields};

    #[test]
    fn sparse_iteration_visits_only_selected_positions_in_index_order() {
        let items = vec![0; 100_000];
        let fields = Fields::new([
            "items[99999].id",
            "items[2].id",
            "items[2].name",
            "items[100000]",
        ]);
        let indices = Context::partial(&fields)
            .items("items", &items)
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        assert_eq!(indices, [2, 99_999]);

        let single = Fields::new(["items[99999]"]);
        assert!(
            Context::partial(&single)
                .items("items", &items)
                .map(|(i, _)| i)
                .eq([99_999])
        );
        let parent = Fields::new(["items", "items[2]"]);
        for ctx in [
            Context::new(),
            Context::except(&single),
            Context::partial(&parent),
            Context::filter(&|_| true),
        ] {
            assert!(
                ctx.items("items", &items)
                    .map(|(i, _)| i)
                    .eq(0..items.len())
            );
        }
    }

    #[test]
    fn partial_matches_only_field_boundaries() {
        let fields = Fields::new(["profile.email"]);
        let context = Context::partial(&fields);

        assert!(context.includes("profile"));
        assert!(context.includes("profile.email"));
        assert!(!context.includes("profiled"));
        assert!(!context.includes("profile.email_address"));
    }

    #[test]
    fn child_context_matches_collection_indices() {
        let fields = Fields::new(["items[0].email"]);
        let context = Context::partial(&fields);
        let item = context.child("items[0]", 1).unwrap();

        assert!(item.active());
        assert!(item.includes("email"));
        assert!(!item.includes("name"));
        assert!(!context.child("items[1]", 1).unwrap().active());
    }
}
