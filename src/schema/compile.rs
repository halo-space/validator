use std::collections::BTreeMap;

use serde_json::Value as JsonValue;

use crate::core::{Context, Group, Registry, Signature};
use crate::target::FieldTarget;
use crate::{Error, FieldError, Params, Value, field_error};

use super::path::parse_path;
use super::validate::{preflight_fields, validate_fields};
use super::{FieldDef, Fields, TYPE_FAILURE, Type, invalid};

pub(crate) struct Tree {
    root: Scope,
}

impl Tree {
    pub(super) fn compile(
        fields: &BTreeMap<String, FieldDef>,
        registry: &Registry,
    ) -> Result<Self, Error> {
        super::path::ensure_distinct(fields)?;
        let tree = Self {
            root: Scope::compile(fields, registry)?,
        };
        preflight_fields(&Context::new(), "", &tree.root)?;
        Ok(tree)
    }

    pub(crate) fn convert<T: serde::Serialize + ?Sized>(
        &self,
        value: &T,
    ) -> serde_json::Result<JsonValue> {
        super::serialize::convert(value, &self.root)
    }

    pub(crate) async fn validate(
        &self,
        context: &Context<'_>,
        errors: &mut Vec<FieldError>,
        data: &JsonValue,
    ) -> Result<(), Error> {
        let Some(object) = data.as_object() else {
            let mut params = Params::new();
            params.insert("expected", "object");
            errors.push(field_error(
                FieldTarget::value(),
                data.kind(),
                TYPE_FAILURE,
                TYPE_FAILURE,
                params,
            ));
            return Ok(());
        };

        validate_fields(context, errors, &self.root, object).await
    }
}

pub(super) struct Scope {
    // Compiled from a BTreeMap in name order. Resuming a parent after
    // visiting a child needs a constant-time offset into its fields.
    pub(super) fields: Vec<(String, Node)>,
    pub(super) paths: BTreeMap<String, Path>,
    pub(super) items: BTreeMap<String, Path>,
    pub(super) project_children: bool,
}

impl Scope {
    fn compile(fields: &BTreeMap<String, FieldDef>, registry: &Registry) -> Result<Self, Error> {
        Self::compile_with_paths(fields, registry, BTreeMap::new())
    }

    fn compile_with_paths(
        fields: &BTreeMap<String, FieldDef>,
        registry: &Registry,
        items: BTreeMap<String, Path>,
    ) -> Result<Self, Error> {
        let mut paths = BTreeMap::new();
        let mut project_children = true;
        let fields = fields
            .iter()
            .map(|(name, field)| {
                Ok((
                    name.clone(),
                    Node::compile(field, fields, registry, &mut paths, &mut project_children)?,
                ))
            })
            .collect::<Result<Vec<_>, Error>>()?;

        Ok(Self {
            fields,
            paths,
            items,
            project_children,
        })
    }
}

pub(super) struct Node {
    pub(super) ty: Option<Type>,
    pub(super) group: Group,
    pub(super) dynamic_targets: bool,
    pub(super) project_items: bool,
    pub(super) children: Fields<Scope>,
}

impl Node {
    fn compile(
        field: &FieldDef,
        siblings: &BTreeMap<String, FieldDef>,
        registry: &Registry,
        paths: &mut BTreeMap<String, Path>,
        project_children: &mut bool,
    ) -> Result<Self, Error> {
        let item_fields = if field.ty == Some(Type::Array) {
            field.fields.declared()
        } else {
            None
        };
        let mut item_paths = BTreeMap::new();
        let mut dynamic_targets = false;
        let mut project_items = item_fields.is_some();
        let group = Group::compile_with_fields(
            &field.exprs,
            registry,
            item_fields.is_some(),
            |name, signature, params| {
                // Inspect expanded aliases too. A rule observing a sibling
                // may read its length or iterate all of its raw values.
                if signature.requires_fields() || !registry.shared_rule(name) {
                    *project_children = false;
                }
                // Array positions and length survive projection. Only keyed
                // unique reads fields whose paths the compiler has verified.
                project_items &= matches!(
                    name,
                    "required" | "isdefault" | "length" | "min" | "max" | "range"
                ) || (name == "unique" && signature.item_fields(params).is_some());
                dynamic_targets |= bind_targets(
                    name,
                    signature,
                    params,
                    siblings,
                    item_fields,
                    paths,
                    &mut item_paths,
                )?;
                Ok(())
            },
        )?;
        let children = match &field.fields {
            Fields::Absent => Fields::Absent,
            Fields::Declared(fields) => {
                Fields::Declared(Scope::compile_with_paths(fields, registry, item_paths)?)
            }
        };

        Ok(Self {
            ty: field.ty,
            group,
            dynamic_targets,
            project_items,
            children,
        })
    }
}

