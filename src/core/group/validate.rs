use crate::core::{Access, Context, Error, Items, Kind, Value};
use crate::target::FieldTarget;

use super::model::{Action, Check, FieldMeta, Group, Leaf, Scope, TypeValue};

impl Group {
    // Input validity belongs to the current row, even for a cached static plan.
    pub(crate) fn check_inputs(&self, access: &impl Access) -> Result<(), Error> {
        for name in &self.targets {
            if let Some(field) = access.field(name)
                && let Some(error) = field.value().__input_error()
            {
                return Err(error);
            }
        }
        Ok(())
    }

    pub(crate) fn validate_spec<V, A>(
        &self,
        target: FieldTarget<'_>,
        value: &V,
        context: &Context<'_>,
        access: &A,
    ) -> Result<(), Error>
    where
        V: Value,
        A: Access,
    {
        self.check_inputs(access)?;
        let target = FieldMeta::new(target);
        self.declared_params::<V>(
            &target,
            Some(value),
            context,
            Scope {
                access: Some(access),
                items: None,
            },
        )
    }

    pub(crate) fn validate_type_spec<V, A>(
        &self,
        target: FieldTarget<'_>,
        context: &Context<'_>,
        access: &A,
    ) -> Result<(), Error>
    where
        V: Value,
        A: Access,
    {
        self.check_inputs(access)?;
        let target = FieldMeta::new(target);
        self.declared_params::<V>(
            &target,
            None,
            context,
            Scope {
                access: Some(access),
                items: None,
            },
        )
    }

    pub(crate) fn validate_spec_with_items<V, A, I>(
        &self,
        target: FieldTarget<'_>,
        value: &V,
        context: &Context<'_>,
        access: &A,
        items: &I,
    ) -> Result<(), Error>
    where
        V: Value,
        A: Access,
        I: Items,
    {
        self.check_inputs(access)?;
        let target = FieldMeta::new(target);
        self.params(
            &target,
            value,
            context,
            Scope {
                access: Some(access),
                items: Some(items),
            },
        )
    }

    pub(crate) fn validate_with_fields<V, A>(
        &self,
        target: FieldTarget<'_>,
        value: &V,
        context: &Context<'_>,
        access: &A,
    ) -> Result<(), Error>
    where
        V: Value,
        A: Access,
    {
        let target = FieldMeta::new(target);
        self.params(
            &target,
            value,
            context,
            Scope {
                access: Some(access),
                items: None,
            },
        )
    }

    fn params<V: Value>(
        &self,
        target: &FieldMeta<'_>,
        value: &V,
        context: &Context<'_>,
        scope: Scope<'_>,
    ) -> Result<(), Error> {
        for step in &self.steps {
            match step.action.as_ref() {
                Action::Single(check) => self.check(target, value, context, check, scope)?,
                Action::Any { checks, .. } => {
                    for check in checks {
                        match check {
                            Check::Direct(leaf) => {
                                self.check(target, value, context, leaf, scope)?
                            }
                            Check::Alias { group, .. } => {
                                group.params(target, value, context, scope)?
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn declared_params<V: Value>(
        &self,
        target: &FieldMeta<'_>,
        value: Option<&V>,
        context: &Context<'_>,
        scope: Scope<'_>,
    ) -> Result<(), Error> {
        if let Some(kind) = V::declared_kind() {
            if let Some(prepared) = &self.prepared {
                if prepared.get() == Some(&kind) {
                    return Ok(());
                }
                self.params(target, &TypeValue { kind }, context, scope)?;
                let _ = prepared.set(kind);
                return Ok(());
            }
            return self.params(target, &TypeValue { kind }, context, scope);
        }

        match value {
            Some(value) => {
                if let Some(error) = value.__input_error() {
                    return Err(error);
                }
                self.params(target, value, context, scope)
            }
            // An empty dynamic collection has no concrete element type yet.
            // As in schema preflight, defer kind-specific checks to actual data.
            None => self.params(target, &TypeValue { kind: Kind::Option }, context, scope),
        }
    }

    fn check<V: Value>(
        &self,
        target: &FieldMeta<'_>,
        value: &V,
        context: &Context<'_>,
        check: &Leaf,
        scope: Scope<'_>,
    ) -> Result<(), Error> {
        match check {
            Leaf::Rule {
                params, handler, ..
            } => Self::with_field(target, value, context, params, scope, |field| {
                handler.metadata().validate_params(field)
            }),
            Leaf::OmitEmpty => Ok(()),
        }
    }
}
