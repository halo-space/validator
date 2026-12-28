use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};
use unicode_ident::{is_xid_continue, is_xid_start};

use super::{Entries, FieldDef, Type, invalid};
use crate::Error;

// Object children share their parent's dotted path. Array elements start a
// separate scope, with the bracketed index reserved for the runtime.
pub(super) fn ensure_distinct(fields: &BTreeMap<String, FieldDef>) -> Result<(), Error> {
    let mut paths = BTreeSet::new();
    let mut collections = BTreeMap::new();
    collect(fields, None, &mut paths, &mut collections)?;
    for path in &paths {
        for (index, _) in path.match_indices('[') {
            let Some(ty) = collections.get(&path[..index]) else {
                continue;
            };
            let suffix = &path[index + 1..];
            if *ty == Type::Object && suffix.starts_with('"') {
                return Err(invalid(format!(
                    "literal field '{path}' conflicts with a map entry path"
                )));
            }
            if *ty == Type::Array
                && let Some((number, tail)) = suffix.split_once(']')
                && !number.is_empty()
                && number.bytes().all(|b| b.is_ascii_digit())
                && (tail.is_empty() || tail.starts_with(['.', '[']))
            {
                return Err(invalid(format!(
                    "literal field '{path}' conflicts with an array item path"
                )));
            }
        }
    }
    Ok(())
}

fn collect(
    fields: &BTreeMap<String, FieldDef>,
    parent: Option<&str>,
    paths: &mut BTreeSet<String>,
    collections: &mut BTreeMap<String, Type>,
) -> Result<(), Error> {
    for (name, field) in fields {
        // Keep rejecting ambiguous DSL declarations even when their output
        // names can be escaped. An empty key is distinct from the root.
        let path = match parent {
            Some(parent) => format!("{parent}.{name}"),
            None => name.clone(),
        };
        if !paths.insert(path.clone()) {
            return Err(invalid(format!(
                "path '{path}' conflicts with a literal field of the same name"
            )));
        }
        if let Some(entries) = field.entries.as_deref() {
            collections.insert(path, field.ty.expect("collection type"));
            validate_entries(entries)?;
        } else if let Some(children) = field.fields.declared() {
            if field.ty == Some(Type::Array) {
                collections.insert(path, Type::Array);
                ensure_distinct(children)?;
            } else {
                collect(children, Some(&path), paths, collections)?;
            }
        }
    }
    Ok(())
}

fn validate_entries(entries: &Entries<FieldDef>) -> Result<(), Error> {
    let child = match entries {
        Entries::Array(item) => item,
        Entries::Map {
            values: Some(value),
            ..
        } => value,
        Entries::Map { values: None, .. } => return Ok(()),
    };
    if let Some(fields) = child.fields.declared() {
        ensure_distinct(fields)?;
    } else if let Some(entries) = child.entries.as_deref() {
        validate_entries(entries)?;
    }
    Ok(())
}

// Declared fields may be empty or look like paths. Keep the raw name for
// data access and Field::field(), and escape it only when rendering a path.
// A literal numeric bracket name such as "[0]" keeps its separating dot.
pub(super) fn append(path: &mut String, name: &str) {
    if name.is_empty() || name.contains('.') || name.contains("[\"") {
        path.push('[');
        path.push_str(&serde_json::to_string(name).expect("string key"));
        path.push(']');
    } else {
        if !path.is_empty() {
            path.push('.');
        }
        path.push_str(name);
    }
}

pub(crate) fn namespace(parent: &str, field: &str) -> String {
    let mut path = String::with_capacity(parent.len() + field.len() + 1);
    path.push_str(parent);
    append(&mut path, field);
    path
}

pub(super) fn resolve<'a>(
    object: &'a Map<String, Value>,
    segments: &[String],
) -> Option<&'a Value> {
    let mut value = object.get(segments.first()?)?;
    for segment in &segments[1..] {
        value = value.as_object()?.get(segment)?;
    }
    Some(value)
}

pub(super) fn parse_path(attribute_name: &str, path: &str) -> Result<Vec<String>, Error> {
    if path.is_empty() {
        return Err(invalid_path(attribute_name, path));
    }

    path.split('.')
        .map(|segment| {
            if is_identifier(segment) {
                Ok(segment.to_owned())
            } else {
                Err(invalid_path(attribute_name, path))
            }
        })
        .collect()
}

pub(super) fn is_identifier(segment: &str) -> bool {
    if segment.is_empty()
        || segment.starts_with("r#")
        || matches!(segment, "_" | "Self" | "crate" | "self" | "super")
    {
        return false;
    }

    let mut chars = segment.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first == '_' || is_xid_start(first)) && chars.all(is_xid_continue)
}

fn invalid_path(attribute_name: &str, path: &str) -> Error {
    Error::InvalidSchema {
        reason: format!(
            "field rule '{attribute_name}' has invalid field path '{path}'; expected dot-separated Rust field identifiers"
        ),
    }
}
