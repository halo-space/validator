use std::sync::Arc;

use super::{Context, Validator};

impl Validator {
    /// Returns a handle for one request. The handle shares rules, caches
    /// and statistics with the original validator. Rebinding replaces the
    /// context only on the new handle. No request data enters the caches.
    ///
    /// [crate::Rule::check] and struct-level checks read the same data via
    /// [crate::Field::context] and [crate::valid::Valid::context].
    /// [Validator::compile] produces a request-independent plan.
    pub fn with_context<T: Send + Sync + 'static>(&self, context: Arc<T>) -> Self {
        Self {
            shared: Arc::clone(&self.shared),
            request: Some(context),
        }
    }

    /// Borrows the bound data in a handwritten [crate::Validate] implementation.
    /// Returns `None` when absent or bound to a different type.
    pub fn context<T: 'static>(&self) -> Option<&T> {
        self.request.as_ref()?.downcast_ref()
    }

    pub(super) fn execution<'a>(&'a self, context: Context<'a>) -> Context<'a> {
        context.bind(self.shared.config.fail_fast, self.request.as_ref())
    }
}
