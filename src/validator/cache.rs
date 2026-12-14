use std::sync::Arc;

use crate::Error;
use crate::core::{Cached, Group, Local, Spec, parse_expression};
use crate::schema::Tree;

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

    pub(super) fn schema_tree(&self) -> Result<Arc<Tree>, Error> {
        let schema = self.schema.as_ref().ok_or(Error::MissingSchema)?;
        if let Some(tree) = self.schema_cache.get() {
            self.metrics.hit_schema();
            return Ok(Arc::clone(tree));
        }
        if self.config.cache.schema == 0 {
            self.metrics.miss_schema();
            return schema
                .compile(&self.config.registry, self.config.depth)
                .map(Arc::new);
        }
        // Serialize cold compilation only. A failed compilation leaves the cell empty.
        let _guard = self
            .schema_gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(tree) = self.schema_cache.get() {
            self.metrics.hit_schema();
            return Ok(Arc::clone(tree));
        }
        self.metrics.miss_schema();
        let tree = Arc::new(schema.compile(&self.config.registry, self.config.depth)?);
        Ok(Arc::clone(self.schema_cache.get_or_init(|| tree)))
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
