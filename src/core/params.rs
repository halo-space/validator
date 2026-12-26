mod characters;
mod lowercase;

use lowercase::Lowercase;
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;
use std::sync::{Arc, OnceLock};

// The same compiled rule can be evaluated against several numeric kinds.
// Keep exact integer and float representations independent.
pub(crate) struct Limits {
    pub(crate) signed: Option<i128>,
    pub(crate) unsigned: Option<u128>,
    pub(crate) single: Option<f64>,
    pub(crate) double: Option<f64>,
}

// A bound parameter has only one shape. Keep one pointer in the common
// case and share parsed data across cloned error parameters.
enum Parsed {
    Limits(Limits),
    Characters(OnceLock<characters::Set>),
    Lowercase(String),
    List(List),
}

#[derive(Default)]
struct List {
    exact: OnceLock<Vec<usize>>,
    lowercase: OnceLock<Lowercase>,
    signed: Candidates<i128>,
    unsigned: Candidates<u128>,
}

type Candidates<T> = OnceLock<Result<Vec<T>, usize>>;

#[derive(Clone)]
struct Bound {
    value: Param,
    parsed: OnceLock<Arc<Parsed>>,
}

impl Bound {
    fn new(value: Param) -> Self {
        Self {
            value,
            parsed: OnceLock::new(),
        }
    }

    fn list_cache(&self) -> &List {
        let parsed = self
            .parsed
            .get_or_init(|| Arc::new(Parsed::List(List::default())));
        let Parsed::List(cache) = parsed.as_ref() else {
            unreachable!("list parameter has a text cache")
        };
        cache
    }
}

impl fmt::Debug for Bound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.value.fmt(f)
    }
}

impl PartialEq for Bound {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}
impl Eq for Bound {}

#[derive(Clone, Debug, Eq, PartialEq)]
/// A bound validation parameter.
pub enum Param {
    /// One text value.
    Text(String),
    /// An ordered list of values.
    List(Vec<String>),
    /// An ordered list of name/value pairs.
    Pairs(Vec<(String, String)>),
}

impl fmt::Display for Param {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(value) => f.write_str(value),
            Self::List(values) => f.write_str(&values.join(",")),
            Self::Pairs(values) => {
                for (index, (name, value)) in values.iter().enumerate() {
                    if index > 0 {
                        f.write_str(",")?;
                    }
                    write!(f, "{name}={value}")?;
                }
                Ok(())
            }
        }
    }
}

type Values = BTreeMap<String, Bound>;

/// Parameters bound and validated against a rule [`crate::Signature`].
/// Clones share storage until one copy is modified.
#[derive(Clone, Default, Eq, PartialEq)]
pub struct Params {
    // Rules without parameters need no allocation or reference count.
    values: Option<Arc<Values>>,
}

impl fmt::Debug for Params {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Params")
            .field("values", self.values())
            .finish()
    }
}

impl Params {
    /// Creates an empty parameter set.
    pub fn new() -> Self {
        Self::default()
    }

    fn values(&self) -> &Values {
        static EMPTY: Values = Values::new();
        self.values.as_deref().unwrap_or(&EMPTY)
    }

    fn values_mut(&mut self) -> &mut Values {
        Arc::make_mut(self.values.get_or_insert_with(Arc::default))
    }

    /// Inserts one text parameter.
    pub fn insert(&mut self, name: impl Into<String>, value: impl Into<String>) {
        self.values_mut()
            .insert(name.into(), Bound::new(Param::Text(value.into())));
    }

    /// Inserts one list parameter.
    pub fn insert_list(&mut self, name: impl Into<String>, values: Vec<String>) {
        self.values_mut()
            .insert(name.into(), Bound::new(Param::List(values)));
    }

    /// Inserts one name/value-pairs parameter.
    pub fn insert_pairs(&mut self, name: impl Into<String>, values: Vec<(String, String)>) {
        self.values_mut()
            .insert(name.into(), Bound::new(Param::Pairs(values)));
    }

