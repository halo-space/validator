use std::sync::Arc;

use crate::core::{Access, Cached, Context, Flow, Group, Items, Spec};
use crate::target::{FieldTarget, push_nested_errors};
use crate::traits::{Selective, Validate};
use crate::{Error, FieldError, Kind, Params, Value, field_error, valid};

use super::{Validator, cache::SpecKey};

#[doc(hidden)]
pub struct Plan {
    group: Arc<Cached<SpecKey, Group>>,
}

impl Validator {
    #[doc(hidden)]
    pub async fn __run<T: Selective>(
        &self,
        value: &T,
        mut context: Context<'_>,
    ) -> Result<(), Error> {
        let names = T::__names();
        context.names = Some(names);
        let mut result = value.__validate_with_context(self, &context).await;
        if let Err(Error::Failed(errors)) = &mut result {
            for error in errors {
                error.project(names);
            }
        }
        result
    }

    #[doc(hidden)]
    pub fn __check_keys<T: Selective>(&self, value: &T) -> Result<(), Error> {
        const { T::__NAMES.check() }
        value.__keys(&mut crate::core::Keys::new(T::__NAMES.entries))
    }

    #[doc(hidden)]
    pub fn __context(&self) -> Context<'_> {
        self.execution(Context::new())
    }

    #[doc(hidden)]
    pub async fn __validate_params<V, A>(
        &self,
        target: FieldTarget<'_>,
        value: &V,
        spec: &'static Spec,
        context: &Context<'_>,
        access: &A,
    ) -> Result<Plan, Error>
    where
        V: Value,
        A: Access,
    {
        let group = self.shared.compile_spec(spec, false)?;
        group.validate_spec(target, value, context, access)?;
        Ok(Plan { group })
    }

    #[doc(hidden)]
    pub async fn __validate_type_params<V, A>(
        &self,
        target: FieldTarget<'_>,
        spec: &'static Spec,
        context: &Context<'_>,
        access: &A,
    ) -> Result<Plan, Error>
    where
        V: Value,
        A: Access,
    {
        let group = self.shared.compile_spec(spec, false)?;
        group.validate_type_spec::<V, A>(target, context, access)?;
        Ok(Plan { group })
    }

    // Static element kinds were checked outside the loop. For dynamic
    // elements validate all parameters before any rule can stop the item.
    #[doc(hidden)]
    #[inline]
    pub fn __prepare_item<V: Value, A: Access>(
        &self,
        target: FieldTarget<'_>,
        value: &V,
        plans: &[&Plan],
        context: &Context<'_>,
        access: &A,
    ) -> Result<(), Error> {
        if V::declared_kind().is_none() {
            for plan in plans {
                plan.group.validate_spec(target, value, context, access)?;
            }
        }
        Ok(())
    }

    #[doc(hidden)]
    pub async fn __validate_spec<V, A>(
        &self,
        errors: &mut Vec<FieldError>,
        target: FieldTarget<'_>,
        value: &V,
        plan: &Plan,
        context: &Context<'_>,
        access: &A,
    ) -> Result<bool, Error>
    where
        V: Value,
        A: Access,
    {
        plan.group
            .execute_spec(errors, target, value, context, access)
            .await
            .map(|flow| flow == Flow::Stop)
    }

    #[doc(hidden)]
    pub async fn __validate_item_params<A, I>(
        &self,
        target: FieldTarget<'_>,
        spec: &'static Spec,
        context: &Context<'_>,
        access: &A,
        items: &I,
    ) -> Result<Plan, Error>
    where
        A: Access,
        I: Items + Value,
    {
        let group = self.shared.compile_spec(spec, true)?;
        group.validate_spec_with_items(target, items, context, access, items)?;
        Ok(Plan { group })
    }

    #[doc(hidden)]
    pub async fn __validate_items<A, I>(
        &self,
        errors: &mut Vec<FieldError>,
        target: FieldTarget<'_>,
        plan: &Plan,
        context: &Context<'_>,
        access: &A,
        items: &I,
    ) -> Result<bool, Error>
    where
        A: Access,
        I: Items + Value,
    {
        plan.group
            .execute_spec_with_items(errors, target, items, context, access, items)
            .await
            .map(|flow| flow == Flow::Stop)
    }

    #[doc(hidden)]
    pub fn __skip_empty<V: Value>(&self, value: &V) -> bool {
        value.is_empty_value()
    }

    #[doc(hidden)]
    pub fn __validate_required_option<T>(
        &self,
        errors: &mut Vec<FieldError>,
        target: FieldTarget<'_>,
        value: &Option<T>,
        context: &Context<'_>,
    ) -> Result<(), Error> {
        if value.is_none() {
            errors.push(field_error(
                context,
                target,
                Kind::Option,
                "required",
                "required",
                Params::new(),
            ));
        }
        context.proceed(errors)
    }

    #[doc(hidden)]
    #[expect(
        clippy::manual_async_fn,
        reason = "explicit Send breaks recursive derive inference cycles (E0391)"
    )]
    pub fn __validate_nested<T: Validate + Selective>(
        &self,
        errors: &mut Vec<FieldError>,
        target: FieldTarget<'_>,
        value: &T,
        context: &Context<'_>,
    ) -> impl std::future::Future<Output = Result<(), Error>> + Send {
        async move {
            let child = context.child(target.field_name(), self.shared.config.depth)?;
            match value.__validate_with_context(self, &child).await {
                Ok(()) => {}
                Err(nested) if nested.is_failed() => push_nested_errors(errors, target, nested),
                Err(error) => return Err(error),
            }
            context.proceed(errors)
        }
    }

    #[doc(hidden)]
    pub async fn __validate_nested_option<T: Validate + Selective>(
        &self,
        errors: &mut Vec<FieldError>,
        target: FieldTarget<'_>,
        value: &Option<T>,
        context: &Context<'_>,
    ) -> Result<(), Error> {
        if let Some(value) = value {
            self.__validate_nested(errors, target, value, context)
                .await?;
        }
        Ok(())
    }

    #[doc(hidden)]
    pub fn __valid<'a>(
        &'a self,
        type_name: &'a str,
        errors: &'a mut Vec<FieldError>,
        kind: &'a (dyn Fn(&str) -> Option<Kind> + Sync),
    ) -> valid::Valid<'a> {
        let mut valid = valid::Valid::new(type_name, errors, kind);
        valid.request = self.request.as_ref();
        valid
    }

    #[doc(hidden)]
    pub fn __retain_selected_struct_errors(
        &self,
        errors: &mut Vec<FieldError>,
        start: usize,
        context: &Context<'_>,
    ) -> Result<(), Error> {
        if context.is_full() || start == errors.len() {
            return context.proceed(errors);
        }

        let mut index = 0;
        errors.retain(|error| {
            let selected = index < start || context.accepts(error.struct_field());
            index += 1;
            selected
        });
        context.proceed(errors)
    }
}
