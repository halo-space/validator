use std::collections::HashSet;
use std::sync::Arc;

use super::{Param, Params, Parsed};

// One bit per ASCII scalar. Allocate a table only for distinct non-ASCII
// scalars, never for the UTF-8 bytes of the input being validated.
#[derive(Default)]
pub(super) struct Set {
    ascii: u128,
    other: HashSet<char>,
}

impl Set {
    fn new(chars: &str) -> Self {
        let mut set = Self::default();
        for ch in chars.chars() {
            if ch.is_ascii() {
                set.ascii |= 1 << (ch as u32);
            } else {
                set.other.insert(ch);
            }
        }
        set
    }

    fn intersects(&self, text: &str) -> bool {
        if self.other.is_empty() {
            // All bytes of a non-ASCII scalar have their high bit set.
            return text
                .bytes()
                .any(|b| b.is_ascii() && self.ascii & (1 << b) != 0);
        }
        if self.ascii == 0 && text.is_ascii() {
            return false;
        }
        text.chars().any(|ch| {
            if ch.is_ascii() {
                self.ascii & (1 << (ch as u32)) != 0
            } else {
                self.other.contains(&ch)
            }
        })
    }
}

impl Params {
    pub(crate) fn contains_any(&self, name: &str, text: &str) -> Option<bool> {
        let bound = self.values().get(name)?;
        let Param::Text(chars) = &bound.value else {
            return None;
        };
        if text.is_empty() || chars.is_empty() {
            return Some(false);
        }
        if chars.len() <= 4 {
            let mut it = chars.chars();
            let first = it.next()?;
            if it.as_str().is_empty() {
                return Some(text.contains(first));
            }
        }
        // Small pairs never need an index. For short, one-off lookups in
        // a large set, defer building it until a second check. A long input
        // does at most one direct character lookup before indexing.
        if text.len() <= 16 && chars.len() <= 16 {
            return Some(text.chars().any(|ch| chars.contains(ch)));
        }
        let first_use = bound.parsed.get().is_none();
        let parsed = bound
            .parsed
            .get_or_init(|| Arc::new(Parsed::Characters(Default::default())));
        let Parsed::Characters(index) = parsed.as_ref() else {
            unreachable!("character candidates have their own bound parameter")
        };
        if first_use {
            if text.len() <= 16 {
                return Some(text.chars().any(|ch| chars.contains(ch)));
            }
            if chars.contains(text.chars().next()?) {
                return Some(true);
            }
        }
        Some(index.get_or_init(|| Set::new(chars)).intersects(text))
    }
}
