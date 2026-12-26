use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::{self, ThreadId};

use super::Validator;
use crate::Error;
use crate::schema::Tree;

#[derive(Default)]
pub(super) struct Cache {
    tree: OnceLock<Arc<Tree>>,
    // Only one compiler when caching. Uncached calls can run independently.
    active: Mutex<Vec<ThreadId>>,
    ready: Condvar,
}

struct Compilation<'a> {
    cache: &'a Cache,
    owner: ThreadId,
}

// Release waiters on success, validation error, or unwinding from an extension.
impl Drop for Compilation<'_> {
    fn drop(&mut self) {
        let mut active = self
            .cache
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        active.retain(|owner| *owner != self.owner);
        drop(active);
        self.cache.ready.notify_all();
    }
}

impl Validator {
    pub(super) fn schema_tree(&self) -> Result<Arc<Tree>, Error> {
        let schema = self.schema.as_ref().ok_or(Error::MissingSchema)?;
        let cache = &self.schema_cache;
        if let Some(tree) = cache.tree.get() {
            self.metrics.hit_schema();
            return Ok(Arc::clone(tree));
        }

        let shared = self.config.cache.schema != 0;
        let owner = thread::current().id();
        let mut active = cache
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if active.contains(&owner) {
            return Err(Error::InvalidSchema {
                reason: "recursive schema initialization on the same Validator".into(),
            });
        }
        if shared {
            active = cache
                .ready
                .wait_while(active, |owners| !owners.is_empty())
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(tree) = cache.tree.get() {
                self.metrics.hit_schema();
                return Ok(Arc::clone(tree));
            }
        }
        active.push(owner);
        let _compilation = Compilation { cache, owner };
        drop(active);

        // Never run signature or parameter callbacks under the mutex.
        self.metrics.miss_schema();
        let tree = Arc::new(schema.compile(&self.config.registry, self.config.depth)?);
        if shared {
            cache.tree.get_or_init(|| Arc::clone(&tree));
        }
        Ok(tree)
    }
}
