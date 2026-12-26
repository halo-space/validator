use crate::{Field, Rule, Signature};

#[derive(Debug)]
pub(crate) struct ExcludesAll;

impl Rule for ExcludesAll {
    fn signature(&self) -> Signature {
        Signature::text("value")
    }

    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        Ok(field
            .value()
            .string()
            .and_then(|text| field.params().contains_any("value", &text))
            .is_some_and(|found| !found))
    }
}
