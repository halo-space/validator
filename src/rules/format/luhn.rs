use crate::{Field, Rule};

#[derive(Debug)]
pub(crate) struct CreditCard;

#[derive(Debug)]
pub(crate) struct LuhnChecksum;

impl Rule for CreditCard {
    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        Ok(field
            .value()
            .string()
            .is_some_and(|value| valid_credit_card(value.as_ref())))
    }
}

impl Rule for LuhnChecksum {
    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        if let Some(value) = field.value().string() {
            return Ok(valid_luhn(value.as_bytes()));
        }
        let number = match field.value().int() {
            Some(n) => u128::try_from(n).ok(),
            None => field.value().uint(),
        };
        Ok(number.is_some_and(valid_number))
    }
}

fn valid_credit_card(value: &str) -> bool {
    let mut digits = [0; 19];
    let mut len = 0;
    for part in value.split(' ') {
        if part.len() < 3 || part.len() > digits.len() - len {
            return false;
        }
        digits[len..len + part.len()].copy_from_slice(part.as_bytes());
        len += part.len();
    }
    len >= 12 && valid_luhn(&digits[..len])
}

fn valid_number(mut number: u128) -> bool {
    if number < 10 {
        return false;
    }
    // u128 has at most 39 decimal digits.
    let mut digits = [0; 39];
    let mut start = digits.len();
    while number != 0 {
        start -= 1;
        digits[start] = b'0' + (number % 10) as u8;
        number /= 10;
    }
    valid_luhn(&digits[start..])
}

fn valid_luhn(digits: &[u8]) -> bool {
    if digits.len() < 2 || !digits.iter().all(u8::is_ascii_digit) {
        return false;
    }

    let size = digits.len();
    let mut sum = 0_u64;

    for (index, byte) in digits.iter().enumerate() {
        let value = u64::from(byte - b'0');
        if (size.is_multiple_of(2) && index.is_multiple_of(2))
            || (!size.is_multiple_of(2) && !index.is_multiple_of(2))
        {
            let doubled = value * 2;
            sum += if doubled >= 10 {
                1 + (doubled % 10)
            } else {
                doubled
            };
        } else {
            sum += value;
        }
    }

    sum.is_multiple_of(10)
}
