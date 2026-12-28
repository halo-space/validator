use std::fmt::Write as _;

use serde_json::Value as JsonValue;

use crate::core::{Context, Flow};
use crate::target::{FieldTarget, Path};
use crate::{Error, FieldError, Params, Value};

use super::access::Row;
use super::compile::{Node, Projection, Scope};
use super::items::Collection;
use super::path::namespace;
use super::value::Field;
use super::{Entries, Fields, TYPE_FAILURE, UNKNOWN};

// Entry rules see no named siblings. An object nested in a collection
// gets its own real scope when we enter it.
static EMPTY: Scope = Scope {
    strict: false,
    fields: Vec::new(),
    paths: Vec::new(),
    items: std::collections::BTreeMap::new(),
};

struct Child<'a> {
    name: Option<&'a str>,
    node: &'a Node,
    value: &'a JsonValue,
    projected: bool,
}

impl<'a> Child<'a> {
    fn scope(&self) -> &'a Scope {
        self.node.children.declared().unwrap_or(&EMPTY)
    }
}

impl Node {
    // The same type checks, parameter preflight, control rules and async
    // dispatch apply to named fields, array elements and map values.
    async fn check(
        &self,
        target: FieldTarget<'_>,
        value: &Field<'_>,
        access: &Row<'_>,
        context: &Context<'_>,
        errors: &mut Vec<FieldError>,
    ) -> Result<bool, Error> {
        let raw = value.raw().filter(|v| !v.is_null());
        if let (Some(ty), Some(raw)) = (self.ty, raw)
            && !ty.matches(raw)
        {
            type_error(context, errors, target, raw, ty.name())?;
            return Ok(false);
        }
        if let Some(error) = raw.and_then(Value::__input_error) {
            return Err(error);
        }
        if !self.group.is_empty() {
            self.group.check_inputs(access)?;
            if self.dynamic_targets || (self.ty.is_none() && raw.is_some()) {
                self.group
                    .validate_with_fields(target, value, context, access)?;
            }
            let flow = if let (Some(JsonValue::Array(values)), Some(scope)) =
                (raw, self.children.declared())
            {
                let items = Collection::new(values, scope);
                self.group
                    .execute_spec_with_items(errors, target, value, context, access, &items)
                    .await?
            } else {
                self.group
                    .execute_spec(errors, target, value, context, access)
                    .await?
            };
            if flow == Flow::Stop {
                return Ok(false);
            }
        }
        Ok((self.children.is_declared() || self.entries.is_some())
            && raw.is_some_and(|v| !matches!(v, JsonValue::Array(values) if values.is_empty())))
    }
}

type Elements<'a> = std::iter::Enumerate<std::slice::Iter<'a, JsonValue>>;
enum Cursor<'a> {
    Object,
    Rows(Elements<'a>),
    Array(&'a Node, Elements<'a>),
    Map(
        Option<&'a Node>,
        Option<&'a Node>,
        serde_json::map::Iter<'a>,
    ),
}

// One reusable frame per active depth. Collection cursors borrow the input,
// so descending into an entry never allocates a future or a temporary JSON row.
struct Frame<'a> {
    row: Row<'a>,
    field: usize,
    cursor: Cursor<'a>,
    parent: usize,
    base: usize,
}

impl<'a> Frame<'a> {
    fn new(scope: &'a Scope, projected: bool) -> Self {
        Self {
            row: Row::new(scope, projected),
            field: 0,
            cursor: Cursor::Object,
            parent: 0,
            base: 0,
        }
    }

