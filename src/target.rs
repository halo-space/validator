use std::fmt::{self, Write as _};

use crate::core::Context;
use crate::{FieldError, Kind, Namespace, Params};

// Targets borrow local names. Context resolves the enclosing scopes on demand.
#[derive(Clone, Copy)]
#[doc(hidden)]
pub struct FieldTarget<'a> {
    // Only named Schema fields have a parent prefix. Collection targets
    // already contain their rendered path. Derived scopes live in Context.
    parent: Option<&'a str>,
    pub(crate) field_name: &'a str,
}

impl<'a> FieldTarget<'a> {
    pub fn new(field_name: &'a str) -> Self {
        Self {
            parent: None,
            field_name,
        }
    }

    pub(crate) fn schema(parent: &'a str, field_name: &'a str) -> Self {
        Self {
            parent: Some(parent),
            field_name,
        }
    }

    pub fn field_name(&self) -> &str {
        self.field_name
    }

    pub(crate) fn namespace(self) -> Namespace {
        match self.parent {
            Some(parent) => Namespace::new(crate::schema::namespace(parent, self.field_name)),
            None => Namespace::new(self.field_name),
        }
    }

    pub(crate) fn value() -> Self {
        Self::new("$value")
    }
}

/// Scratch space owned by one generated collection loop. Each borrowed
/// target expires before the next iteration can overwrite the path.
#[doc(hidden)]
#[derive(Default)]
pub struct Path {
    bytes: Vec<u8>,
    text: String,
}

impl Path {
    #[inline]
    pub fn index<'a>(&'a mut self, parent: FieldTarget<'a>, index: usize) -> FieldTarget<'a> {
        self.text.clear();
        self.text.push_str(parent.field_name);
        write!(&mut self.text, "[{index}]").expect("writing to a String");
        FieldTarget::new(&self.text)
    }

    pub fn key<'a>(
        &'a mut self,
        parent: FieldTarget<'a>,
        key: impl fmt::Display,
    ) -> FieldTarget<'a> {
        self.text.clear();
        write!(&mut self.text, "{key}").expect("formatting a map key");
        self.bytes.clear();
        self.bytes.extend_from_slice(parent.field_name.as_bytes());
        self.bytes.push(b'[');
        serde_json::to_writer(&mut self.bytes, &self.text).expect("serializing a map key string");
        self.bytes.push(b']');
        FieldTarget::new(std::str::from_utf8(&self.bytes).expect("path contains only UTF-8"))
    }
}

pub(crate) fn field_error(
    context: &Context<'_>,
    target: FieldTarget<'_>,
    kind: Kind,
    rule: &str,
    reason: &str,
    params: Params,
) -> FieldError {
    FieldError::new(
        context.paths(target),
        target.field_name.to_owned(),
        kind,
        rule.to_owned(),
        (rule != reason).then(|| reason.to_owned()),
        params,
    )
}
