use std::sync::{Arc, OnceLock};

use regex::Regex as Pattern;

use crate::core::{Cache, Cached};
use crate::{Error, Field, Params, Rule, Signature};

type Slot = OnceLock<Result<Pattern, String>>;

// The registry owns the pool. A compiled action retains only its own slot,
// even after the pool evicts it or the validator is dropped.
#[derive(Clone)]
pub(crate) enum Regex {
    Pool(Arc<Cache<String, Slot>>),
    Bound(Arc<Cached<String, Slot>>),
}

impl Regex {
    pub(crate) fn new(capacity: usize) -> Self {
        Self::Pool(Arc::new(Cache::new(capacity)))
    }

    pub(crate) fn bind(&self, params: &Params) -> Self {
        let Self::Pool(cache) = self else {
            unreachable!("only registry entries can be bound")
        };
        let text = source(params);
        Self::Bound(
            cache
                .get(text)
                .unwrap_or_else(|| cache.insert(text.to_owned(), Slot::new())),
        )
    }

    // Preserve preflight error ordering and share the first compilation
    // across concurrent callers, without holding the cache lock.
    fn pattern(&self, field: &Field<'_>) -> Result<&Pattern, Error> {
        let Self::Bound(slot) = self else {
            unreachable!("only bound rules can execute")
        };
        let result =
            slot.get_or_init(|| Pattern::new(source(field.params())).map_err(|e| e.to_string()));
        result
            .as_ref()
            .map_err(|reason| Error::InvalidRuleExpression {
                expression: format!("regex(pattern={:?})", source(field.params())),
                reason: format!("invalid regex pattern: {reason}"),
            })
    }
}

fn source(params: &Params) -> &str {
    params.text("pattern").expect("bound regex signature")
}

impl Rule for Regex {
    fn signature(&self) -> Signature {
        Signature::text("pattern")
    }

    fn validate_params(&self, field: &Field<'_>) -> Result<(), Error> {
        self.pattern(field).map(|_| ())
    }

    async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
        let Some(value) = field.value().string() else {
            return Ok(false);
        };
        Ok(self.pattern(field)?.is_match(&value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Config, core::Entry, rules::Handler};

    #[test]
    fn capacity_controls_sharing_between_bindings() {
        for capacity in [0, 1, 2] {
            let config = Config::new().cache(capacity);
            let Some(Entry::Rule {
                handler: Handler::Regex(pool),
                ..
            }) = config.registry.get("regex")
            else {
                panic!("missing regex pool");
            };
            let bind = |text: &str| {
                let mut params = Params::new();
                params.insert("pattern", text);
                let Regex::Bound(slot) = pool.bind(&params) else {
                    panic!("missing bound slot")
                };
                slot
            };
            let first = bind("a");
            assert_eq!(Arc::ptr_eq(&first, &bind("a")), capacity != 0);
            let second = bind("b");
            assert!(!Arc::ptr_eq(&first, &second));
            assert_eq!(Arc::ptr_eq(&first, &bind("a")), capacity > 1);
            assert!(first.get().is_none(), "compilation must wait for preflight");
        }
    }
}
