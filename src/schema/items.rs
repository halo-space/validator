use serde_json::{Map, Value};

use super::compile::{Path, Scope};
use super::invalid;
use crate::Error;
use crate::core::{Item, ItemVisitor, Items};

pub(super) struct Collection<'a> {
    values: &'a [Value],
    scope: &'a Scope,
}

impl<'a> Collection<'a> {
    pub(super) fn new(values: &'a [Value], scope: &'a Scope) -> Self {
        Self { values, scope }
    }
}

impl Items for Collection<'_> {
    fn len(&self) -> usize {
        self.values.len()
    }

    fn visit<'a>(&'a self, fields: &[String], visitor: &mut ItemVisitor<'a>) -> Result<(), Error> {
        // Bind once per rule, including on empty arrays. Borrow key values
        // directly from the input so the same scratch row can be reused.
        let lookup = |field: &String| {
            self.scope
                .items
                .get(field)
                .ok_or_else(|| invalid(format!("undeclared array item field path '{field}'")))
        };
        let objects = self.values.iter().filter_map(Value::as_object);
        if let [field] = fields {
            let path = lookup(field)?;
            for object in objects {
                if let Ok(item) = project(object, path)
                    && !visitor(&mut std::iter::once(item))
                {
                    break;
                }
            }
            return Ok(());
        }

        let paths = fields.iter().map(lookup).collect::<Result<Vec<_>, _>>()?;
        let mut row = Vec::with_capacity(paths.len());
        'rows: for object in objects {
            row.clear();
            for path in &paths {
                match project(object, path) {
                    Ok(item) => row.push(item),
                    // Ordinary traversal will report the original type error.
                    Err(()) => continue 'rows,
                }
            }
            if !visitor(&mut row.iter().copied()) {
                break;
            }
        }
        Ok(())
    }
}

// Missing and null are equal keys. Malformed values must skip the whole
// composite key, even if earlier columns would already be duplicates.
fn project<'a>(mut object: &'a Map<String, Value>, path: &Path) -> Result<Option<Item<'a>>, ()> {
    let (leaf, parents) = path.segments.split_last().expect("compiled item path");
    for segment in parents {
        match object.get(segment) {
            Some(Value::Object(next)) => object = next,
            None | Some(Value::Null) => return Ok(None),
            _ => return Err(()),
        }
    }
    let Some(value) = object.get(leaf).filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    if path.ty.is_some_and(|ty| !ty.matches(value)) {
        return Err(());
    }
    Ok(Some(Item {
        value,
        declared: path.ty.map(super::Type::kind),
    }))
}
