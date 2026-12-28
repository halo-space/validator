use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use crate::core::{Cached, Context, Group};
use crate::{Error, Value};

use super::Validator;

/// A typed, reusable single-value rule group returned by [Validator::compile].
/// Clones share the rules and remain valid after cache eviction or validator drop.
pub struct Compiled<V> {
    group: Arc<Cached<Arc<str>, Group>>,
    fail_fast: bool,
    request: Option<crate::core::Request>,
    input: PhantomData<fn(&V)>,
}

impl<V> Clone for Compiled<V> {
    fn clone(&self) -> Self {
        Self {
            group: Arc::clone(&self.group),
            fail_fast: self.fail_fast,
            request: self.request.clone(),
            input: PhantomData,
        }
    }
}

impl<V> fmt::Debug for Compiled<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Compiled")
            .field("input", &std::any::type_name::<V>())
            .finish_non_exhaustive()
    }
}

impl Validator {
    /// Parses, binds and preflights a single-value expression without running rules.
    /// Values with a dynamic kind also undergo preflight for each concrete input.
    /// Compilation never captures request data. Use [Compiled::with_context]
    /// on the returned plan when executing request-dependent rules.
    ///
    /// ```
    /// use halo::validator::prelude::*;
    ///
    /// # async fn run() -> Result<(), Error> {
    /// let quantity = Validator::new().compile::<u32>("min=1")?;
    /// quantity.check(&2).await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn compile<V: Value>(&self, rules: impl AsRef<str>) -> Result<Compiled<V>, Error> {
        let group = self.shared.group(rules.as_ref())?;
        group.prepare::<V>()?;
        Ok(Compiled {
            group,
            fail_fast: self.shared.config.fail_fast,
            request: None,
            input: PhantomData,
        })
    }
}

impl<V> Compiled<V> {
    /// Shares the compiled rules with a handle bound to this request.
    /// The original plan stays unchanged. Cloning a bound handle keeps
    /// its context alive until the last such handle is dropped.
    pub fn with_context<T: Send + Sync + 'static>(&self, context: Arc<T>) -> Self {
        Self {
            group: Arc::clone(&self.group),
            fail_fast: self.fail_fast,
            request: Some(context),
            input: PhantomData,
        }
    }
}

impl<V: Value> Compiled<V> {
    /// Checks one input without parsing the expression or consulting the validator cache.
    pub async fn check(&self, value: &V) -> Result<(), Error> {
        self.group
            .value(
                value,
                V::declared_kind().is_none(),
                Context::new().bind(self.fail_fast, self.request.as_ref()),
            )
            .await
    }
}