    pub(crate) fn limits(&self, name: &str) -> Option<&Limits> {
        let bound = self.values().get(name)?;
        let Param::Text(text) = &bound.value else {
            return None;
        };
        let parsed = bound.parsed.get_or_init(|| {
            Arc::new(Parsed::Limits(Limits {
                signed: text.parse().ok(),
                unsigned: text.parse().ok(),
                single: super::FloatKind::F32.limit(text),
                double: super::FloatKind::F64.limit(text),
            }))
        });
        match parsed.as_ref() {
            Parsed::Limits(limits) => Some(limits),
            _ => unreachable!("text parameter has a list cache"),
        }
    }

    pub(crate) fn contains_exact(&self, name: &str, value: &str) -> Option<bool> {
        let bound = self.values().get(name)?;
        let Param::List(values) = &bound.value else {
            return None;
        };
        let (first, rest) = values.split_first()?;
        if first == value {
            return Some(true);
        }
        // Short lists and one-off checks are cheaper to scan. Build an
        // index only on reuse, without cloning candidate strings or
        // changing the original spelling and order exposed in errors.
        if values.len() <= 32 {
            return Some(rest.iter().any(|candidate| candidate == value));
        }
        if bound.parsed.get().is_none() {
            bound.list_cache();
            return Some(rest.iter().any(|candidate| candidate == value));
        }
        let index = bound.list_cache().exact.get_or_init(|| {
            let mut indices: Vec<_> = (1..values.len()).collect();
            indices.sort_unstable_by_key(|&i| values[i].as_str());
            indices
        });
        Some(
            index
                .binary_search_by_key(&value, |&i| values[i].as_str())
                .is_ok(),
        )
    }

    pub(crate) fn signed(&self, name: &str) -> Option<Result<&[i128], &str>> {
        self.integers(name, |cache| &cache.signed)
    }

    pub(crate) fn unsigned(&self, name: &str) -> Option<Result<&[u128], &str>> {
        self.integers(name, |cache| &cache.unsigned)
    }

    fn integers<T: FromStr + Ord + 'static>(
        &self,
        name: &str,
        select: fn(&List) -> &Candidates<T>,
    ) -> Option<Result<&[T], &str>> {
        let bound = self.values().get(name)?;
        let Param::List(values) = &bound.value else {
            return None;
        };
        let cache = bound.list_cache();
        // Validate in declaration order. Sorting the private copy leaves
        // the original order and spelling intact for error reporting.
        let result = select(cache).get_or_init(|| {
            let mut numbers = Vec::with_capacity(values.len());
            for (index, value) in values.iter().enumerate() {
                numbers.push(value.parse().map_err(|_| index)?);
            }
            numbers.sort_unstable();
            numbers.dedup();
            Ok(numbers)
        });
        Some(result.as_deref().map_err(|&index| values[index].as_str()))
    }

    /// Returns a text parameter by name.
    pub fn text(&self, name: &str) -> Option<&str> {
        match self.values().get(name).map(|bound| &bound.value) {
            Some(Param::Text(value)) => Some(value),
            Some(Param::List(_) | Param::Pairs(_)) | None => None,
        }
    }

    /// Returns a list parameter by name.
    pub fn list(&self, name: &str) -> Option<&[String]> {
        match self.values().get(name).map(|bound| &bound.value) {
            Some(Param::List(values)) => Some(values),
            Some(Param::Text(_) | Param::Pairs(_)) | None => None,
        }
    }

    /// Returns a pairs parameter by name.
    pub fn pairs(&self, name: &str) -> Option<&[(String, String)]> {
        match self.values().get(name).map(|bound| &bound.value) {
            Some(Param::Pairs(values)) => Some(values),
            Some(Param::Text(_) | Param::List(_)) | None => None,
        }
    }

    /// Returns whether no parameters are bound.
    pub fn is_empty(&self) -> bool {
        self.values.is_none()
    }

    /// Iterates over bound parameters in name order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Param)> {
        self.values()
            .iter()
            .map(|(name, value)| (name.as_str(), &value.value))
    }
}
