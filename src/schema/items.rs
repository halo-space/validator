use serde_json::Value as JsonValue;
use std::sync::OnceLock;

use crate::Error;
use crate::core::{ItemVisitor, Items as CoreItems, Value as CoreValue};

use super::access::{Object, Rows};
use super::compile::Scope;
use super::invalid;

pub(super) enum Projected {
    Missing,
    Value,
    Invalid,
}

pub(super) struct Collection<'a> {
    values: &'a [JsonValue],
    scope: &'a Scope,
    // Only rules such as unique(field) need all objects simultaneously.
    objects: OnceLock<Rows<'a>>,
}

impl<'a> Collection<'a> {
    pub(super) fn new(values: &'a [JsonValue], scope: &'a Scope) -> Self {
        Self {
            values,
            scope,
            objects: OnceLock::new(),
        }
    }

    // Both passes consume one row per JSON object, skipping non-objects.
    fn objects(&self) -> impl Iterator<Item = &'a serde_json::Map<String, JsonValue>> + '_ {
        self.values.iter().filter_map(JsonValue::as_object)
    }

    pub(super) fn cached(&self) -> impl Iterator<Item = Object<'_>> {
        self.objects.get().into_iter().flat_map(Rows::iter)
    }
}

impl CoreItems for Collection<'_> {
    fn len(&self) -> usize {
        self.values.len()
    }

    fn visit<'a>(&'a self, fields: &[String], visitor: &mut ItemVisitor<'a>) -> Result<(), Error> {
        if let Some(field) = fields
            .iter()
            .find(|field| !self.scope.paths.contains_key(field.as_str()))
        {
            return Err(invalid(format!(
                "undeclared array item field path '{field}'"
            )));
        }

        let objects = self.objects.get_or_init(|| {
            let mut rows = Rows::new(self.scope);
            for object in self.objects() {
                rows.push(object);
            }
            rows
        });
        for (raw, access) in self.objects().zip(objects.iter()) {
            let mut malformed = false;
            for field in fields {
                if matches!(self.scope.projected(raw, field)?, Projected::Invalid) {
                    malformed = true;
                    break;
                }
            }
            if malformed {
                continue;
            }

            let mut values = fields.iter().map(|field| {
                let value = access
                    .get(field)
                    .expect("projected item path is compiled before validation");
                (!value.is_none()).then_some(value as &dyn CoreValue)
            });
            if !visitor(&mut values) {
                break;
            }
        }
        Ok(())
    }
}
