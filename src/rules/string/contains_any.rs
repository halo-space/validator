use crate::{Field, Rule, Signature};

#[derive(Debug)]
pub(crate) struct ContainsAny;

impl Rule for ContainsAny {
    fn signature(&self) -> Signature {
        Signature::text("value")
    }

    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        Ok(field
            .value()
            .string()
            .and_then(|text| field.params().contains_any("value", &text))
            .unwrap_or(false))
    }
}
