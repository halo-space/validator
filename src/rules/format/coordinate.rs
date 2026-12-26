use std::sync::OnceLock;

use regex::Regex;

use crate::{Field, Rule};

#[derive(Debug)]
pub(crate) struct Latitude;

#[derive(Debug)]
pub(crate) struct Longitude;

impl Rule for Latitude {
    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        Ok(valid(field, 90, latitude))
    }
}

fn latitude() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"^[-+]?([1-8]?[0-9](\.[0-9]+)?|90(\.0+)?)$")
            .expect("latitude regex must compile")
    })
}

impl Rule for Longitude {
    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        Ok(valid(field, 180, longitude))
    }
}

fn longitude() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"^[-+]?(180(\.0+)?|((1[0-7][0-9])|([1-9]?[0-9]))(\.[0-9]+)?)$")
            .expect("longitude regex must compile")
    })
}

// Preserve the textual grammar but compare numeric inputs directly.
fn valid(field: &Field<'_>, limit: u16, pattern: fn() -> &'static Regex) -> bool {
    let value = field.value();
    if let Some(text) = value.string() {
        return pattern().is_match(&text);
    }
    if let Some(n) = value.int() {
        return n.unsigned_abs() <= u128::from(limit);
    }
    if let Some(n) = value.uint() {
        return n <= u128::from(limit);
    }
    value.float().is_some_and(|n| n.abs() <= f64::from(limit))
}
