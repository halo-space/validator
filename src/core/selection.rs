mod indices;
mod map;

pub use map::{Keys, Map, Select};

use indices::parse_index;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use super::{Error, MAX_DEPTH, Namespace};
use crate::target::{FieldTarget, Path};
use crate::traits::Selective;

// Own the caller's selector text across awaits, without retaining its iterator
// or allocating a String per field. The index borrows segments from this buffer.
pub(crate) struct Paths {
    text: String,
    ends: Vec<usize>,
}

impl Paths {
    pub(crate) fn new(fields: impl IntoIterator<Item = impl AsRef<str>>) -> Self {
        let fields = fields.into_iter();
        let mut text = String::new();
        let mut ends = Vec::with_capacity(fields.size_hint().0);
        for field in fields {
            text.push_str(field.as_ref());
            ends.push(text.len());
        }
        Self { text, ends }
    }

    pub(crate) fn index(&self) -> Fields<'_> {
        Fields::new(self.iter())
    }

    pub(crate) fn iter(&self) -> impl ExactSizeIterator<Item = &str> {
        let mut start = 0;
        self.ends.iter().map(move |&end| {
            let path = &self.text[start..end];
            start = end;
            path
        })
    }
}

// A flat trie avoids a separate allocation at every branch and recursive
// destruction for long, untrusted selectors. Node 0 is the root.
pub(crate) struct Fields<'a> {
    edges: HashMap<(usize, &'a str), usize>,
    nodes: Vec<Node<'a>>,
    // Only sparse multi-index requests need a secondary index. Each
    // (parent, index) occurs once, even with several selected descendants.
    indices: OnceLock<Vec<(usize, usize)>>,
    keys: Vec<(usize, &'a str)>,
    ordered: Vec<(&'a str, usize)>,
}

#[derive(Default)]
struct Node<'a> {
    children: Children<'a>,
    terminal: bool,
    matched: AtomicBool,
}

// Most nodes have one child (e.g. the field after an index). Only
// branches need a hash lookup; leaves can stop reading the path early.
#[derive(Default)]
enum Children<'a> {
    #[default]
    Empty,
    One(&'a str, usize),
    Many(usize),
}

impl<'a> Fields<'a> {
    pub(crate) fn new(paths: impl IntoIterator<Item = &'a str>) -> Self {
        let paths = paths.into_iter();
        let count = paths.size_hint().0;
        let mut edges = HashMap::new();
        let mut ordered = Vec::with_capacity(count);
        let mut nodes = Vec::with_capacity(count + 1);
        nodes.push(Node::default());
        for path in paths {
            let mut id = 0;
            for segment in segments(path) {
                let next = nodes.len();
                let children = &mut nodes[id].children;
                id = match children {
                    Children::Empty => {
                        *children = Children::One(segment, next);
                        next
                    }
                    Children::One(name, child) if *name == segment => *child,
                    Children::One(name, child) => {
                        edges.insert((id, *name), *child);
                        edges.insert((id, segment), next);
                        *children = Children::Many(2);
                        next
                    }
                    Children::Many(count) => *edges.entry((id, segment)).or_insert_with(|| {
                        *count += 1;
                        next
                    }),
                };
                if id == next {
                    nodes.push(Node::default());
                }
            }
            if !nodes[id].terminal {
                nodes[id].terminal = true;
                ordered.push((path, id));
            }
        }
        Self {
            edges,
            indices: OnceLock::new(),
            keys: Vec::new(),
            nodes,
            ordered,
        }
    }

    // Only partial needs grouped map keys. Single-key branches already
    // carry their label inline and need no extra storage.
    pub(crate) fn with_keys(mut self) -> Self {
        self.keys.extend(
            self.edges
                .keys()
                .copied()
                .filter(|(_, label)| label.starts_with("[\"")),
        );
        self.keys.sort_unstable_by_key(|&(parent, _)| parent);
        self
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
        // Build the secondary index only for unvisited map paths. Keep the
        // original order in verify so the first unknown selector still wins.
        let mut pending = None;
        self.verify(|path| {
            if first.is_some_and(|failed| failed != path && !descendant(failed, path)) {
                return true;
            }
            let batch = if first.is_none() && self.ordered.len() > 1 && path.contains("[\"") {
                pending
                    .get_or_insert_with(|| self.pending_maps())
                    .as_slice()
            } else {
                &[]
            };
            T::__declares(
                Some(value),
                Selector {
                    path,
                    full: path,
                    batch,
                    depth: 0,
                },
            )
        })?;
        result
    }

    fn pending_maps(&self) -> Vec<(&str, &AtomicBool)> {
        let pending = self.ordered.iter().filter_map(|&(path, id)| {
            let matched = &self.nodes[id].matched;
            (!matched.load(Ordering::Relaxed) && path.contains("[\"")).then_some((path, matched))
        });
        let count = pending.clone().count();
        if count < 2 {
            return Vec::new();
        }
        let mut paths = Vec::with_capacity(count);
        paths.extend(pending);
        paths.sort_unstable_by_key(|&(path, _)| path);
        paths
    }

    fn verify(&self, mut declares: impl FnMut(&str) -> bool) -> Result<(), Error> {
        // Retain input order for diagnostics. Only skipped branches and
        // absent options need the derive-generated fallback lookup.
        for &(path, id) in &self.ordered {
            if !self.nodes[id].matched.load(Ordering::Relaxed) && !declares(path) {
                return Err(Error::UnknownField {
                    field: path.to_owned(),
                });
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Cursor<'a> {
    fields: &'a Fields<'a>,
    node: Option<usize>,
    covered: bool,
    partial: bool,
}

impl Cursor<'_> {
    fn descend(mut self, mut path: &str, visit: bool) -> Self {
        while let Some(parent) = self.node {
            let (label, next) = match self.fields.nodes[parent].children {
                Children::One(name, id) => (name, Some(id)),
                Children::Many(_) => {
                    let name = segments(path).next().expect("path has a first segment");
                    (name, self.fields.edges.get(&(parent, name)).copied())
                }
                Children::Empty => break,
            };
            self.node = None;
            let Some(id) = next else { break };
            let Some(tail) = path.strip_prefix(label) else {
                break;
            };
            if !tail.is_empty() && !tail.starts_with(['.', '[']) {
                break;
            }
            let node = &self.fields.nodes[id];
            if node.terminal {
                self.covered = true;
                if visit {
                    node.matched.store(true, Ordering::Relaxed);
                }
                if matches!(node.children, Children::Empty) {
                    break;
                }
            }
            self.node = Some(id);
            if tail.is_empty() {
                break;
            }
            path = tail.strip_prefix('.').unwrap_or(tail);
        }
        self
    }

    fn active(self) -> bool {
        if self.partial {
            self.covered || self.node.is_some()
        } else {
            !self.covered
        }
    }
}

/// A suffix of a selector being checked against a derived declaration.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct Selector<'a> {
    path: &'a str,
    full: &'a str,
    batch: &'a [(&'a str, &'a AtomicBool)],
    depth: usize,
}

impl<'a> Selector<'a> {
    pub fn field(self) -> (&'a str, Self) {
        let end = self.path.find(['.', '[']).unwrap_or(self.path.len());
        let (name, path) = self.path.split_at(end);
        (name, Self { path, ..self })
    }

    pub fn root(path: &str) -> &str {
        segments(path).next().unwrap_or_default()
    }

    // After a variant name, only a dotted member or a canonical tuple
    // position can start a field selector.
    pub fn member(self) -> Option<(&'a str, Self)> {
        if let Some(path) = self.path.strip_prefix('.') {
            let (name, rest) = Self { path, ..self }.field();
            return (!name.is_empty()).then_some((name, rest));
        }
        let (_, path) = parse_index(self.path)?;
        Some((
            &self.path[..self.path.len() - path.len()],
            Self { path, ..self },
        ))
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
                        ..self
                    },
                )
            })
    }

    pub fn index<T>(self, items: &[T], visit: impl FnOnce(&T, Self) -> bool) -> bool {
        let Some((index, path)) = parse_index(self.path) else {
            return false;
        };
        items
            .get(index)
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
        let offset = self.full.len() - self.path.len();
        let prefix = &self.full[..offset + 2];
        let start = self.batch.partition_point(|(path, _)| *path < prefix);
        let tail = &self.batch[start..];
        let batch = &tail[..tail.partition_point(|(path, _)| path.starts_with(prefix))];
        if batch.len() < 2 {
            return entries.any(|(key, value)| {
                let target = buffer.key(FieldTarget::new(""), key);
                self.path
                    .strip_prefix(target.field_name())
                    .is_some_and(|path| visit(key, value, Self { path, ..self }))
            });
        }

        // Resolve every suffix under a displayed key in the same pass. A
        // nested map receives only selectors sharing this exact key prefix.
        let mut pending = batch;
        for (key, value) in entries {
            let target = buffer.key(FieldTarget::new(""), key);
            let label = target.field_name();
            let start = pending.partition_point(|(path, _)| &path[offset..] < label);
            let tail = &pending[start..];
            let group =
                &tail[..tail.partition_point(|(path, _)| path[offset..].starts_with(label))];
            for &(full, matched) in group {
                if matched.load(Ordering::Relaxed) {
                    continue;
                }
                let path = &full[offset + label.len()..];
                if visit(
                    key,
                    value,
                    Self {
                        path,
                        full,
                        batch: group,
                        ..self
                    },
                ) {
                    matched.store(true, Ordering::Relaxed);
                }
            }
            // A sparse request can be complete long before the map ends.
            // Each resolved prefix leaves the search range only once.
            while let Some((_, matched)) = pending.first() {
                if !matched.load(Ordering::Relaxed) {
                    break;
                }
                pending = &pending[1..];
            }
            if pending.is_empty() {
                return true;
            }
        }
        // A recursive entry lookup may already have matched this path while
        // checking an earlier suffix. Consult the shared result in either case.
        batch
            .binary_search_by_key(&self.full, |&(full, _)| full)
            .is_ok_and(|i| batch[i].1.load(Ordering::Relaxed))
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Selection<'a> {
    Full,
    Indexed(Cursor<'a>),
    Filter(&'a (dyn Fn(&Namespace) -> bool + Sync)),
}

impl<'a> Selection<'a> {
    pub(crate) fn indexed(fields: &'a Fields<'a>, partial: bool) -> Self {
        Self::Indexed(Cursor {
            fields,
            node: (!fields.ordered.is_empty()).then_some(0),
            covered: false,
            partial,
        })
    }

    pub(crate) fn child(self, field: &str) -> Self {
        match self {
            Self::Indexed(cursor) => Self::Indexed(cursor.descend(field, false)),
            other => other,
        }
    }

    pub(crate) fn active(self) -> bool {
        match self {
            Self::Indexed(cursor) => cursor.active(),
            _ => true,
        }
    }

    pub(crate) fn includes(self, path: &str) -> bool {
        match self {
            Self::Indexed(cursor) => cursor.descend(path, true).active(),
            _ => true,
        }
    }
}

fn descendant(path: &str, parent: &str) -> bool {
    path.strip_prefix(parent)
        .is_some_and(|rest| rest.starts_with('.') || rest.starts_with('['))
}

// Split only outside quoted keys. Keep empty or malformed segments distinct
// so e.g. rows.[0] cannot match the canonical rows[0] entry.
pub(super) fn segments(path: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(path);
    std::iter::from_fn(move || {
        let current = rest.take()?;
        let mut quote = false;
        let mut escape = false;
        for (i, byte) in current.bytes().enumerate() {
            match byte {
                _ if escape => escape = false,
                b'\\' if quote => escape = true,
                b'"' => quote = !quote,
                b'.' if !quote => {
                    let next = &current[i + 1..];
                    if next.starts_with('[') {
                        return Some(current);
                    }
                    rest = Some(next);
                    return Some(&current[..i]);
                }
                b'[' if i > 0 && !quote => {
                    rest = Some(&current[i..]);
                    return Some(&current[..i]);
                }
                _ => {}
            }
        }
        Some(current)
    })
}

#[cfg(test)]
mod tests {
    use super::{Fields, Selection, segments};

    #[test]
    fn selected_fields_match_only_boundaries() {
        let fields = Fields::new(["profile.email"]);
        let selection = Selection::indexed(&fields, true);

        assert!(selection.includes("profile"));
        assert!(selection.includes("profile.email"));
        assert!(!selection.includes("profiled"));
        assert!(!selection.includes("profile.email_address"));
        assert!(fields.verify(|_| false).is_ok());
    }

    #[test]
    fn selected_collection_index_is_not_matched_by_its_parent() {
        let fields = Fields::new(["items[0].email"]);
        let selection = Selection::indexed(&fields, true);

        assert!(selection.includes("items"));
        assert!(fields.verify(|_| false).is_err());
        assert!(selection.includes("items[0].email"));
        assert!(fields.verify(|_| false).is_ok());
    }

    #[test]
    fn path_ancestors_ignore_separators_inside_map_keys() {
        assert_eq!(
            segments(r#"values["a.b"].email"#).collect::<Vec<_>>(),
            ["values", r#"["a.b"]"#, "email"]
        );
    }
}
