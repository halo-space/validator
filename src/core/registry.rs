use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};

use super::spec::{Expr, parse_expression};
use super::{Error, Runner};
use crate::rules::Handler;

#[derive(Clone)]
pub(crate) enum Entry {
    Rule { handler: Handler, extension: bool },
    Alias(Vec<Expr>),
}

#[derive(Clone, Default)]
pub(crate) struct Registry {
    shared: Option<&'static BTreeMap<String, Entry>>,
    values: BTreeMap<String, Entry>,
}

impl Registry {
    pub(crate) fn new() -> Result<Self, Error> {
        static SHARED: OnceLock<BTreeMap<String, Entry>> = OnceLock::new();
        // Publish only a complete table. A failed registration remains fallible
        // for Config::try_new and never exposes a partially built registry.
        if SHARED.get().is_none() {
            static INIT: Mutex<()> = Mutex::new(());
            let _guard = INIT
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if SHARED.get().is_none() {
                let mut rules = Self::default();
                crate::rules::load(&mut rules)?;
                crate::rules::load_aliases(&mut rules)?;
                SHARED.get_or_init(|| rules.values);
            }
        }
        let mut registry = Self {
            shared: SHARED.get(),
            values: BTreeMap::new(),
        };
        crate::rules::load_local(&mut registry)?;
        Ok(registry)
    }

    #[cfg(feature = "format")]
    pub(crate) fn cache(&mut self, capacity: usize) {
        if let Some(Entry::Rule { handler, .. }) = self.values.get_mut("regex") {
            *handler = Handler::regex(capacity);
        }
    }

    pub(crate) fn handler(&mut self, name: String, handler: Handler) -> Result<(), Error> {
        self.insert(name, handler, false)
    }

    // Public extensions may consult any sibling, even with a plain signature.
    // Built-in rules can have validator-local state without reading siblings.
    pub(crate) fn extension<R: Runner + 'static>(
        &mut self,
        name: impl Into<String>,
        rule: R,
    ) -> Result<(), Error> {
        self.insert(name.into(), Handler::Erased(Arc::new(rule)), true)
    }

    fn insert(&mut self, name: String, handler: Handler, extension: bool) -> Result<(), Error> {
        validate_name(&name).map_err(|name| Error::InvalidRuleName { name })?;
        if self.contains(&name) {
            return Err(Error::DuplicateName { name });
        }
        self.values.insert(name, Entry::Rule { handler, extension });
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
        self.values.get(name).or_else(|| self.shared?.get(name))
    }

    fn contains(&self, name: &str) -> bool {
        CONTROL_NAMES.contains(&name) || self.get(name).is_some()
    }

    #[cfg(test)]
    pub(crate) fn rule_names(&self) -> impl Iterator<Item = &str> {
        self.values
            .iter()
            .chain(self.shared.into_iter().flatten())
            .filter_map(|(name, entry)| {
                matches!(entry, Entry::Rule { .. }).then_some(name.as_str())
            })
    }

    #[cfg(test)]
    pub(crate) fn alias_names(&self) -> impl Iterator<Item = &str> {
        self.values
            .iter()
            .chain(self.shared.into_iter().flatten())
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

#[cfg(test)]
mod tests {
    use super::{Entry, Handler, Registry};
    use crate::Error;

    #[test]
    fn all_builtins_dispatch_directly() {
        let registry = Registry::new().unwrap();
        for name in registry.rule_names() {
            assert!(
                !matches!(
                    registry.get(name),
                    Some(Entry::Rule {
                        handler: Handler::Erased(_),
                        ..
                    })
                ),
                "{name}"
            );
        }
    }

    #[test]
    fn configurations_share_only_stateless_entries() {
        let mut a = Registry::new().unwrap();
        let b = Registry::new().unwrap();
        assert!(std::ptr::eq(
            a.get("required").unwrap(),
            b.get("required").unwrap()
        ));
        assert!(matches!(
            a.alias("required", "min=2"),
            Err(Error::DuplicateName { .. })
        ));
        a.alias("local", "required").unwrap();
        assert!(b.get("local").is_none());
        #[cfg(feature = "format")]
        {
            assert!(std::ptr::eq(
                a.get("iscolor").unwrap(),
                b.get("iscolor").unwrap()
            ));
            assert!(!std::ptr::eq(
                a.get("regex").unwrap(),
                b.get("regex").unwrap()
            ));
            assert!(matches!(
                a.alias("regex", "required"),
                Err(Error::DuplicateName { .. })
            ));
        }
    }
}
