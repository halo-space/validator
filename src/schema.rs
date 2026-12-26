mod access;
mod compile;
mod items;
mod json;
mod parser;
mod path;
pub(crate) mod serialize;
mod validate;
mod value;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::Value as JsonValue;

use crate::core::{Expr, Registry};
use crate::{Error, FloatKind, IntKind, Kind, UintKind, Value};

pub(crate) use self::compile::Tree;
use self::parser::{
    expressions as parse_expressions, fields as parse_fields, invalid, reject_unknown_keys,
};

pub(crate) const TYPE_FAILURE: &str = "type";

#[cfg(test)]
pub(crate) fn internal_rule_names() -> impl Iterator<Item = &'static str> {
    [TYPE_FAILURE].into_iter()
}

#[derive(Clone, Debug)]
/// A strict dynamic validation schema parsed from YAML or JSON.
pub struct Schema {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    id: String,
    depth: Depth,
    fields: BTreeMap<String, FieldDef>,
}

#[derive(Debug, Default)]
struct Depth {
    level: usize,
    path: String,
}

impl PartialEq for Schema {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner) || self.inner.id == other.inner.id
    }
}

impl Eq for Schema {}

impl Schema {
    /// Parses a schema from YAML text.
    pub fn from_yaml(yaml: impl AsRef<str>) -> Result<Self, Error> {
        let value = serde_saphyr::from_str::<JsonValue>(yaml.as_ref()).map_err(|error| {
            Error::InvalidSchema {
                reason: error.to_string(),
            }
        })?;

        Self::from_value(value)
    }

    /// Parses a schema from JSON text, rejecting duplicate keys at any depth.
    pub fn from_json(json: impl AsRef<str>) -> Result<Self, Error> {
        let value = json::parse(json.as_ref()).map_err(|error| Error::InvalidSchema {
            reason: error.to_string(),
        })?;

        Self::from_value(value)
    }

    pub(crate) fn compile(&self, registry: &Registry, limit: usize) -> Result<Tree, Error> {
        if self.inner.depth.level > limit {
            return Err(invalid(format!(
                "schema depth {} exceeds depth limit {limit} at '{}'",
                self.inner.depth.level, self.inner.depth.path
            )));
        }
        Tree::compile(&self.inner.fields, registry)
    }

    fn from_value(value: JsonValue) -> Result<Self, Error> {
        let object = value
            .as_object()
            .ok_or_else(|| invalid("schema must be an object"))?;
        reject_unknown_keys(object, &["fields"], "schema")?;
        let mut depth = Depth::default();
        let fields = object
            .get("fields")
            .and_then(JsonValue::as_object)
            .ok_or_else(|| invalid("schema must contain object 'fields'"))?
            .iter()
            .map(|(name, field)| {
                Ok((
                    name.clone(),
                    FieldDef::from_value(name, field, 0, &mut depth)?,
                ))
            })
            .collect::<Result<BTreeMap<_, _>, Error>>()?;

        Ok(Self {
            inner: Arc::new(Inner {
                id: fingerprint(&value),
                fields,
                depth,
            }),
        })
    }
}

fn fingerprint(value: &JsonValue) -> String {
    match value {
        JsonValue::Null => "null".to_owned(),
        JsonValue::Bool(value) => format!("bool:{value}"),
        JsonValue::Number(value) => format!("number:{value}"),
        JsonValue::String(value) => format!("string:{}:{value}", value.len()),
        JsonValue::Array(values) => {
            let mut output = String::from("array[");
            for value in values {
                output.push_str(&fingerprint(value));
                output.push(';');
            }
            output.push(']');
            output
        }
        JsonValue::Object(values) => {
            let mut entries = values.iter().collect::<Vec<_>>();
            entries.sort_unstable_by_key(|(key, _)| *key);
            let mut output = String::from("object{");
            for (key, value) in entries {
                output.push_str(&format!("{}:{}", key.len(), key));
                output.push_str(&fingerprint(value));
                output.push(';');
            }
            output.push('}');
            output
        }
    }
}

