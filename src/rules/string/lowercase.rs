use crate::{Field, Rule};

#[derive(Debug)]
pub(crate) struct Lowercase;

impl Rule for Lowercase {
    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        Ok(field.value().string().is_some_and(|value| {
            let value = value.as_ref();
            if value.is_ascii() {
                // A bitwise reduction lets the compiler check long runs in parallel.
                !value.is_empty()
                    && !value
                        .bytes()
                        .fold(false, |found, b| found | b.is_ascii_uppercase())
            } else {
                value == value.to_lowercase()
            }
        }))
    }
}
