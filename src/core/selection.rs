use std::sync::atomic::{AtomicBool, Ordering};

use super::{Error, MAX_DEPTH, Namespace};
use crate::target::{FieldTarget, Path};
use crate::traits::Selective;

pub(crate) struct Fields {
    values: Vec<Field>,
}

struct Field {
    path: String,
    matched: AtomicBool,
}

impl Fields {
    pub(crate) fn new<I, S>(fields: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        Self {
            values: fields
                .into_iter()
                .map(|field| Field {
                    path: field.as_ref().to_owned(),
                    matched: AtomicBool::new(false),
                })
                .collect(),
        }
    }

    // Configuration errors and early field failures may leave valid paths unvisited.
    pub(crate) fn finish<T: Selective>(
        &self,
        value: &T,
        result: Result<(), Error>,
        fail_fast: bool,
    ) -> Result<(), Error> {
        let first = match &result {
            Ok(()) => None,
            Err(Error::Failed(errors)) if fail_fast => {
                // Check selectors responsible for this error only. A callback
                // must not make a nonexistent path valid by failing on it.
                let Some((_, path)) = errors
                    .first()
                    .and_then(|error| error.struct_namespace().as_str().split_once('.'))
                else {
                    return result;
                };
                Some(path)
            }
            Err(Error::Failed(_)) => None,
            Err(_) => return result,
        };
        self.verify(|path| {
            first.is_some_and(|failed| failed != path && !descendant(failed, path))
                || T::__declares(Some(value), Selector { path, depth: 0 })
        })?;
        result
    }

    fn verify(&self, declares: impl Fn(&str) -> bool) -> Result<(), Error> {
        match self
            .values
            .iter()
            // Only skipped subtrees and absent options require a separate lookup.
            .find(|field| !field.matched.load(Ordering::Relaxed) && !declares(&field.path))
        {
            Some(field) => Err(Error::UnknownField {
                field: field.path.clone(),
            }),
            None => Ok(()),
        }
    }

    fn active(&self, path: &str, partial: bool) -> bool {
        if path.is_empty() {
            return !partial || !self.values.is_empty();
        }

        if partial {
            self.values.iter().any(|field| related(path, &field.path))
        } else {
            !self
                .values
                .iter()
                .any(|field| path == field.path || descendant(path, &field.path))
        }
    }

    fn visit(&self, path: &str) {
        for field in &self.values {
            if path == field.path || descendant(path, &field.path) {
                field.matched.store(true, Ordering::Relaxed);
            }
        }
    }
}

/// A suffix of a selector being checked against a derived declaration.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct Selector<'a> {
    path: &'a str,
    depth: usize,
}

impl<'a> Selector<'a> {
    pub fn field(self) -> (&'a str, Self) {
        let end = self.path.find(['.', '[']).unwrap_or(self.path.len());
        let (name, path) = self.path.split_at(end);
        (name, Self { path, ..self })
    }

    pub fn done(self) -> bool {
        self.path.is_empty()
    }

    pub fn nested<T: Selective>(self, value: Option<&T>) -> bool {
        self.depth < MAX_DEPTH
            && self.path.strip_prefix('.').is_some_and(|path| {
                T::__declares(
                    value,
                    Self {
                        path,
                        depth: self.depth + 1,
                    },
                )
            })
    }

    pub fn index<T>(self, items: &[T], visit: impl FnOnce(&T, Self) -> bool) -> bool {
        let Some((index, path)) = self.path.strip_prefix('[').and_then(|s| s.split_once(']'))
        else {
            return false;
        };
        if index.starts_with('+') || (index.starts_with('0') && index.len() > 1) {
            return false;
        }
        index
            .parse::<usize>()
            .ok()
            .and_then(|i| items.get(i))
            .is_some_and(|item| visit(item, Self { path, ..self }))
    }

    pub fn entry<'b, K: std::fmt::Display + 'b, V: 'b>(
        self,
        mut entries: impl Iterator<Item = (&'b K, &'b V)>,
        visit: impl Fn(&K, &V, Self) -> bool,
    ) -> bool {
        if !self.path.starts_with("[\"") {
            return false;
        }
        // Use the same escaped key spelling as execution, including non-string keys.
        let mut buffer = Path::default();
        entries.any(|(key, value)| {
            let target = buffer.key(FieldTarget::new("", ""), key);
            self.path
                .strip_prefix(target.field_name())
                .is_some_and(|path| visit(key, value, Self { path, ..self }))
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Selection<'a> {
    Full,
    Partial(&'a Fields),
    Except(&'a Fields),
    Filter(&'a (dyn Fn(&Namespace) -> bool + Sync)),
}

impl Selection<'_> {
    pub(crate) fn includes(&self, path: &str) -> bool {
        if let Self::Partial(fields) | Self::Except(fields) = self {
            fields.visit(path);
        }
        self.active(path)
    }

    pub(crate) fn active(&self, path: &str) -> bool {
        match self {
            Self::Full => true,
            Self::Partial(fields) => fields.active(path, true),
            Self::Except(fields) => fields.active(path, false),
            Self::Filter(filter) => {
                path.is_empty()
                    || ancestors(path).all(|path| filter(&Namespace::new(path.to_owned())))
            }
        }
    }

    pub(crate) fn is_full(&self) -> bool {
        matches!(self, Self::Full)
    }
}

fn related(left: &str, right: &str) -> bool {
    left == right || descendant(left, right) || descendant(right, left)
}

fn descendant(path: &str, parent: &str) -> bool {
    path.strip_prefix(parent)
        .is_some_and(|rest| rest.starts_with('.') || rest.starts_with('['))
}

fn ancestors(path: &str) -> impl Iterator<Item = &str> {
    let mut boundaries = Vec::new();
    let mut quote = false;
    let mut escaped = false;
    let mut bracket = false;

    for (index, ch) in path.char_indices() {
        if bracket {
            if quote {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    quote = false;
                }
            } else if ch == '"' {
                quote = true;
            } else if ch == ']' {
                bracket = false;
                boundaries.push(index + ch.len_utf8());
            }
            continue;
        }

        match ch {
            '.' => boundaries.push(index),
            '[' => {
                boundaries.push(index);
                bracket = true;
            }
            _ => {}
        }
    }

    boundaries.push(path.len());
    boundaries.dedup();
    boundaries
        .into_iter()
        .filter_map(|end| if end == 0 { None } else { Some(&path[..end]) })
}

#[cfg(test)]
mod tests {
    use super::{Fields, Selection, ancestors};

    #[test]
    fn selected_fields_match_only_boundaries() {
        let fields = Fields::new(["profile.email"]);
        let selection = Selection::Partial(&fields);

        assert!(selection.includes("profile"));
        assert!(selection.includes("profile.email"));
        assert!(!selection.includes("profiled"));
        assert!(!selection.includes("profile.email_address"));
        assert!(fields.verify(|_| false).is_ok());
    }

    #[test]
    fn selected_collection_index_is_not_matched_by_its_parent() {
        let fields = Fields::new(["items[0].email"]);
        let selection = Selection::Partial(&fields);

        assert!(selection.includes("items"));
        assert!(fields.verify(|_| false).is_err());
        assert!(selection.includes("items[0].email"));
        assert!(fields.verify(|_| false).is_ok());
    }

    #[test]
    fn path_ancestors_ignore_separators_inside_map_keys() {
        assert_eq!(
            ancestors(r#"values["a.b"].email"#).collect::<Vec<_>>(),
            ["values", r#"values["a.b"]"#, r#"values["a.b"].email"#]
        );
    }
}