#[derive(Clone, Debug)]
enum Fields<T> {
    Absent,
    Declared(T),
}

impl<T> Fields<T> {
    const fn declared(&self) -> Option<&T> {
        match self {
            Self::Absent => None,
            Self::Declared(fields) => Some(fields),
        }
    }

    const fn is_declared(&self) -> bool {
        matches!(self, Self::Declared(_))
    }
}

#[derive(Clone, Debug)]
struct FieldDef {
    ty: Option<Type>,
    exprs: Vec<Expr>,
    fields: Fields<BTreeMap<String, FieldDef>>,
}

impl FieldDef {
    fn from_value(
        name: &str,
        value: &JsonValue,
        level: usize,
        depth: &mut Depth,
    ) -> Result<Self, Error> {
        let object = value
            .as_object()
            .ok_or_else(|| invalid(format!("field '{name}' must be an object")))?;
        if object.contains_key("types") {
            return Err(invalid(format!(
                "field '{name}' uses unsupported key 'types'; use 'type'"
            )));
        }
        reject_unknown_keys(
            object,
            &["type", "rules", "fields"],
            &format!("field '{name}'"),
        )?;
        let fields = match object.get("fields") {
            Some(fields) => {
                if level >= crate::core::MAX_DEPTH {
                    return Err(invalid(format!(
                        "schema exceeds depth limit {} at '{name}'",
                        crate::core::MAX_DEPTH
                    )));
                }
                if level + 1 > depth.level {
                    depth.level = level + 1;
                    name.clone_into(&mut depth.path);
                }
                Fields::Declared(parse_fields(name, fields, level + 1, depth)?)
            }
            None => Fields::Absent,
        };
        let ty = object
            .get("type")
            .map(|value| Type::from_value(name, value))
            .transpose()?
            .or(fields.is_declared().then_some(Type::Object));
        if fields.is_declared() && !matches!(ty, Some(Type::Array | Type::Object)) {
            return Err(invalid(format!(
                "field '{name}' can define nested fields only for type 'object' or 'array'"
            )));
        }
        let exprs = object
            .get("rules")
            .map(|rules| parse_expressions(name, rules))
            .transpose()?
            .unwrap_or_default();

        Ok(Self { ty, exprs, fields })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Type {
    String,
    Bool,
    Int,
    Uint,
    Float,
    Array,
    Object,
}

impl Type {
    fn from_value(field: &str, value: &JsonValue) -> Result<Self, Error> {
        let Some(name) = value.as_str() else {
            return Err(invalid(format!("field '{field}' type must be a string")));
        };

        match name {
            "string" => Ok(Self::String),
            "boolean" => Ok(Self::Bool),
            "int" => Ok(Self::Int),
            "uint" => Ok(Self::Uint),
            "float" => Ok(Self::Float),
            "array" => Ok(Self::Array),
            "object" => Ok(Self::Object),
            _ => Err(invalid(format!(
                "field '{field}' has unsupported type '{name}'"
            ))),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Bool => "boolean",
            Self::Int => "int",
            Self::Uint => "uint",
            Self::Float => "float",
            Self::Array => "array",
            Self::Object => "object",
        }
    }

    fn matches(self, value: &JsonValue) -> bool {
        match self {
            Self::String => value.is_string(),
            Self::Bool => value.is_boolean(),
            Self::Int => value.int().is_some(),
            Self::Uint => value.uint().is_some(),
            Self::Float => value.as_number().is_some_and(serde_json::Number::is_f64),
            Self::Array => value.is_array(),
            Self::Object => value.is_object(),
        }
    }

    fn kind(self) -> Kind {
        match self {
            Self::String => Kind::String,
            Self::Bool => Kind::Bool,
            Self::Int => Kind::Int(IntKind::I64),
            Self::Uint => Kind::Uint(UintKind::U64),
            Self::Float => Kind::Float(FloatKind::F64),
            Self::Array => Kind::Vec,
            Self::Object => Kind::Map,
        }
    }
}
