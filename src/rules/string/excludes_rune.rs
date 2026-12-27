use crate::{Field, Rule, Signature};

#[derive(Debug)]
pub(crate) struct ExcludesRune;

impl Rule for ExcludesRune {
    fn signature(&self) -> Signature {
        Signature::text("value")
    }

    fn validate_params(&self, field: &Field<'_>) -> Result<(), crate::Error> {
        super::rune(field, "excludesrune").map(|_| ())
    }

    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        let ch = super::rune(field, "excludesrune")?;
        Ok(field.value().string().is_some_and(|s| !s.contains(ch)))
    }
}
