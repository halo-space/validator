use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};
use unicode_ident::{is_xid_continue, is_xid_start};

use super::{FieldDef, Type, invalid};
use crate::Error;

// Object children share their parent's dotted path. Array elements start a
// separate scope, with the bracketed index reserved for the runtime.
pub(super) fn ensure_distinct(fields: &BTreeMap<String, FieldDef>) -> Result<(), Error> {
    let mut paths = BTreeSet::new();
    let mut arrays = BTreeSet::new();
    collect(fields, "", &mut paths, &mut arrays)?;
    for path in &paths {
        for (index, _) in path.match_indices('[') {
            if arrays.contains(&path[..index])
                && let Some((number, tail)) = path[index + 1..].split_once(']')
                && !number.is_empty()
                && number.bytes().all(|b| b.is_ascii_digit())
                && (tail.is_empty() || tail.starts_with('.'))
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
    parent: &str,
    paths: &mut BTreeSet<String>,
    arrays: &mut BTreeSet<String>,
) -> Result<(), Error> {
    for (name, field) in fields {
        let path = namespace(parent, name);
        if !paths.insert(path.clone()) {
            return Err(invalid(format!(
                "path '{path}' conflicts with a literal field of the same name"
            )));
        }
        if let Some(children) = field.fields.declared() {
            if field.ty == Some(Type::Array) {
                arrays.insert(path);
                ensure_distinct(children)?;
            } else {
                collect(children, &path, paths, arrays)?;
            }
        }
    }
    Ok(())
}

pub(super) fn namespace(parent: &str, field: &str) -> String {
    if parent.is_empty() {
        field.to_owned()
    } else {
        format!("{parent}.{field}")
    }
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

fn is_identifier(segment: &str) -> bool {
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
