use std::fmt::{self, Write as _};
use std::io::Write as _;

use crate::core::FieldErrorParts;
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
        write!(&mut self.bytes, "{}[{index}]", parent.field_name).expect("writing to a Vec");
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

    FieldError::new(FieldErrorParts {
        struct_namespace: namespace.clone(),
        namespace,
        field: target.field_name.to_owned(),
        struct_field: target.field_name.to_owned(),
        kind,
        code: reason.to_owned(),
        rule: rule.to_owned(),
        reason: reason.to_owned(),
        params,
    })
}

pub(crate) fn push_nested_errors(
    errors: &mut Vec<FieldError>,
    target: FieldTarget<'_>,
    nested: Error,
) {
    if let Some(fields) = nested.into_fields() {
        let parent = namespace_for(target.type_name, target.field_name);
        errors.extend(fields.into_iter().map(|error| {
            let path = nested_namespace(&parent, error.namespace().as_str());
            let struct_path = nested_namespace(&parent, error.struct_namespace().as_str());
            error.rebase(Namespace::new(path), Namespace::new(struct_path))
        }));
    }
}

fn nested_namespace(parent: &str, child: &str) -> String {
    let relative = child
        .split_once('.')
        .map(|(_, relative)| relative)
        .unwrap_or(child);

    if relative.is_empty() {
        parent.to_owned()
    } else {
        format!("{parent}.{relative}")
    }
}

pub(crate) fn namespace_for(type_name: &str, field_name: &str) -> String {
    if type_name.is_empty() {
        field_name.to_owned()
    } else {
        format!("{type_name}.{field_name}")
    }
}
