#![allow(missing_docs)]

use std::time::SystemTime;

use super::{Error, FieldError, Fields, Namespace, Selection};

pub(crate) const MAX_DEPTH: usize = 32;

#[doc(hidden)]
#[derive(Clone)]
pub struct Context<'a> {
    now: SystemTime,
    selection: Selection<'a>,
    prefix: String,
    depth: usize,
    pub(crate) fail_fast: bool,
}

impl Context<'_> {
    pub fn new() -> Self {
        Self {
            now: SystemTime::now(),
            selection: Selection::Full,
            prefix: String::new(),
            depth: 0,
            fail_fast: false,
        }
    }

    pub(crate) fn partial(fields: &Fields) -> Context<'_> {
        Context {
            selection: Selection::Partial(fields),
            ..Context::new()
        }
    }

    pub(crate) fn except(fields: &Fields) -> Context<'_> {
        Context {
            selection: Selection::Except(fields),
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

    pub fn includes(&self, field: &str) -> bool {
        if self.selection.is_full() {
            return true;
        }
        if self.prefix.is_empty() {
            return self.selection.includes(field);
        }
        self.selection.includes(&self.path(field))
    }

    pub(crate) fn missing<T: crate::traits::Selective>(&self, field: &str) {
        if let Selection::Partial(fields) | Selection::Except(fields) = self.selection {
            fields.visit_missing(&self.path(field), T::__declares);
        }
    }

    pub fn active(&self) -> bool {
        self.selection.active(&self.prefix)
    }

    pub fn is_full(&self) -> bool {
        self.selection.is_full()
    }

    pub(crate) fn child(&self, field: &str, limit: usize) -> Result<Self, Error> {
        if self.depth >= limit {
            return Err(Error::InvalidData {
                reason: format!(
                    "nested validation exceeds depth limit {limit} at '{}'",
                    self.path(field)
                ),
            });
        }
        Ok(Self {
            depth: self.depth + 1,
            fail_fast: self.fail_fast,
            now: self.now,
            selection: self.selection,
            prefix: match self.selection {
                Selection::Full => String::new(),
                Selection::Partial(_) | Selection::Except(_) | Selection::Filter(_) => {
                    self.path(field)
                }
            },
        })
    }

    pub fn now(&self) -> SystemTime {
        self.now
    }

    fn path(&self, field: &str) -> String {
        if self.prefix.is_empty() {
            field.to_owned()
        } else if field.starts_with('[') {
            format!("{}{field}", self.prefix)
        } else {
            format!("{}.{field}", self.prefix)
        }
    }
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
