use std::collections::BTreeMap;
use std::sync::Arc;

use super::spec::{Expr, parse_expression};
use super::{Error, Rule};
use crate::rules::Handler;

#[derive(Clone)]
pub(crate) enum Entry {
    Rule(Handler),
    Alias(Vec<Expr>),
}

#[derive(Clone, Default)]
pub(crate) struct Registry {
    values: BTreeMap<String, Entry>,
}

impl Registry {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn rule<R>(&mut self, name: impl Into<String>, rule: R) -> Result<(), Error>
    where
        R: Rule + 'static,
    {
        self.handler(name.into(), Handler::Erased(Arc::new(rule)))
    }

    pub(crate) fn handler(&mut self, name: String, handler: Handler) -> Result<(), Error> {
        validate_name(&name).map_err(|name| Error::InvalidRuleName { name })?;
        if self.contains(&name) {
            return Err(Error::DuplicateName { name });
        }
        self.values.insert(name, Entry::Rule(handler));
        Ok(())
    }

    pub(crate) fn alias(
        &mut self,
        name: impl Into<String>,
        expr: impl AsRef<str>,
    ) -> Result<(), Error> {
        let name = name.into();
        validate_name(&name).map_err(|name| Error::InvalidAliasName { name })?;
        if self.contains(&name) {
            return Err(Error::DuplicateName { name });
        }
        let exprs = parse_expression(expr.as_ref())?;
        self.values.insert(name, Entry::Alias(exprs));
        Ok(())
    }

    pub(crate) fn get(&self, name: &str) -> Option<&Entry> {
        self.values.get(name)
    }

    fn contains(&self, name: &str) -> bool {
        CONTROL_NAMES.contains(&name) || self.values.contains_key(name)
    }

    #[cfg(test)]
    pub(crate) fn rule_names(&self) -> impl Iterator<Item = &str> {
        self.values
            .iter()
            .filter_map(|(name, entry)| matches!(entry, Entry::Rule(_)).then_some(name.as_str()))
    }

    #[cfg(test)]
    pub(crate) fn alias_names(&self) -> impl Iterator<Item = &str> {
        self.values
            .iter()
            .filter_map(|(name, entry)| matches!(entry, Entry::Alias(_)).then_some(name.as_str()))
    }
}

const CONTROL_NAMES: &[&str] = &[
    "alias",
    "check",
    "dive",
    "keys",
    "nested",
    "omitempty",
    "values",
];

fn validate_name(name: &str) -> Result<(), String> {
    let valid = !name.is_empty()
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-');

    if valid { Ok(()) } else { Err(name.to_owned()) }
}
