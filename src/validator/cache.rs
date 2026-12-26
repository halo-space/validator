use std::sync::Arc;

use crate::Error;
use crate::core::{Cached, Group, Local, Spec, parse_expression};

use super::Validator;

#[derive(Clone, Eq)]
pub(super) struct SpecKey {
    spec: &'static Spec,
    items: bool,
}

impl std::hash::Hash for SpecKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (self.spec, self.items).hash(state);
    }
}

impl PartialEq for SpecKey {
    fn eq(&self, other: &Self) -> bool {
        self.items == other.items
            && (std::ptr::eq(self.spec, other.spec) || self.spec == other.spec)
    }
}

thread_local! {
    static COMPILED: Local<Arc<str>, Group> = const { Local::new() };
    static SPECS: Local<SpecKey, Group> = const { Local::new() };
}

impl Validator {
    fn bind(&self, expression: &Arc<str>) -> Result<Group, Error> {
        if let Some(exprs) = self.expression_cache.get(expression.as_ref()) {
            self.metrics.hit_expression();
            return Group::compile(&exprs, &self.config.registry);
        }
        self.metrics.miss_expression();
        let exprs = parse_expression(expression)?;
        if self.config.cache.expression == 0 {
            return Group::compile(&exprs, &self.config.registry);
        }
        let exprs = self.expression_cache.insert(expression.clone(), exprs);
        Group::compile(&exprs, &self.config.registry)
    }

    pub(super) fn group(&self, expression: &str) -> Result<Arc<Cached<Arc<str>, Group>>, Error> {
        if let Some(group) = self
            .compiled_cache
            .get_local(expression, expression, &COMPILED)
        {
            self.metrics.hit_compiled();
            return Ok(group);
        }
        self.metrics.miss_compiled();
        // Both indexes can retain the same expression without copying its bytes.
        let key = Arc::from(expression);
        let group = self.bind(&key)?;
        Ok(self.compiled_cache.insert(key, group))
    }

    pub(super) fn compile_spec(
        &self,
        spec: &'static Spec,
        items: bool,
    ) -> Result<Arc<Cached<SpecKey, Group>>, Error> {
        let key = SpecKey { spec, items };
        // The literal address only selects a worker-local slot. Equal
        // declarations at different sites still share one compiled group.
        let hint = (std::ptr::from_ref(spec), items);
        if let Some(group) = self.spec_cache.get_local(&key, hint, &SPECS) {
            self.metrics.hit_spec();
            return Ok(group);
        }
        self.metrics.miss_spec();
        let group = Group::compile_spec(key.spec, &self.config.registry, items)?;
        Ok(self.spec_cache.insert(key, group))
    }
}