    async fn validate_row(
        &mut self,
        path: &mut String,
        key_path: &mut Path,
        context: &Context<'_>,
        errors: &mut Vec<FieldError>,
    ) -> Result<Option<Child<'a>>, Error> {
        let access = &self.row;
        if matches!(self.cursor, Cursor::Array(..) | Cursor::Map(..)) {
            loop {
                path.truncate(self.base);
                let (node, raw) = match &mut self.cursor {
                    Cursor::Array(node, iter) => {
                        let Some((index, raw)) = iter.next() else {
                            return Ok(None);
                        };
                        write!(path, "[{index}]").expect("writing to a String");
                        (*node, raw)
                    }
                    Cursor::Map(keys, values, iter) => {
                        let Some((key, raw)) = iter.next() else {
                            return Ok(None);
                        };
                        path.push_str(key_path.key(FieldTarget::new(""), key).field_name());
                        if let Some(keys) = keys {
                            keys.group
                                .execute_spec(
                                    errors,
                                    FieldTarget::new(path),
                                    &key.as_str(),
                                    context,
                                    access,
                                )
                                .await?;
                        }
                        let Some(node) = *values else { continue };
                        (node, raw)
                    }
                    _ => unreachable!(),
                };
                let target = FieldTarget::new(path);
                if raw.is_null()
                    && let Some(ty) = node.ty
                {
                    type_error(context, errors, target, raw, ty.name())?;
                    continue;
                }
                let projected = access.projected && node.projection != Projection::Full;
                let value = Field::new(
                    Some(raw),
                    node.ty,
                    projected && node.projection == Projection::Count,
                );
                if node.check(target, &value, access, context, errors).await? {
                    return Ok(Some(Child {
                        name: None,
                        node,
                        value: raw,
                        projected,
                    }));
                }
            }
        }
        for (i, (name, field, value)) in access.fields(self.field).enumerate() {
            let target = FieldTarget::schema(path, name);
            if field.check(target, &value, access, context, errors).await? {
                self.field += i + 1;
                return Ok(Some(Child {
                    name: Some(name),
                    node: field,
                    value: value.raw().expect("child with checked value"),
                    projected: access.projected && field.projection != Projection::Full,
                }));
            }
        }
        for name in access.unknown() {
            let target = if super::path::is_identifier(name) {
                FieldTarget::schema(path, name)
            } else {
                key_path.key(FieldTarget::new(path), name)
            };
            errors.push(context.paths(target).error(
                target.field_name(),
                crate::Kind::Option,
                UNKNOWN,
                UNKNOWN,
                Params::new(),
            ));
            context.proceed(errors)?;
        }
        Ok(None)
    }

    fn enter(
        &mut self,
        child: Child<'a>,
        path: &mut String,
        context: &Context<'_>,
        errors: &mut Vec<FieldError>,
    ) -> Result<bool, Error> {
        self.parent = path.len();
        if let Some(name) = child.name {
            super::path::append(path, name);
        }
        self.base = path.len();
        self.field = 0;
        self.row.reset(child.scope(), child.projected);
        match (child.value, child.node.entries.as_deref()) {
            (JsonValue::Array(values), Some(Entries::Array(item))) => {
                // A plain object item has exactly the same type/null checks
                // as an array row. Keep the explicit item for preflight, but
                // reuse the row cursor instead of pushing a frame per item.
                if item.ty == Some(super::Type::Object)
                    && item.group.is_empty()
                    && let Some(scope) = item.children.declared()
                {
                    self.row.reset(scope, child.projected);
                    self.cursor = Cursor::Rows(values.iter().enumerate());
                    return self.advance(path, context, errors);
                }
                self.cursor = Cursor::Array(item, values.iter().enumerate());
            }
            (JsonValue::Object(object), Some(Entries::Map { keys, values })) => {
                self.cursor = Cursor::Map(keys.as_ref(), values.as_ref(), object.iter());
            }
            (JsonValue::Array(values), None) => {
                self.cursor = Cursor::Rows(values.iter().enumerate());
                return self.advance(path, context, errors);
            }
            (JsonValue::Object(object), None) => {
                self.cursor = Cursor::Object;
                self.row.load(object);
            }
            _ => unreachable!("collection type already checked"),
        }
        Ok(true)
    }

    fn advance(
        &mut self,
        path: &mut String,
        context: &Context<'_>,
        errors: &mut Vec<FieldError>,
    ) -> Result<bool, Error> {
        if let Cursor::Rows(remaining) = &mut self.cursor {
            for (index, value) in remaining.by_ref() {
                path.truncate(self.base);
                write!(path, "[{index}]").expect("writing to a String");
                let Some(object) = value.as_object() else {
                    type_error(context, errors, FieldTarget::new(path), value, "object")?;
                    continue;
                };
                self.row.load(object);
                self.field = 0;
                return Ok(true);
            }
        }
        path.truncate(self.parent);
        Ok(false)
    }
}

