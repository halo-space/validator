use crate::{Field, Rule, Signature};

#[derive(Debug)]
pub(crate) struct OneOfCi;

impl Rule for OneOfCi {
    fn signature(&self) -> Signature {
        Signature::list("values")
    }

    fn validate_params(&self, field: &Field<'_>) -> Result<(), crate::Error> {
        super::validate(field, "oneofci")
    }

    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        Ok(super::contains_ignore_case(field, "oneofci")?.unwrap_or(false))
    }
}
