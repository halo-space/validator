#![allow(missing_docs)]

use std::time::SystemTime;

use super::{Error, FieldError, Fields, Namespace, Selection};

pub(crate) const MAX_DEPTH: usize = 32;

#[doc(hidden)]
#[derive(Clone)]
pub struct Context<'a> {
    now: SystemTime,
    selection: Selection<'a>,
    // Only filters and depth diagnostics need rendered paths. Borrow each
    // segment from its suspended parent instead of copying it per row.
    trail: Option<(&'a Context<'a>, &'a str)>,
    depth: usize,
    pub(crate) fail_fast: bool,
}

impl Context<'_> {
    pub fn new() -> Self {
        Self {
            now: SystemTime::now(),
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

    pub(crate) fn fail_fast(mut self, enabled: bool) -> Self {
        self.fail_fast = enabled;
        self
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

    pub fn active(&self) -> bool {
        self.selection.active()
    }

    pub fn is_full(&self) -> bool {
        matches!(self.selection, Selection::Full)
    }

    pub(crate) fn child<'a>(&'a self, field: &'a str, limit: usize) -> Result<Context<'a>, Error> {
        if self.depth >= limit {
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

    fn path(&self, field: &str) -> String {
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
