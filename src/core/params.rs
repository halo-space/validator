use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, OnceLock};

// The same compiled rule can be evaluated against several numeric kinds.
// Keep exact integer and float representations independent.
pub(crate) struct Limits {
    pub(crate) signed: Option<i128>,
    pub(crate) unsigned: Option<u128>,
    pub(crate) single: Option<f64>,
    pub(crate) double: Option<f64>,
}

#[derive(Clone)]
struct Bound {
    value: Param,
    limits: OnceLock<Arc<Limits>>,
}

impl Bound {
    fn new(value: Param) -> Self {
        Self {
            value,
            limits: OnceLock::new(),
        }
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

#[derive(Clone, Debug, Default, Eq, PartialEq)]
/// Parameters bound and validated against a rule [`crate::Signature`].
pub struct Params {
    values: BTreeMap<String, Bound>,
}

impl Params {
    /// Creates an empty parameter set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts one text parameter.
    pub fn insert(&mut self, name: impl Into<String>, value: impl Into<String>) {
        self.values
            .insert(name.into(), Bound::new(Param::Text(value.into())));
    }

    /// Inserts one list parameter.
    pub fn insert_list(&mut self, name: impl Into<String>, values: Vec<String>) {
        self.values
            .insert(name.into(), Bound::new(Param::List(values)));
    }

    /// Inserts one name/value-pairs parameter.
    pub fn insert_pairs(&mut self, name: impl Into<String>, values: Vec<(String, String)>) {
        self.values
            .insert(name.into(), Bound::new(Param::Pairs(values)));
    }

    pub(crate) fn limits(&self, name: &str) -> Option<&Limits> {
        let bound = self.values.get(name)?;
        let Param::Text(text) = &bound.value else {
            return None;
        };
        Some(bound.limits.get_or_init(|| {
            Arc::new(Limits {
                signed: text.parse().ok(),
                unsigned: text.parse().ok(),
                single: super::FloatKind::F32.limit(text),
                double: super::FloatKind::F64.limit(text),
            })
        }))
    }

    /// Returns a text parameter by name.
    pub fn text(&self, name: &str) -> Option<&str> {
        match self.values.get(name).map(|bound| &bound.value) {
            Some(Param::Text(value)) => Some(value),
            Some(Param::List(_) | Param::Pairs(_)) | None => None,
        }
    }

    /// Returns a list parameter by name.
    pub fn list(&self, name: &str) -> Option<&[String]> {
        match self.values.get(name).map(|bound| &bound.value) {
            Some(Param::List(values)) => Some(values),
            Some(Param::Text(_) | Param::Pairs(_)) | None => None,
        }
    }

    /// Returns a pairs parameter by name.
    pub fn pairs(&self, name: &str) -> Option<&[(String, String)]> {
        match self.values.get(name).map(|bound| &bound.value) {
            Some(Param::Pairs(values)) => Some(values),
            Some(Param::Text(_) | Param::List(_)) | None => None,
        }
    }

    /// Returns whether no parameters are bound.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Iterates over bound parameters in name order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Param)> {
        self.values
            .iter()
            .map(|(name, value)| (name.as_str(), &value.value))
    }
}
