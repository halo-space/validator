use super::{Config, Context, Error, Paths, Selective, Validate, Validator};
use std::sync::Arc;

impl Config {
    /// Registers a named, nonempty list of relative Rust paths for [Validator::scene].
    ///
    /// Scene names are case sensitive and independent of rule and alias names.
    /// Paths are resolved against the actual input, just as in [Validator::partial].
    pub fn scene(
        mut self,
        name: impl Into<String>,
        fields: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> Result<Self, Error> {
        let name = name.into();
        crate::core::validate_name(&name).map_err(|name| Error::InvalidSchema {
            reason: format!("invalid scene name '{name}'"),
        })?;
        if self.scenes.contains_key(&name) {
            return Err(Error::DuplicateName { name });
        }
        let paths = Paths::new(fields);
        if paths.iter().len() == 0 || paths.iter().any(|path| path.trim().is_empty()) {
            return Err(Error::InvalidSchema {
                reason: format!("scene '{name}' requires nonempty field paths"),
            });
        }
        self.scenes.insert(name, Arc::new(paths));
        Ok(self)
    }
}

impl Validator {
    /// Validates only the fields registered by [Config::scene].
    ///
    /// An unregistered name returns [Error::InvalidSchema]. A path that does
    /// not exist on this input follows [Validator::partial] error semantics.
    pub async fn scene<T: Validate + Selective>(&self, value: &T, name: &str) -> Result<(), Error> {
        let paths = self
            .shared
            .config
            .scenes
            .get(name)
            .ok_or_else(|| Error::InvalidSchema {
                reason: format!("unknown scene '{name}'"),
            })?;
        self.selected(value, paths).await
    }

    // Matching flags belong to this execution. Only the path text is shared.
    pub(super) async fn selected<T: Validate + Selective>(
        &self,
        value: &T,
        paths: &Paths,
    ) -> Result<(), Error> {
        let fields = paths.index().with_keys();
        let context = self.execution(Context::partial(&fields));
        let result = self.__run(value, context).await;
        fields.finish(value, result, self.shared.config.fail_fast)
    }
}
