use std::time::SystemTime;

use super::group::FieldMeta;
use super::{Access, Context, Items, Namespace, Params, Value};
use crate::target::namespace_for;

enum Paths<'a> {
    Given(&'a Namespace, &'a Namespace),
    Deferred(&'a FieldMeta<'a>),
}

/// The value and context supplied to a [`crate::Rule`].
pub struct Field<'a> {
    paths: Paths<'a>,
    field: &'a str,
    struct_field: &'a str,
    params: &'a Params,
    value: &'a dyn Value,
    access: Option<&'a dyn Access>,
    items: Option<&'a dyn Items>,
    now: SystemTime,
}

pub(crate) struct FieldParts<'a> {
    pub(crate) meta: &'a FieldMeta<'a>,
    pub(crate) params: &'a Params,
    pub(crate) value: &'a dyn Value,
}

impl<'a> Field<'a> {
    /// Creates a field context for custom validation execution.
    pub fn new(
        namespace: &'a Namespace,
        struct_namespace: &'a Namespace,
        field: &'a str,
        struct_field: &'a str,
        params: &'a Params,
        value: &'a dyn Value,
    ) -> Self {
        Self {
            paths: Paths::Given(namespace, struct_namespace),
            field,
            struct_field,
            params,
            value,
            access: None,
            items: None,
            now: SystemTime::now(),
        }
    }

    pub(crate) fn for_validation(
        parts: FieldParts<'a>,
        context: &Context<'_>,
        access: Option<&'a dyn Access>,
        items: Option<&'a dyn Items>,
    ) -> Self {
        Self {
            paths: Paths::Deferred(parts.meta),
            field: parts.meta.target.field_name,
            struct_field: parts.meta.target.field_name,
            params: parts.params,
            value: parts.value,
            access,
            items,
            now: context.now(),
        }
    }

    /// Returns the runtime namespace for this field.
    pub fn namespace(&self) -> &Namespace {
        match self.paths {
            Paths::Given(path, _) => path,
            Paths::Deferred(meta) => meta
                .namespace
                .get_or_init(|| Namespace::new(namespace_for(meta.target.type_name, self.field))),
        }
    }

    /// Returns the namespace based on Rust struct field names.
    pub fn struct_namespace(&self) -> &Namespace {
        match self.paths {
            Paths::Given(_, path) => path,
            Paths::Deferred(_) => self.namespace(),
        }
    }

    /// Returns the runtime field name.
    pub fn field(&self) -> &str {
        self.field
    }

    /// Returns the Rust struct field name.
    pub fn struct_field(&self) -> &str {
        self.struct_field
    }

    /// Returns the parameters bound by the rule signature.
    pub fn params(&self) -> &Params {
        self.params
    }

    /// Returns the value being validated.
    pub fn value(&self) -> &dyn Value {
        self.value
    }

    /// Returns a declared sibling or nested target value.
    pub fn sibling<'b>(&'b self, name: &'b str) -> Option<&'b dyn Value> {
        self.access
            .and_then(|access| access.field(name))
            .map(|field| field.value())
    }

    /// Returns the captured time shared by the current validation run.
    pub fn now(&self) -> SystemTime {
        self.now
    }

    pub(crate) fn sibling_kind(&self, name: &str) -> Result<Option<super::Kind>, super::Error> {
        let Some(field) = self.access.and_then(|access| access.field(name)) else {
            return Ok(None);
        };
        let kind = field.kind();
        // A dynamic number outside the supported range is bad data, not
        // an unsupported condition type, even if the sibling comes later.
        if kind == super::Kind::Other
            && let Some(error) = field.value().__input_error()
        {
            return Err(error);
        }
        Ok(Some(kind))
    }

    pub(crate) fn items(&self) -> Option<&dyn Items> {
        self.items
    }
}
