use crate::{Field, Rule};

#[derive(Debug)]
pub(crate) struct Ulid;

impl Rule for Ulid {
    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        Ok(field
            .value()
            .string()
            .is_some_and(|value| valid(value.as_ref())))
    }
}

fn valid(value: &str) -> bool {
    // The leading Base32 digit has only three bits in a 128-bit ULID.
    value.len() == 26
        && matches!(value.as_bytes()[0], b'0'..=b'7')
        && value.bytes().skip(1).all(valid_byte)
}

fn valid_byte(byte: u8) -> bool {
    let byte = byte.to_ascii_uppercase();

    byte.is_ascii_digit()
        || matches!(
            byte,
            b'A'..=b'H' | b'J'..=b'K' | b'M'..=b'N' | b'P'..=b'T' | b'V'..=b'Z'
        )
}
