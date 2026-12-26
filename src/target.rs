use std::fmt::{self, Write as _};
use std::io::Write as _;

use crate::{Error, FieldError, Kind, Namespace, Params};

// Generated fields and schema fields use the same name for both namespaces.
// Only the public Field::new constructor can supply distinct names.
#[derive(Clone, Copy)]
#[doc(hidden)]
pub struct FieldTarget<'a> {
    pub(crate) type_name: &'a str,
    pub(crate) field_name: &'a str,
}

impl<'a> FieldTarget<'a> {
    pub fn new(type_name: &'a str, field_name: &'a str) -> Self {
        Self {
            type_name,
            field_name,
        }
    }

    pub fn field_name(&self) -> &str {
        self.field_name
    }

    pub(crate) fn value() -> Self {
        Self::new("", "$value")
    }
}

/// Scratch space owned by one generated collection loop. Each borrowed
/// target expires before the next iteration can overwrite the path.
#[doc(hidden)]
#[derive(Default)]
pub struct Path {
    bytes: Vec<u8>,
    key: String,
}

impl Path {
    pub fn index<'a>(&'a mut self, parent: FieldTarget<'a>, index: usize) -> FieldTarget<'a> {
        self.bytes.clear();
        self.bytes.extend_from_slice(parent.field_name.as_bytes());
        self.bytes.push(b'[');
        write!(&mut self.bytes, "{index}").expect("writing to a Vec");
        self.bytes.push(b']');
        self.target(parent.type_name)
    }

    pub fn key<'a>(
        &'a mut self,
        parent: FieldTarget<'a>,
        key: impl fmt::Display,
    ) -> FieldTarget<'a> {
        self.key.clear();
        write!(&mut self.key, "{key}").expect("formatting a map key");
        self.bytes.clear();
        self.bytes.extend_from_slice(parent.field_name.as_bytes());
        self.bytes.push(b'[');
        serde_json::to_writer(&mut self.bytes, &self.key).expect("serializing a map key string");
        self.bytes.push(b']');
        self.target(parent.type_name)
    }

    fn target<'a>(&'a self, type_name: &'a str) -> FieldTarget<'a> {
        FieldTarget::new(
            type_name,
            std::str::from_utf8(&self.bytes).expect("path contains only UTF-8"),
        )
    }
}

pub(crate) fn field_error(
    target: FieldTarget<'_>,
    kind: Kind,
    rule: &str,
    reason: &str,
    params: Params,
) -> FieldError {
    let namespace = Namespace::new(namespace_for(target.type_name, target.field_name));

    FieldError::new(
        namespace,
        target.field_name.to_owned(),
        kind,
        rule.to_owned(),
        (rule != reason).then(|| reason.to_owned()),
        params,
    )
}

pub(crate) fn push_nested_errors(
    errors: &mut Vec<FieldError>,
    target: FieldTarget<'_>,
    nested: Error,
) {
    if let Some(mut fields) = nested.into_fields() {
        let parent = namespace_for(target.type_name, target.field_name);
        for error in &mut fields {
            error.rebase(&parent);
        }
        if errors.is_empty() {
            *errors = fields;
        } else {
            errors.append(&mut fields);
        }
    }
}

pub(crate) fn namespace_for(type_name: &str, field_name: &str) -> String {
    if type_name.is_empty() {
        return field_name.to_owned();
    }
    let mut path = String::with_capacity(type_name.len() + 1 + field_name.len());
    path.push_str(type_name);
    path.push('.');
    path.push_str(field_name);
    path
}
