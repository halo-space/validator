use std::sync::OnceLock;

use regex::Regex;

use crate::{Field, Rule};

#[derive(Debug)]
pub(crate) struct Numeric;

impl Rule for Numeric {
    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        Ok(super::matches_number(field, pattern))
    }
}

fn pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"^[-+]?[0-9]+(?:\.[0-9]+)?$").expect("numeric regex must compile")
    })
}
