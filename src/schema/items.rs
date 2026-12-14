use serde_json::Value as JsonValue;
use std::sync::OnceLock;

use crate::Error;
use crate::core::{ItemVisitor, Items as CoreItems, Value as CoreValue};

use super::access::Object;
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
    objects: OnceLock<Vec<Option<Object<'a>>>>,
}

impl<'a> Collection<'a> {
    pub(super) fn new(values: &'a [JsonValue], scope: &'a Scope) -> Self {
        Self {
            values,
            scope,
            objects: OnceLock::new(),
        }
    }

    pub(super) fn cached(&self, index: usize) -> Option<&Object<'a>> {
        self.objects.get()?.get(index)?.as_ref()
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
            self.values
                .iter()
                .map(|value| value.as_object().map(|raw| Object::new(self.scope, raw)))
                .collect()
        });
        for (value, access) in self.values.iter().zip(objects) {
            let (Some(raw), Some(access)) = (value.as_object(), access) else {
                continue;
            };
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
