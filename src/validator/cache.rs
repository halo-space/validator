use std::sync::Arc;

use crate::Error;
use crate::core::{Expr, Group, Spec, parse_expression};
use crate::schema::Tree;

use super::Validator;

#[derive(Clone, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(super) struct SpecKey {
    spec: &'static Spec,
    items: bool,
}

impl Validator {
    fn parse(&self, expression: &str) -> Result<Arc<Vec<Expr>>, Error> {
        if let Some(exprs) = self.expression_cache.get(expression) {
            self.metrics.hit_expression();
            return Ok(exprs);
        }
        self.metrics.miss_expression();
        let exprs = Arc::new(parse_expression(expression)?);
        Ok(self.expression_cache.insert(expression.to_owned(), exprs))
    }

    pub(super) fn group(&self, expression: &str) -> Result<Arc<Group>, Error> {
        if let Some(group) = self.compiled_cache.get(expression) {
            self.metrics.hit_compiled();
            return Ok(group);
        }
        self.metrics.miss_compiled();
        let exprs = self.parse(expression)?;
        let group = Arc::new(Group::compile(exprs.as_ref(), &self.config.registry)?);
        Ok(self.compiled_cache.insert(expression.to_owned(), group))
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
    ) -> Result<Arc<Group>, Error> {
        let key = SpecKey { spec, items };
        if let Some(group) = self.spec_cache.get(&key) {
            self.metrics.hit_spec();
            return Ok(group);
        }
        self.metrics.miss_spec();
        let group = Arc::new(Group::compile_spec(key.spec, &self.config.registry, items)?);
        Ok(self.spec_cache.insert(key, group))
    }
}
