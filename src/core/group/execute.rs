use crate::core::{
    Access, Context, Error, Field, FieldError, FieldParts, Items, Outcome, Params, Value,
};
use crate::target::FieldTarget;

use super::model::{Action, Check, FieldMeta, Flow, Group, Leaf, Scope};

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
        let mut target = FieldMeta::new(FieldTarget::value());
        if preflight {
            self.declared_params::<V>(&target, Some(value), &context, Scope::default())?;
        }
        let mut errors = Vec::new();
        self.run(&mut errors, &mut target, value, &context, Scope::default())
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
        let mut target = FieldMeta::new(target);
        let flow = self
            .run(
                errors,
                &mut target,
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
        let mut target = FieldMeta::new(target);
        let flow = self
            .run(
                errors,
                &mut target,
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

    async fn run<V: Value>(
        &self,
        errors: &mut Vec<FieldError>,
        target: &mut FieldMeta<'_>,
        value: &V,
        context: &Context<'_>,
        scope: Scope<'_>,
    ) -> Result<Flow, Error> {
        let mut steps = self.steps.iter();
        while let Some(step) = steps.next() {
            let (name, params) = match step.action.as_ref() {
                Action::Single(leaf) => {
                    match Self::evaluate_leaf(target, value, context, leaf, scope).await? {
                        Outcome::Pass => continue,
                        Outcome::Stop => return Ok(Flow::Stop),
                        Outcome::Fail => match leaf {
                            Leaf::Rule { name, params, .. } => (name, params.clone()),
                            Leaf::OmitEmpty => unreachable!("omitempty cannot fail"),
                        },
                    }
                }
                Action::Any { checks, reason } => {
                    match Self::alternatives(target, value, checks, context, scope).await? {
                        Outcome::Pass => continue,
                        Outcome::Stop => return Ok(Flow::Stop),
                        Outcome::Fail => (reason, Params::new()),
                    }
                }
            };
            let paths =
                target.error_paths(context, context.fail_fast || steps.as_slice().is_empty());
            errors.push(paths.error(
                target.target.field_name(),
                value.kind(),
                step.display.as_deref().unwrap_or(name),
                name,
                params,
            ));
            if context.fail_fast {
                return Ok(Flow::Stop);
            }
        }
        Ok(Flow::Continue)
    }

    // A rejected branch contributes only to the outer alternative's result.
    // Do not materialize errors, paths or parameters that cannot escape it.
    async fn alternatives<V: Value>(
        target: &FieldMeta<'_>,
        value: &V,
        checks: &[Check],
        context: &Context<'_>,
        scope: Scope<'_>,
    ) -> Result<Outcome, Error> {
        'branches: for check in checks {
            let steps = match check {
                Check::Direct(leaf) => {
                    match Self::evaluate_leaf(target, value, context, leaf, scope).await? {
                        Outcome::Fail => continue,
                        result => return Ok(result),
                    }
                }
                Check::Alias { group, .. } => &group.steps,
            };

            // Even after a failure the remaining rules can have side effects
            // or return an execution error. Only fail-fast may skip them.
            let mut failed = false;
            for step in steps {
                let outcome = match step.action.as_ref() {
                    Action::Single(leaf) => {
                        Self::evaluate_leaf(target, value, context, leaf, scope).await?
                    }
                    // Only nested alternatives require recursive future storage.
                    Action::Any { checks, .. } => {
                        Box::pin(Self::alternatives(target, value, checks, context, scope)).await?
                    }
                };
                match outcome {
                    Outcome::Pass => {}
                    Outcome::Fail if context.fail_fast => continue 'branches,
                    Outcome::Fail => failed = true,
                    Outcome::Stop if failed => continue 'branches,
                    Outcome::Stop => return Ok(Outcome::Stop),
                }
            }
            if !failed {
                return Ok(Outcome::Pass);
            }
        }
        Ok(Outcome::Fail)
    }

    async fn evaluate_leaf<V: Value>(
        target: &FieldMeta<'_>,
        value: &V,
        context: &Context<'_>,
        leaf: &Leaf,
        scope: Scope<'_>,
    ) -> Result<Outcome, Error> {
        let Leaf::Rule {
            params, handler, ..
        } = leaf
        else {
            return Ok(if value.is_empty_value() {
                Outcome::Stop
            } else {
                Outcome::Pass
            });
        };
        if value.is_none() && !handler.metadata().validates_none() {
            return Ok(Outcome::Pass);
        }

        let field = Field::for_validation(
            FieldParts {
                meta: target,
                params,
                value,
                request: context.request,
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
                // Preflight must give the same result before and after cache warmup.
                request: None,
            },
            context,
            scope.access,
            scope.items,
        );

        call(&field)
    }
}
