use std::fmt::Write as _;

use serde_json::Value as JsonValue;

use crate::core::{Context, Flow};
use crate::target::FieldTarget;
use crate::{Error, FieldError, Params, Value, field_error};

use super::access::Row;
use super::compile::{Projection, Scope};
use super::items::Collection;
use super::path::namespace;
use super::{Fields, TYPE_FAILURE};

struct Child<'a> {
    name: &'a str,
    scope: &'a Scope,
    value: &'a JsonValue,
    projected: bool,
}

// One reusable frame per active depth. A child borrows the input and
// compiled scope directly, so its parent can move when the stack grows.
struct Frame<'a> {
    row: Row<'a>,
    field: usize,
    projected: bool,
    remaining: std::iter::Enumerate<std::slice::Iter<'a, JsonValue>>,
    parent: usize,
    base: usize,
}

impl<'a> Frame<'a> {
    fn new(scope: &'a Scope, projected: bool) -> Self {
        Self {
            row: Row::new(scope),
            field: 0,
            projected,
            remaining: [].iter().enumerate(),
            parent: 0,
            base: 0,
        }
    }

    async fn validate_row(
        &mut self,
        path: &str,
        context: &Context<'_>,
        errors: &mut Vec<FieldError>,
    ) -> Result<Option<Child<'a>>, Error> {
        let access = &self.row;
        for (i, (name, field, value)) in access.fields(self.field).enumerate() {
            let target = FieldTarget::new(path, name);
            let raw = value.raw().filter(|v| !v.is_null());
            if let (Some(ty), Some(raw)) = (field.ty, raw)
                && !ty.matches(raw)
            {
                type_error(context, errors, target, raw, ty.name())?;
                continue;
            }

            if let Some(error) = raw.and_then(Value::__input_error) {
                return Err(error);
            }

            let value = if self.projected && field.projection == Projection::Count {
                value.counted()
            } else {
                value
            };
            let children = raw.zip(field.children.declared());
            if !field.group.is_empty() {
                field.group.check_inputs(access)?;
                // Compilation only sees Kind::Option for untyped inputs.
                // Check the complete group before an alias or control rule
                // can short-circuit validation of this particular row.
                if field.dynamic_targets || (field.ty.is_none() && raw.is_some()) {
                    field
                        .group
                        .validate_with_fields(target, &value, context, access)?;
                }
                let flow = if let Some((JsonValue::Array(values), scope)) = children {
                    let items = Collection::new(values, scope);
                    field
                        .group
                        .execute_spec_with_items(errors, target, &value, context, access, &items)
                        .await?
                } else {
                    field
                        .group
                        .execute_spec(errors, target, &value, context, access)
                        .await?
                };
                if flow == Flow::Stop {
                    continue;
                }
            }
            if let Some((value, scope)) = children {
                if matches!(value, JsonValue::Array(values) if values.is_empty()) {
                    continue;
                }
                self.field += i + 1;
                // A fully retained parent also retains every descendant.
                let projected = self.projected && field.projection == Projection::Fields;
                return Ok(Some(Child {
                    name,
                    scope,
                    value,
                    projected,
                }));
            }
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
        if !path.is_empty() {
            path.push('.');
        }
        path.push_str(child.name);
        self.base = path.len();
        self.field = 0;
        self.projected = child.projected;
        self.row.reset(child.scope);
        match child.value {
            JsonValue::Array(values) => {
                self.remaining = values.iter().enumerate();
                self.advance(path, context, errors)
            }
            JsonValue::Object(object) => {
                self.remaining = [].iter().enumerate();
                self.row.load(object);
                Ok(true)
            }
            _ => unreachable!("child scopes require a checked object or array"),
        }
    }

    fn advance(
        &mut self,
        path: &mut String,
        context: &Context<'_>,
        errors: &mut Vec<FieldError>,
    ) -> Result<bool, Error> {
        for (index, value) in self.remaining.by_ref() {
            path.truncate(self.base);
            write!(path, "[{index}]").expect("writing to a String");
            let Some(object) = value.as_object() else {
                type_error(context, errors, FieldTarget::new("", path), value, "object")?;
                continue;
            };
            self.row.load(object);
            self.field = 0;
            return Ok(true);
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
    errors.push(field_error(
        target,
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
    loop {
        let frame = if depth == 0 {
            &mut root
        } else {
            &mut stack[depth - 1]
        };
        if let Some(next) = frame.validate_row(&path, context, errors).await? {
            if depth == stack.len() {
                stack.push(Frame::new(next.scope, next.projected));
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
    let mut access = Row::new(scope);
    access.load(&object);

    for (name, field, value) in access.fields(0) {
        let target = FieldTarget::new(parent, name);
        field
            .group
            .validate_with_fields(target, &value, context, &access)?;

        if let Fields::Declared(children) = &field.children {
            preflight_fields(context, &namespace(parent, name), children)?;
        }
    }

    Ok(())
}
