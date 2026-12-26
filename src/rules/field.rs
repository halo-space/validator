mod condition;
mod relation;

pub(crate) use condition::Check;
pub(crate) use relation::Compare;

use crate::core::{Error, Registry};

pub(crate) fn load(registry: &mut Registry) -> Result<(), Error> {
    relation::load(registry)?;
    condition::load(registry)?;
    Ok(())
}
