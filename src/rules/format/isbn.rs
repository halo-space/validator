use crate::{Field, Rule};

#[derive(Debug)]
pub(crate) struct Isbn;

#[derive(Debug)]
pub(crate) struct Isbn10;

#[derive(Debug)]
pub(crate) struct Isbn13;

#[derive(Debug)]
pub(crate) struct Issn;

impl Rule for Isbn {
    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        Ok(field
            .value()
            .string()
            .is_some_and(|value| valid_isbn(value.as_ref(), None)))
    }
}

impl Rule for Isbn10 {
    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        Ok(field
            .value()
            .string()
            .is_some_and(|value| valid_isbn(value.as_ref(), Some(10))))
    }
}

impl Rule for Isbn13 {
    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        Ok(field
            .value()
            .string()
            .is_some_and(|value| valid_isbn(value.as_ref(), Some(13))))
    }
}

impl Rule for Issn {
    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        Ok(field
            .value()
            .string()
            .is_some_and(|value| valid_issn(value.as_ref())))
    }
}

fn valid_isbn(value: &str, width: Option<usize>) -> bool {
    // At most 13 digits and four separators. Never copy unbounded input.
    if !(10..=17).contains(&value.len()) {
        return false;
    }
    let mut digits = [0; 13];
    let mut count = 0;
    for byte in value.bytes() {
        if matches!(byte, b' ' | b'-') {
            continue;
        }
        let Some(slot) = digits.get_mut(count) else {
            return false;
        };
        *slot = byte;
        count += 1;
    }
    if width.is_some_and(|n| n != count) {
        return false;
    }
    match count {
        10 if value.len() <= 13 => valid_isbn10(&digits[..10]),
        13 => valid_isbn13(&digits),
        _ => false,
    }
}

fn valid_isbn10(bytes: &[u8]) -> bool {
    if !bytes[..9].iter().all(u8::is_ascii_digit) {
        return false;
    }
    if !bytes[9].is_ascii_digit() && bytes[9] != b'X' {
        return false;
    }

    let mut checksum = 0_u32;
    for (index, byte) in bytes[..9].iter().enumerate() {
        checksum += (index as u32 + 1) * u32::from(byte - b'0');
    }

    checksum += 10
        * if bytes[9] == b'X' {
            10
        } else {
            u32::from(bytes[9] - b'0')
        };

    checksum.is_multiple_of(11)
}

fn valid_isbn13(bytes: &[u8; 13]) -> bool {
    if !bytes.iter().all(u8::is_ascii_digit)
        || !(bytes.starts_with(b"978") || bytes.starts_with(b"979"))
    {
        return false;
    }

    let checksum = bytes[..12]
        .iter()
        .enumerate()
        .map(|(index, byte)| {
            let digit = u32::from(byte - b'0');
            if index % 2 == 0 { digit } else { digit * 3 }
        })
        .sum::<u32>();
    let check_digit = (10 - (checksum % 10)) % 10;

    u32::from(bytes[12] - b'0') == check_digit
}

fn valid_issn(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 9
        || bytes[4] != b'-'
        || !bytes[..4].iter().all(u8::is_ascii_digit)
        || !bytes[5..8].iter().all(u8::is_ascii_digit)
        || (!bytes[8].is_ascii_digit() && bytes[8] != b'X')
    {
        return false;
    }

    let checksum = bytes[..4]
        .iter()
        .chain(&bytes[5..8])
        .enumerate()
        .map(|(index, byte)| (8 - index as u32) * u32::from(byte - b'0'))
        .sum::<u32>()
        + if bytes[8] == b'X' {
            10
        } else {
            u32::from(bytes[8] - b'0')
        };

    checksum.is_multiple_of(11)
}
