use crate::core::{Access, Context, Error, Field, FieldError, FieldParts, Items, Params, Value};
use crate::field_error;
use crate::target::FieldTarget;

use super::model::{Check, CheckOutput, Execution, FieldMeta, Flow, Group, Scope, Step};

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
        self.run(
            &mut errors,
            &target,
            value,
            &context,
            None,
            Scope::default(),
        )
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
                None,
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
                None,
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
        display_rule: Option<&str>,
        scope: Scope<'_>,
    ) -> Result<Flow, Error> {
        let exec = Execution {
            context,
            display_rule,
            scope,
        };

        for step in &self.steps {
            match step {
                Step::Check(check) => {
                    if self
                        .execute_check(errors, target, value, check, &exec)
                        .await?
                        == Flow::Stop
                    {
                        return Ok(Flow::Stop);
                    }
                }
                Step::Any { checks, reason } => {
                    let mut passes = false;
                    for check in checks {
                        match self.evaluate(target, value, check, &exec).await? {
                            CheckOutput::Pass => {
                                passes = true;
                                break;
                            }
                            CheckOutput::Fail => {}
                            CheckOutput::Stop => return Ok(Flow::Stop),
                        }
                    }

                    if !passes {
                        let rule = exec.display_rule.unwrap_or(reason);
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

    async fn execute_check<V: Value>(
        &self,
        errors: &mut Vec<FieldError>,
        target: &FieldMeta<'_>,
        value: &V,
        check: &Check,
        exec: &Execution<'_, '_, '_>,
    ) -> Result<Flow, Error> {
        match check {
            Check::OmitEmpty => {
                if value.is_empty_value() {
                    return Ok(Flow::Stop);
                }
            }
            Check::Rule {
                name,
                params,
                handler,
            } => {
                if !self
                    .rule_passes(target, value, exec.context, params, handler, exec.scope)
                    .await?
                {
                    errors.push(field_error(
                        target.target,
                        value.kind(),
                        exec.display_rule.unwrap_or(name),
                        name,
                        params.clone(),
                    ));
                }
            }
            Check::Alias { name, group } => {
                return Box::pin(group.run(
                    errors,
                    target,
                    value,
                    exec.context,
                    Some(exec.display_rule.unwrap_or(name)),
                    exec.scope,
                ))
                .await;
            }
        }

        Ok(Flow::Continue)
    }

    async fn evaluate<V: Value>(
        &self,
        target: &FieldMeta<'_>,
        value: &V,
        check: &Check,
        exec: &Execution<'_, '_, '_>,
    ) -> Result<CheckOutput, Error> {
        match check {
            Check::OmitEmpty => Ok(if value.is_empty_value() {
                CheckOutput::Stop
            } else {
                CheckOutput::Pass
            }),
            Check::Rule {
                name: _,
                params,
                handler,
            } => Ok(
                if self
                    .rule_passes(target, value, exec.context, params, handler, exec.scope)
                    .await?
                {
                    CheckOutput::Pass
                } else {
                    CheckOutput::Fail
                },
            ),
            Check::Alias { name: _, group } => {
                let mut errors = Vec::new();
                let flow =
                    Box::pin(group.run(&mut errors, target, value, exec.context, None, exec.scope))
                        .await?;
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
