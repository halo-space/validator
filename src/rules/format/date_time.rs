use crate::{Field, Rule};

#[derive(Debug)]
pub(crate) struct DateTime;

impl Rule for DateTime {
    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        Ok(field
            .value()
            .string()
            .is_some_and(|value| valid(value.as_ref())))
    }
}

fn valid(value: &str) -> bool {
    let Some((date, time)) = value.split_once('T') else {
        return false;
    };
    let Some(date) = parse_date(date) else {
        return false;
    };
    let Some((clock, offset)) = split_offset(time) else {
        return false;
    };
    let main = match clock.split_once('.') {
        Some((main, fraction))
            if !fraction.is_empty() && fraction.bytes().all(|b| b.is_ascii_digit()) =>
        {
            main
        }
        Some(_) => return false,
        None => clock,
    };
    let Some((hm, seconds)) = main.rsplit_once(':') else {
        return false;
    };
    let Some(local) = minutes(hm) else {
        return false;
    };
    match component(seconds) {
        Some(0..=59) => true,
        Some(60) => leap_second(date, local - offset),
        _ => false,
    }
}

fn component(value: &str) -> Option<u8> {
    let &[a @ b'0'..=b'9', b @ b'0'..=b'9'] = value.as_bytes() else {
        return None;
    };
    Some((a - b'0') * 10 + (b - b'0'))
}

fn parse_date(date: &str) -> Option<(u16, u8, u8)> {
    let (year, rest) = date.split_once('-')?;
    let (month, day) = rest.split_once('-')?;
    if year.len() != 4 || !year.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let year = year.parse().ok()?;
    let month = component(month)?;
    let day = component(day)?;
    (year > 0 && (1..=days_in_month(year, month)).contains(&day)).then_some((year, month, day))
}

fn minutes(value: &str) -> Option<i16> {
    let (hour, minute) = value.split_once(':')?;
    let hour = component(hour)?;
    let minute = component(minute)?;
    (hour <= 23 && minute <= 59).then_some(i16::from(hour) * 60 + i16::from(minute))
}

fn split_offset(value: &str) -> Option<(&str, i16)> {
    if let Some(clock) = value.strip_suffix('Z') {
        return Some((clock, 0));
    }
    let (clock, suffix) = value.split_at(value.rfind(['+', '-'])?);
    let offset = minutes(&suffix[1..])?;
    Some((
        clock,
        if suffix.starts_with('-') {
            -offset
        } else {
            offset
        },
    ))
}

// The UTC minute is relative to the local date. With offsets below 24 hours,
// 23:59 UTC can only be on that date or the preceding day.
fn leap_second((year, month, day): (u16, u8, u8), utc: i16) -> bool {
    let (year, month) = match (utc, month, day) {
        (1439, 6, 30) | (1439, 12, 31) => (year, month),
        (-1, 7, 1) => (year, 6),
        (-1, 1, 1) => (year - 1, 12),
        _ => return false,
    };
    // Positive UTC insertions through IERS Bulletin C 72. Update on announcement.
    // https://hpiers.obspm.fr/iers/bul/bulc/Leap_Second.dat
    matches!(
        (year, month),
        (
            1972 | 1981 | 1982 | 1983 | 1985 | 1992 | 1993 | 1994 | 1997 | 2012 | 2015,
            6
        ) | (
            1972..=1979 | 1987 | 1989 | 1990 | 1995 | 1998 | 2005 | 2008 | 2016,
            12
        )
    )
}

fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

fn leap_year(year: u16) -> bool {
    year.is_multiple_of(4) && !year.is_multiple_of(100) || year.is_multiple_of(400)
}
