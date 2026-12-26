use crate::{Field, Rule, Signature};

#[derive(Debug)]
pub(crate) struct EqIgnoreCase;

impl Rule for EqIgnoreCase {
    fn signature(&self) -> Signature {
        Signature::text("value")
    }

    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        Ok(compare(field).unwrap_or(false))
    }
}

pub(super) fn compare(field: &Field<'_>) -> Option<bool> {
    let value = field.value().string()?;
    field.params().eq_ignore_case("value", &value)
}
