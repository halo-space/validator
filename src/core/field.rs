use std::time::SystemTime;

use super::group::FieldMeta;
use super::{Access, Context, Items, Namespace, Params, Request, Value};

enum Source<'a> {
    Given {
        namespace: &'a Namespace,
        struct_namespace: &'a Namespace,
        field: &'a str,
        struct_field: &'a str,
    },
    Bound(&'a FieldMeta<'a>, Option<&'a Request>, &'a Context<'a>),
}

#[derive(Clone)]
pub(crate) struct Paths {
    pub(super) rust: Namespace,
    pub(super) external: Option<Box<super::names::External>>,
}

impl From<Namespace> for Paths {
    fn from(rust: Namespace) -> Self {
        Self {
            rust,
            external: None,
        }
    }
}

impl Paths {
    pub(crate) fn error(
        self,
        field: &str,
        kind: super::Kind,
        rule: &str,
        reason: &str,
        params: Params,
    ) -> super::FieldError {
        super::FieldError::new(
            self,
            field.to_owned(),
            kind,
            rule.to_owned(),
            (rule != reason).then(|| reason.to_owned()),
            params,
        )
    }
}

impl FieldMeta<'_> {
    // A later rule may still borrow these paths. Once the group stops,
    // transfer both names directly into the final error.
    pub(super) fn error_paths(&mut self, context: &Context<'_>, last: bool) -> Paths {
        let cached = if last {
            self.namespace.take()
        } else {
            self.namespace.get().cloned()
        };
        cached.unwrap_or_else(|| context.paths(self.target))
    }

    fn paths(&self, context: &Context<'_>) -> &Paths {
        self.namespace.get_or_init(|| context.paths(self.target))
    }
}

/// The value and context supplied to a [`crate::Rule`].
pub struct Field<'a> {
    source: Source<'a>,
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
    pub(crate) request: Option<&'a Request>,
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
            source: Source::Given {
                namespace,
                struct_namespace,
                field,
                struct_field,
            },
            params,
            value,
            access: None,
            items: None,
            now: SystemTime::now(),
        }
    }

    pub(crate) fn for_validation(
        parts: FieldParts<'a>,
        context: &'a Context<'a>,
        access: Option<&'a dyn Access>,
        items: Option<&'a dyn Items>,
    ) -> Self {
        Self {
            source: Source::Bound(parts.meta, parts.request, context),
            params: parts.params,
            value: parts.value,
            access,
            items,
            now: context.now(),
        }
    }

    /// Borrows the data bound by [crate::Validator::with_context] or
    /// [crate::Compiled::with_context] during rule execution. Returns `None`
    /// during preflight, without a context, or when the type differs.
    pub fn context<T: 'static>(&self) -> Option<&T> {
        match self.source {
            Source::Given { .. } => None,
            Source::Bound(_, request, _) => request?.downcast_ref(),
        }
    }

    /// Returns the runtime namespace for this field.
    pub fn namespace(&self) -> &Namespace {
        match self.source {
            Source::Given { namespace, .. } => namespace,
            Source::Bound(meta, _, context) => {
                let paths = meta.paths(context);
                paths
                    .external
                    .as_ref()
                    .map_or(&paths.rust, |e| &e.namespace)
            }
        }
    }

    /// Returns the namespace based on Rust struct field names.
    pub fn struct_namespace(&self) -> &Namespace {
        match self.source {
            Source::Given {
                struct_namespace, ..
            } => struct_namespace,
            Source::Bound(meta, _, context) => &meta.paths(context).rust,
        }
    }

    /// Returns the runtime field name.
    pub fn field(&self) -> &str {
        match self.source {
            Source::Given { field, .. } => field,
            Source::Bound(meta, _, context) if context.mapped() => meta
                .paths(context)
                .external
                .as_ref()
                .map_or(meta.target.field_name, |e| &e.field),
            Source::Bound(meta, ..) => meta.target.field_name,
        }
    }

    /// Returns the Rust struct field name.
    pub fn struct_field(&self) -> &str {
        match self.source {
            Source::Given { struct_field, .. } => struct_field,
            Source::Bound(meta, ..) => meta.target.field_name,
        }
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

    pub(crate) fn sibling_kind(&self, name: &str) -> Option<super::Kind> {
        self.access?.field(name).map(|field| field.kind())
    }

    pub(crate) fn items(&self) -> Option<&dyn Items> {
        self.items
    }
}
