use std::fmt::Write as _;

use serde_json::Value as JsonValue;

use crate::core::Context;
use crate::target::FieldTarget;
use crate::{Error, FieldError, Params, Value, field_error};

use super::access::{Object, Rows};
use super::compile::Scope;
use super::items::Collection;
use super::path::namespace;
use super::{Fields, TYPE_FAILURE, Type};

pub(super) async fn validate_fields(
    context: &Context<'_>,
    errors: &mut Vec<FieldError>,
    parent: &str,
    access: &Object<'_>,
) -> Result<(), Error> {
    for (name, field, value) in access.fields() {
        let target = FieldTarget::new(parent, name);

        if value.is_none() {
            field
                .group
                .execute_with_fields(errors, target, value, context, access)
                .await?;
            continue;
        }

        let raw = value.raw().expect("non-null Schema value has raw data");

        if let Some(ty) = field.ty
            && !ty.matches(raw)
        {
            let mut params = Params::new();
            params.insert("expected", ty.name());
            errors.push(field_error(
                target,
                raw.kind(),
                TYPE_FAILURE,
                TYPE_FAILURE,
                params,
            ));
            context.proceed(errors)?;
            continue;
        }

        if field.ty == Some(Type::Array) {
            let values = raw
                .as_array()
                .expect("array type is checked before rule execution");
            match &field.children {
                Fields::Absent => {
                    field
                        .group
                        .execute_with_fields(errors, target, value, context, access)
                        .await?;
                }
                Fields::Declared(children) => {
                    let items = Collection::new(values, children);
                    field
                        .group
                        .execute_with_fields_and_items(
                            errors, target, value, context, access, &items,
                        )
                        .await?;
                    // One recursive future per non-empty array.
                    if !values.is_empty() {
                        Box::pin(validate_array_fields(
                            context, errors, parent, name, children, values, &items,
                        ))
                        .await?;
                    }
                }
            }
        } else {
            field
                .group
                .execute_with_fields(errors, target, value, context, access)
                .await?;

            if let Fields::Declared(children) = &field.children
                && let Some(object) = raw.as_object()
            {
                let parent = namespace(parent, name);
                let mut rows = Rows::new(children);
                Box::pin(validate_fields(
                    context,
                    errors,
                    &parent,
                    &rows.load(object),
                ))
                .await?;
            }
        }
    }

    Ok(())
}

pub(super) fn preflight_fields(
    context: &Context<'_>,
    parent: &str,
    scope: &Scope,
) -> Result<(), crate::Error> {
    let object = serde_json::Map::new();
    let mut rows = Rows::new(scope);
    let access = rows.load(&object);

    for (name, field, value) in access.fields() {
        let target = FieldTarget::new(parent, name);
        field
            .group
            .validate_with_fields(target, value, context, &access)?;

        if let Fields::Declared(children) = &field.children {
            preflight_fields(context, &namespace(parent, name), children)?;
        }
    }

    Ok(())
}

async fn validate_array_fields(
    context: &Context<'_>,
    errors: &mut Vec<FieldError>,
    parent: &str,
    name: &str,
    scope: &Scope,
    values: &[JsonValue],
    items: &Collection<'_>,
) -> Result<(), Error> {
    let mut rows = Rows::new(scope);
    let mut cached = items.cached();
    let mut path = namespace(parent, name);
    let base = path.len();
    for (index, value) in values.iter().enumerate() {
        path.truncate(base);
        write!(&mut path, "[{index}]").expect("writing to a String");
        let Some(object) = value.as_object() else {
            let mut params = Params::new();
            params.insert("expected", "object");
            errors.push(field_error(
                FieldTarget::new("", &path),
                value.kind(),
                TYPE_FAILURE,
                TYPE_FAILURE,
                params,
            ));
            context.proceed(errors)?;
            continue;
        };

        let access = cached.next().unwrap_or_else(|| rows.load(object));
        validate_fields(context, errors, &path, &access).await?;
    }

    Ok(())
}
