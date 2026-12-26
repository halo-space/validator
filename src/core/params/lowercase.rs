use std::collections::HashSet;
use std::sync::Arc;

use super::{Param, Params, Parsed};

const SMALL: usize = 8;

pub(super) enum Lowercase {
    Small(Vec<String>),
    Index(HashSet<String>),
}

impl Params {
    pub(crate) fn eq_ignore_case(&self, name: &str, value: &str) -> Option<bool> {
        let bound = self.values().get(name)?;
        let Param::Text(expected) = &bound.value else {
            return None;
        };
        let ascii = value.is_ascii();
        if ascii && expected.is_ascii() {
            return Some(value.eq_ignore_ascii_case(expected));
        }

        // Preserve whole-string lowercase mappings (e.g. final sigma).
        // Only the fixed parameter belongs to the plan, never caller data.
        let parsed = bound
            .parsed
            .get_or_init(|| Arc::new(Parsed::Lowercase(expected.to_lowercase())));
        let Parsed::Lowercase(lower) = parsed.as_ref() else {
            unreachable!("case comparisons have their own bound parameter")
        };
        Some(if ascii {
            value.eq_ignore_ascii_case(lower)
        } else {
            value.to_lowercase() == *lower
        })
    }

    pub(crate) fn contains_ignore_case(&self, name: &str, value: &str) -> Option<bool> {
        let bound = self.values().get(name)?;
        let Param::List(values) = &bound.value else {
            return None;
        };

        // A first-item hit should not build an entire index for a one-off check.
        // ASCII lists of a few elements need no auxiliary storage at all.
        let (first, rest) = values.split_first()?;
        if value.is_ascii() && first.is_ascii() {
            if first.eq_ignore_ascii_case(value) {
                return Some(true);
            }
            let small = values.len() <= SMALL;
            if small || bound.parsed.get().is_none() {
                // The first scan of a long list marks it as used. A one-off
                // check can then finish without building a table of strings.
                if !small {
                    bound.list_cache();
                }
                if let Some(found) = scan(rest, value) {
                    return Some(found);
                }
            }
        }

        // Use whole-string Unicode conversion for both sides, including
        // context-sensitive mappings. Keep original spelling in Param::List.
        let normalized = bound.list_cache().lowercase.get_or_init(|| {
            let keys = values.iter().map(|s| s.to_lowercase());
            if values.len() <= SMALL {
                Lowercase::Small(keys.collect())
            } else {
                Lowercase::Index(keys.collect())
            }
        });
        let lower;
        let key = if value
            .bytes()
            .all(|b| b.is_ascii() && !b.is_ascii_uppercase())
        {
            value
        } else {
            lower = value.to_lowercase();
            &lower
        };
        Some(match normalized {
            Lowercase::Small(keys) => keys.iter().any(|s| s == key),
            Lowercase::Index(keys) => keys.contains(key),
        })
    }
}

// A non-ASCII spelling (e.g. the Kelvin sign) may lowercase to ASCII.
// Fall back to Unicode comparison before declaring a miss.
fn scan(values: &[String], value: &str) -> Option<bool> {
    for candidate in values {
        if !candidate.is_ascii() {
            return None;
        }
        if candidate.eq_ignore_ascii_case(value) {
            return Some(true);
        }
    }
    Some(false)
}