pub(super) fn type_error(
    context: &Context<'_>,
    errors: &mut Vec<FieldError>,
    target: FieldTarget<'_>,
    raw: &JsonValue,
    expected: &str,
) -> Result<(), Error> {
    // Roots and array rows can fail their object check before field traversal.
    // A number outside the supported range is invalid input at every position.
    if let Some(error) = raw.__input_error() {
        return Err(error);
    }
    let mut params = Params::new();
    params.insert("expected", expected);
    errors.push(context.paths(target).error(
        target.field_name(),
        raw.kind(),
        TYPE_FAILURE,
        TYPE_FAILURE,
        params,
    ));
    context.proceed(errors)
}

pub(super) async fn validate_fields<'a>(
    context: &Context<'_>,
    errors: &mut Vec<FieldError>,
    scope: &'a Scope,
    object: &'a serde_json::Map<String, JsonValue>,
    projected: bool,
) -> Result<(), Error> {
    let mut root = Frame::new(scope, projected);
    root.row.load(object);
    let mut stack = Vec::<Frame<'a>>::new();
    let mut depth = 0;
    let mut path = String::new();
    let mut key_path = Path::default();
    loop {
        let frame = if depth == 0 {
            &mut root
        } else {
            &mut stack[depth - 1]
        };
        if let Some(next) = frame
            .validate_row(&mut path, &mut key_path, context, errors)
            .await?
        {
            if depth == stack.len() {
                stack.push(Frame::new(next.scope(), next.projected));
            }
            if stack[depth].enter(next, &mut path, context, errors)? {
                depth += 1;
            }
            continue;
        }
        if frame.advance(&mut path, context, errors)? {
            continue;
        }
        if depth == 0 {
            return Ok(());
        }
        depth -= 1;
    }
}

pub(super) fn preflight_fields(
    context: &Context<'_>,
    parent: &str,
    scope: &Scope,
) -> Result<(), crate::Error> {
    let object = serde_json::Map::new();
    let mut access = Row::new(scope, false);
    access.load(&object);

    for (name, field, value) in access.fields(0) {
        let target = FieldTarget::schema(parent, name);
        field
            .group
            .validate_with_fields(target, &value, context, &access)?;

        if field.children.is_declared() || field.entries.is_some() {
            preflight_children(context, &namespace(parent, name), field)?;
        }
    }

    Ok(())
}

fn preflight_children(context: &Context<'_>, parent: &str, field: &Node) -> Result<(), Error> {
    if let Fields::Declared(children) = &field.children {
        return preflight_fields(context, parent, children);
    }
    if let Some(entries) = field.entries.as_deref() {
        let access = Row::new(&EMPTY, false);
        let check = |name: &str, entry: &Node| {
            let target = FieldTarget::schema(parent, name);
            entry.group.validate_with_fields(
                target,
                &Field::new(None, entry.ty, false),
                context,
                &access,
            )?;
            preflight_children(context, &namespace(parent, name), entry)
        };
        match entries {
            Entries::Array(item) => check("items", item)?,
            Entries::Map { keys, values } => {
                if let Some(key) = keys {
                    check("keys", key)?;
                }
                if let Some(value) = values {
                    check("values", value)?;
                }
            }
        }
    }
    Ok(())
}
