use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value as JsonValue;

use crate::core::{Context, Group, Registry, Signature};
use crate::rules::Read;
use crate::target::FieldTarget;
use crate::{Error, FieldError, Params};

use super::path::parse_path;
use super::validate::{preflight_fields, type_error, validate_fields};
use super::{Entries, FieldDef, Fields, Type, invalid};

// Only the serializer can produce a projected input. Never interpret a
// caller's check_map array as internal count data.
pub(crate) enum Input<'a> {
    Map(&'a JsonValue),
    Projected(JsonValue),
}

pub(crate) struct Tree {
    root: Scope,
}

impl Tree {
    pub(super) fn compile(
        fields: &BTreeMap<String, FieldDef>,
        strict: bool,
        registry: &Registry,
    ) -> Result<Self, Error> {
        super::path::ensure_distinct(fields)?;
        let tree = Self {
            root: Scope::compile(fields, strict, registry)?,
        };
        preflight_fields(&Context::new(), "", &tree.root)?;
        Ok(tree)
    }

    pub(crate) fn convert<T: serde::Serialize + ?Sized>(
        &self,
        value: &T,
    ) -> serde_json::Result<Input<'static>> {
        super::serialize::convert(value, &self.root).map(Input::Projected)
    }

    pub(crate) async fn validate(
        &self,
        context: &Context<'_>,
        errors: &mut Vec<FieldError>,
        input: &Input<'_>,
    ) -> Result<(), Error> {
        let (data, projected) = match input {
            Input::Map(data) => (*data, false),
            Input::Projected(data) => (data, true),
        };
        let Some(object) = data.as_object() else {
            return type_error(context, errors, FieldTarget::value(), data, "object");
        };

        validate_fields(context, errors, &self.root, object, projected).await
    }
}

pub(super) struct Scope {
    pub(super) strict: bool,
    // Compiled from a BTreeMap in name order. Resuming a parent after
    // visiting a child needs a constant-time offset into its fields.
    pub(super) fields: Vec<(String, Node)>,
    pub(super) paths: Vec<(String, Path)>,
    pub(super) items: BTreeMap<String, Path>,
}

// Built-ins can only read the targets bound by their signature. Extensions
// may inspect any declared sibling, even with a plain value signature.
#[derive(Default)]
struct Dependencies<'a> {
    full: bool,
    siblings: BTreeSet<&'a str>,
    paths: BTreeMap<String, Path>,
}

impl Scope {
    fn compile(
        fields: &BTreeMap<String, FieldDef>,
        strict: bool,
        registry: &Registry,
    ) -> Result<Self, Error> {
        let mut root = Self::compile_with_paths(fields, strict, registry, BTreeMap::new())?;
        root.bind_counts();
        Ok(root)
    }

    // Parent rules can force descendants to retain full data. Resolve each
    // array path once, after every scope has applied those requirements.
    fn bind_counts(&mut self) {
        for (_, path) in &mut self.paths {
            if path.ty == Some(Type::Array) {
                path.counted = counted(&self.fields, &path.segments);
            }
        }
        for (_, node) in &mut self.fields {
            node.bind_counts();
        }
    }

    fn compile_with_paths(
        fields: &BTreeMap<String, FieldDef>,
        strict: bool,
        registry: &Registry,
        items: BTreeMap<String, Path>,
    ) -> Result<Self, Error> {
        let mut dependencies = Dependencies::default();
        let mut nodes = Vec::with_capacity(fields.len());
        for (name, field) in fields {
            let node = Node::compile(field, fields, registry, &mut dependencies)?;
            nodes.push((name.clone(), node));
        }

        // Apply after binding the entire scope, including forward references
        // and dependencies reached through aliases or alternatives.
        if dependencies.full {
            for (_, node) in &mut nodes {
                node.projection = Projection::Full;
            }
        } else {
            for name in dependencies.siblings {
                retain(&mut nodes, name, &[]);
            }
            for path in dependencies.paths.values() {
                if path.ty != Some(Type::Array)
                    && let Some((first, rest)) = path.segments.split_first()
                {
                    retain(&mut nodes, first, rest);
                }
            }
        }
        Ok(Self {
            strict,
            fields: nodes,
            paths: dependencies.paths.into_iter().collect(),
            items,
        })
    }
}

fn counted(mut fields: &[(String, Node)], segments: &[String]) -> bool {
    for segment in segments {
        let index = fields
            .binary_search_by(|(key, _)| key.cmp(segment))
            .expect("validated sibling path");
        let node = &fields[index].1;
        match node.projection {
            Projection::Full | Projection::Items => return false,
            Projection::Count => return true,
            Projection::Fields => {
                fields = &node.children.declared().expect("projected fields").fields
            }
        }
    }
    false
}

