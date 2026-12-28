use crate::{Field, Rule};

#[derive(Debug)]
pub(crate) struct Duration;

impl Rule for Duration {
    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        Ok(field.value().string().is_some_and(|text| valid(&text)))
    }
}

const SECOND: u64 = 1_000_000_000;

fn unit(text: &str) -> Option<(u64, &str)> {
    [
        ("ns", 1),
        ("us", 1_000),
        ("µs", 1_000),
        ("μs", 1_000),
        ("ms", 1_000_000),
        ("s", SECOND),
        ("m", 60 * SECOND),
        ("h", 3600 * SECOND),
    ]
    .into_iter()
    .find_map(|(name, scale)| Some((scale, text.strip_prefix(name)?)))
}

fn digits(text: &str) -> (&str, &str) {
    let tail = text.trim_start_matches(|c: char| c.is_ascii_digit());
    text.split_at(text.len() - tail.len())
}

// Multiply the decimal fraction by the unit from right to left. Each
// discarded decimal place must be zero for the result to be exact in ns.
// The carry stays below one unit, regardless of the number of digits.
fn fraction(digits: &str, scale: u64) -> Option<u64> {
    let mut carry = 0;
    for digit in digits.bytes().rev() {
        let product = u64::from(digit - b'0') * scale + carry;
        if !product.is_multiple_of(10) {
            return None;
        }
        carry = product / 10;
    }
    Some(carry)
}

fn component(text: &str) -> Option<(u64, &str)> {
    let (whole, rest) = digits(text);
    let (decimal, suffix) = if let Some(rest) = rest.strip_prefix('.') {
        let (decimal, suffix) = digits(rest);
        if decimal.is_empty() {
            return None;
        }
        (decimal, suffix)
    } else {
        if whole.is_empty() {
            return None;
        }
        ("", rest)
    };
    let (scale, rest) = unit(suffix)?;
    let integer = if whole.is_empty() {
        0
    } else {
        whole.parse::<u64>().ok()?
    };
    let nanos = integer
        .checked_mul(scale)?
        .checked_add(fraction(decimal, scale)?)?;
    Some((nanos, rest))
}

fn valid(text: &str) -> bool {
    let negative = text.starts_with('-');
    let mut text = text.strip_prefix(['-', '+']).unwrap_or(text);
    if text.is_empty() {
        return false;
    }
    if text == "0" {
        return true;
    }
    // A signed nanosecond count has one additional negative magnitude.
    let mut remaining = i64::MAX as u64 + u64::from(negative);
    while !text.is_empty() {
        let Some((nanos, rest)) = component(text) else {
            return false;
        };
        let Some(next) = remaining.checked_sub(nanos) else {
            return false;
        };
        remaining = next;
        text = rest;
    }
    true
}
