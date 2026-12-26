use crate::{Field, Rule};

#[derive(Debug)]
pub(crate) struct Cron;

impl Rule for Cron {
    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        Ok(field.value().string().is_some_and(|s| valid(&s)))
    }
}

#[derive(Clone, Copy)]
enum Unit {
    Second,
    Minute,
    Hour,
    Day,
    Month,
    Weekday,
    Year,
}

fn valid(text: &str) -> bool {
    use Unit::*;
    const FIELDS: [Unit; 7] = [Second, Minute, Hour, Day, Month, Weekday, Year];
    if let Some(name) = text.strip_prefix('@') {
        return matches!(
            name,
            "annually" | "yearly" | "monthly" | "weekly" | "daily" | "hourly" | "reboot"
        ) || name.strip_prefix("every ").is_some_and(duration);
    }
    if text.starts_with(' ') || text.ends_with(' ') {
        return false;
    }
    let fields = text.split(' ').filter(|s| !s.is_empty());
    let units = match fields.clone().count() {
        5 => &FIELDS[1..6],
        6 => &FIELDS[..6],
        7 => &FIELDS[..],
        _ => return false,
    };
    fields.zip(units).all(|(field, unit)| unit.accepts(field))
}

fn duration(mut text: &str) -> bool {
    // A zero component is allowed in a positive duration such as 1h0m.
    if !text.bytes().any(|b| matches!(b, b'1'..=b'9')) {
        return false;
    }
    while !text.is_empty() {
        let suffix = text.trim_start_matches(|c: char| c.is_ascii_digit());
        if suffix.len() == text.len() {
            return false;
        }
        let Some(rest) = ["ns", "us", "µs", "ms", "s", "m", "h"]
            .iter()
            .find_map(|unit| suffix.strip_prefix(unit))
        else {
            return false;
        };
        text = rest;
    }
    true
}

impl Unit {
    fn accepts(self, field: &str) -> bool {
        match self {
            Self::Day | Self::Weekday if field == "?" => true,
            Self::Day if matches!(field, "L" | "LW") => true,
            Self::Day if field.starts_with("L-") => number(&field[2..], 1, 30).is_some(),
            Self::Day if field.ends_with('W') => self.value(&field[..field.len() - 1]).is_some(),
            Self::Weekday if field.ends_with('L') => {
                field == "L" || self.value(&field[..field.len() - 1]).is_some()
            }
            Self::Weekday if field.contains('#') => field
                .split_once('#')
                .is_some_and(|(day, nth)| self.value(day).is_some() && number(nth, 1, 5).is_some()),
            _ => field.split(',').all(|part| self.part(part)),
        }
    }

    fn part(self, part: &str) -> bool {
        let base = match part.split_once('/') {
            Some((base, step)) if number(step, 1, self.bounds().1).is_some() => base,
            Some(_) => return false,
            None => part,
        };
        if base == "*" {
            return true;
        }
        if let Some((start, end)) = base.split_once('-') {
            // Sunday may bound either side of a week (SUN-SAT or MON-SUN).
            let first = if matches!(self, Self::Weekday) && start.eq_ignore_ascii_case("SUN") {
                Some(0)
            } else {
                self.value(start)
            };
            return matches!((first, self.value(end)), (Some(a), Some(b)) if a <= b);
        }
        self.value(base).is_some()
    }

    fn bounds(self) -> (u16, u16) {
        match self {
            Self::Second | Self::Minute => (0, 59),
            Self::Hour => (0, 23),
            Self::Day => (1, 31),
            Self::Month => (1, 12),
            Self::Weekday => (0, 7),
            Self::Year => (1970, 9999),
        }
    }

    fn value(self, text: &str) -> Option<u16> {
        let (min, max) = self.bounds();
        if text.as_bytes().first().is_some_and(u8::is_ascii_digit) {
            return number(text, min, max);
        }
        let names: &[&str] = match self {
            Self::Month => &[
                "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
            ],
            Self::Weekday => &["MON", "TUE", "WED", "THU", "FRI", "SAT", "SUN"],
            _ => return None,
        };
        names
            .iter()
            .position(|name| name.eq_ignore_ascii_case(text))
            .map(|i| i as u16 + 1)
    }
}

fn number(text: &str, min: u16, max: u16) -> Option<u16> {
    if !text.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        return None;
    }
    text.parse().ok().filter(|n| (min..=max).contains(n))
}
