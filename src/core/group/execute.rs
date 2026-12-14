use crate::core::{Access, Context, Error, Field, FieldError, FieldParts, Items, Params, Value};
use crate::field_error;
use crate::target::FieldTarget;

use super::model::{Action, Check, CheckOutput, FieldMeta, Flow, Group, Leaf, Scope};

impl Group {
    pub(crate) fn prepare<V: Value>(&self) -> Result<(), Error> {
        let target = FieldMeta::new(FieldTarget::value());
        self.declared_params::<V>(&target, None, &Context::new(), Scope::default())
    }

    pub(crate) async fn value<V: Value>(
        &self,
        value: &V,
        preflight: bool,
        context: Context<'_>,
    ) -> Result<(), Error> {
        let target = FieldMeta::new(FieldTarget::value());
        if preflight {
            self.declared_params::<V>(&target, Some(value), &context, Scope::default())?;
        }
        let mut errors = Vec::new();
        self.run(&mut errors, &target, value, &context, Scope::default())
            .await?;
        if errors.is_empty() {
            Ok(())
        } else {
            Err(Error::failed(errors))
        }
    }

    pub(crate) async fn execute_spec<V: Value, A: Access>(
        &self,
        errors: &mut Vec<FieldError>,
        target: FieldTarget<'_>,
        value: &V,
        context: &Context<'_>,
        access: &A,
    ) -> Result<Flow, Error> {
        let target = FieldMeta::new(target);
        let flow = self
            .run(
                errors,
                &target,
                value,
                context,
                Scope {
                    access: Some(access),
                    items: None,
                },
            )
            .await?;
        context.proceed(errors)?;
        Ok(flow)
    }

    pub(crate) async fn execute_spec_with_items<V: Value, A: Access, I: Items>(
        &self,
        errors: &mut Vec<FieldError>,
        target: FieldTarget<'_>,
        value: &V,
        context: &Context<'_>,
        access: &A,
        items: &I,
    ) -> Result<Flow, Error> {
        let target = FieldMeta::new(target);
        let flow = self
            .run(
                errors,
                &target,
                value,
                context,
                Scope {
                    access: Some(access),
                    items: Some(items),
                },
            )
            .await?;
        context.proceed(errors)?;
        Ok(flow)
    }

    pub(crate) async fn execute_with_fields<V: Value, A: Access>(
        &self,
        errors: &mut Vec<FieldError>,
        target: FieldTarget<'_>,
        value: &V,
        context: &Context<'_>,
        access: &A,
    ) -> Result<(), Error> {
        self.execute_spec(errors, target, value, context, access)
            .await
            .map(|_| ())
    }

    pub(crate) async fn execute_with_fields_and_items<V: Value, A: Access, I: Items>(
        &self,
        errors: &mut Vec<FieldError>,
        target: FieldTarget<'_>,
        value: &V,
        context: &Context<'_>,
        access: &A,
        items: &I,
    ) -> Result<(), Error> {
        self.execute_spec_with_items(errors, target, value, context, access, items)
            .await
            .map(|_| ())
    }

    async fn run<V: Value>(
        &self,
        errors: &mut Vec<FieldError>,
        target: &FieldMeta<'_>,
        value: &V,
        context: &Context<'_>,
        scope: Scope<'_>,
    ) -> Result<Flow, Error> {
        for step in &self.steps {
            let display = step.display.as_deref();
            match step.action.as_ref() {
                Action::Single(Leaf::OmitEmpty) => {
                    if value.is_empty_value() {
                        return Ok(Flow::Stop);
                    }
                }
                Action::Single(Leaf::Rule {
                    name,
                    params,
                    handler,
                }) => {
                    if !self
                        .rule_passes(target, value, context, params, handler, scope)
                        .await?
                    {
                        errors.push(field_error(
                            target.target,
                            value.kind(),
                            display.unwrap_or(name),
                            name,
                            params.clone(),
                        ));
                    }
                }
                Action::Any { checks, reason } => {
                    let mut passes = false;
                    for check in checks {
                        match self.evaluate(target, value, check, context, scope).await? {
                            CheckOutput::Pass => {
                                passes = true;
                                break;
                            }
                            CheckOutput::Fail => {}
                            CheckOutput::Stop => return Ok(Flow::Stop),
                        }
                    }

                    if !passes {
                        let rule = display.unwrap_or(reason);
                        errors.push(field_error(
                            target.target,
                            value.kind(),
                            rule,
                            reason,
                            Params::new(),
                        ));
                    }
                }
            }
            // Alias alternatives have a private error buffer. Stop the current
            // group here and let the caller decide whether the failure counts.
            if context.fail_fast && !errors.is_empty() {
                return Ok(Flow::Stop);
            }
        }

        Ok(Flow::Continue)
    }

    async fn evaluate<V: Value>(
        &self,
        target: &FieldMeta<'_>,
        value: &V,
        check: &Check,
        context: &Context<'_>,
        scope: Scope<'_>,
    ) -> Result<CheckOutput, Error> {
        match check {
            Check::Direct(Leaf::OmitEmpty) => Ok(if value.is_empty_value() {
                CheckOutput::Stop
            } else {
                CheckOutput::Pass
            }),
            Check::Direct(Leaf::Rule {
                name: _,
                params,
                handler,
            }) => Ok(
                if self
                    .rule_passes(target, value, context, params, handler, scope)
                    .await?
                {
                    CheckOutput::Pass
                } else {
                    CheckOutput::Fail
                },
            ),
            Check::Alias { name: _, group } => {
                let mut errors = Vec::new();
                let flow = Box::pin(group.run(&mut errors, target, value, context, scope)).await?;
                if flow == Flow::Stop && errors.is_empty() {
                    Ok(CheckOutput::Stop)
                } else if errors.is_empty() {
                    Ok(CheckOutput::Pass)
                } else {
                    Ok(CheckOutput::Fail)
                }
            }
        }
    }

    async fn rule_passes<V: Value>(
        &self,
        target: &FieldMeta<'_>,
        value: &V,
        context: &Context<'_>,
        params: &Params,
        handler: &crate::rules::Handler,
        scope: Scope<'_>,
    ) -> Result<bool, Error> {
        if value.is_none() && !handler.runner().validates_none() {
            return Ok(true);
        }

        let field = Field::for_validation(
            FieldParts {
                meta: target,
                params,
                value,
            },
            context,
            scope.access,
            scope.items,
        );
        handler.check(&field).await
    }

    pub(super) fn with_field<V, T>(
        target: &FieldMeta<'_>,
        value: &V,
        context: &Context<'_>,
        params: &Params,
        scope: Scope<'_>,
        call: impl FnOnce(&Field<'_>) -> Result<T, Error>,
    ) -> Result<T, Error>
    where
        V: Value,
    {
        let field = Field::for_validation(
            FieldParts {
                meta: target,
                params,
                value,
            },
            context,
            scope.access,
            scope.items,
        );

        call(&field)
    }
}