// Only the terminal value needs its complete contents. Ancestors retain
// declared keys, so unrelated branches at every depth can still project.
fn retain(fields: &mut [(String, Node)], name: &str, rest: &[String]) {
    let index = fields
        .binary_search_by(|(key, _)| key.as_str().cmp(name))
        .expect("validated sibling path");
    let node = &mut fields[index].1;
    if let Some((next, tail)) = rest.split_first() {
        if let Fields::Declared(children) = &mut node.children {
            retain(&mut children.fields, next, tail);
        }
    } else {
        node.projection = Projection::Full;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Projection {
    Full,
    Fields,
    Items,
    Count,
}

pub(super) struct Node {
    pub(super) ty: Option<Type>,
    pub(super) group: Group,
    pub(super) dynamic_targets: bool,
    pub(super) projection: Projection,
    pub(super) children: Fields<Scope>,
    pub(super) entries: Option<Box<Entries<Node>>>,
}

impl Node {
    fn bind_counts(&mut self) {
        match self.projection {
            Projection::Fields => {
                if let Fields::Declared(scope) = &mut self.children {
                    scope.bind_counts();
                }
            }
            Projection::Items => {
                if let Some(Entries::Array(item)) = self.entries.as_deref_mut() {
                    item.bind_counts();
                }
            }
            Projection::Full | Projection::Count => {}
        }
    }

    fn compile<'a>(
        field: &FieldDef,
        siblings: &'a BTreeMap<String, FieldDef>,
        registry: &Registry,
        dependencies: &mut Dependencies<'a>,
    ) -> Result<Self, Error> {
        let item_fields = if field.ty == Some(Type::Array) {
            field.fields.declared()
        } else {
            None
        };
        let mut item_paths = BTreeMap::new();
        let mut dynamic_targets = false;
        let mut project_items = field.ty == Some(Type::Array);
        let group = Group::compile_with_fields(
            &field.exprs,
            registry,
            item_fields.is_some(),
            |name, signature, params, read| {
                // Extensions can observe any sibling. A future field rule must
                // explicitly opt into length-only reads before projecting.
                dependencies.full |=
                    read == Read::Scope || (signature.requires_fields() && read != Read::Length);
                project_items &= read == Read::Length
                    || (item_fields.is_some()
                        && name == "unique"
                        && signature.item_fields(params).is_some());
                dynamic_targets |= bind_targets(
                    name,
                    signature,
                    params,
                    siblings,
                    item_fields,
                    dependencies,
                    &mut item_paths,
                )?;
                Ok(())
            },
        )?;
        let children = match &field.fields {
            Fields::Absent => Fields::Absent,
            Fields::Declared(fields) => Fields::Declared(Scope::compile_with_paths(
                fields,
                field.strict,
                registry,
                item_paths,
            )?),
        };

        let entries = field
            .entries
            .as_deref()
            .map(|entries| {
                // An entry rule has no named siblings. A nested fields declaration
                // creates its own scope exactly as it does for a named object.
                let bind = |def: &FieldDef| {
                    Self::compile(
                        def,
                        &BTreeMap::new(),
                        registry,
                        &mut Dependencies::default(),
                    )
                };
                let compiled = match entries {
                    Entries::Array(item) => Entries::Array(bind(item)?),
                    Entries::Map { keys, values } => Entries::Map {
                        keys: keys.as_ref().map(bind).transpose()?,
                        values: values.as_ref().map(bind).transpose()?,
                    },
                };
                Ok::<_, Error>(Box::new(compiled))
            })
            .transpose()?;
        // An explicit item is itself a node. Preserve every position even
        // when the parent only needs the length. Rules on the item decide
        // which parts of that position the serializer may discard.
        let projection = if let Some(Entries::Array(item)) = entries.as_deref() {
            if project_items && item.projection != Projection::Full {
                Projection::Items
            } else {
                Projection::Full
            }
        } else if project_items && item_fields.is_none() {
            Projection::Count
        } else if project_items
            || (field.ty == Some(Type::Object) && group.is_empty() && children.is_declared())
        {
            Projection::Fields
        } else {
            Projection::Full
        };
        Ok(Self {
            ty: field.ty,
            projection,
            group,
            dynamic_targets,
            children,
            entries,
        })
    }
}

// Return whether a referenced sibling needs its runtime kind for preflight.
fn bind_targets<'a>(
    name: &str,
    signature: &Signature,
    params: &Params,
    fields: &'a BTreeMap<String, FieldDef>,
    item_fields: Option<&BTreeMap<String, FieldDef>>,
    dependencies: &mut Dependencies<'a>,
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
                dependencies.paths.entry(target.to_owned()).or_insert(path);
            } else if let Some((key, field)) = fields.get_key_value(target) {
                // Conditions take literal names, including any dots.
                // Arrays preserve length and emptiness under either projection.
                // Object length still depends on undeclared keys.
                if field.fields.is_declared() && field.ty != Some(Type::Array) {
                    dependencies.siblings.insert(key);
                }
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
    pub(super) counted: bool,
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
                counted: false,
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

        Ok(Self {
            segments,
            ty,
            counted: false,
        })
    }
}