// Return whether a referenced sibling needs its runtime kind for preflight.
fn bind_targets(
    name: &str,
    signature: &Signature,
    params: &Params,
    fields: &BTreeMap<String, FieldDef>,
    item_fields: Option<&BTreeMap<String, FieldDef>>,
    paths: &mut BTreeMap<String, Path>,
    item_paths: &mut BTreeMap<String, Path>,
) -> Result<bool, Error> {
    let mut dynamic = false;
    if signature.requires_fields() {
        let targets = signature.field_targets(params);
        if targets.is_empty() {
            return Err(invalid(format!(
                "field rule '{}' must define target field",
                name
            )));
        }

        let path_target = signature.field_target(params);
        for target in targets {
            if path_target == Some(target) {
                let path = Path::compile(name, target, fields)?;
                dynamic |= path.ty.is_none();
                paths.entry(target.to_owned()).or_insert(path);
            } else if let Some(field) = fields.get(target) {
                dynamic |= field.ty.is_none();
            } else {
                return Err(invalid(format!(
                    "field rule '{}' references undeclared field '{}'",
                    name, target
                )));
            }
        }
    }

    if let Some(targets) = signature.item_fields(params) {
        let item_fields = item_fields.ok_or_else(|| {
            invalid(format!(
                "rule '{}' requires an array with object fields",
                name
            ))
        })?;
        for target in targets {
            let path = Path::compile(name, target, item_fields)?;
            if matches!(path.ty, Some(Type::Array | Type::Object)) {
                return Err(invalid(format!(
                    "rule '{}' item field '{}' cannot be used as a unique key",
                    name, target
                )));
            }
            item_paths.entry(target.to_owned()).or_insert(path);
        }
    }

    Ok(dynamic)
}

pub(super) struct Path {
    pub(super) segments: Vec<String>,
    pub(super) ty: Option<Type>,
}

impl Path {
    fn compile(rule: &str, name: &str, fields: &BTreeMap<String, FieldDef>) -> Result<Self, Error> {
        if !name.contains('.') {
            let field = fields.get(name).ok_or_else(|| {
                invalid(format!(
                    "field rule '{rule}' references undeclared field '{name}'"
                ))
            })?;
            return Ok(Self {
                segments: vec![name.to_owned()],
                ty: field.ty,
            });
        }

        let segments = parse_path(rule, name)?;
        let mut fields = fields;
        let mut ty = None;

        for (index, segment) in segments.iter().enumerate() {
            let Some(field) = fields.get(segment) else {
                let reason = if segments.len() == 1 {
                    format!("field rule '{rule}' references undeclared field '{name}'")
                } else {
                    format!("field rule '{rule}' references undeclared path '{name}'")
                };
                return Err(invalid(reason));
            };
            if index + 1 == segments.len() {
                ty = field.ty;
                break;
            }
            if field.ty != Some(Type::Object) {
                let prefix = segments[..=index].join(".");
                return Err(invalid(format!(
                    "field rule '{rule}' path '{name}' requires object segment '{prefix}'"
                )));
            }
            let Some(children) = field.fields.declared() else {
                return Err(invalid(format!(
                    "field rule '{rule}' references undeclared path '{name}'"
                )));
            };
            fields = children;
        }

        Ok(Self { segments, ty })
    }
}
