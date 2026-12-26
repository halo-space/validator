use crate::{Field, Rule};

#[derive(Debug)]
pub(crate) struct DataUri;

impl Rule for DataUri {
    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        Ok(field.value().string().is_some_and(|value| valid(&value)))
    }
}

fn valid(value: &str) -> bool {
    let Some((header, payload)) = value.strip_prefix("data:").and_then(|s| s.split_once(','))
    else {
        return false;
    };
    let Some((media, encoding)) = header.rsplit_once(';') else {
        return false;
    };
    if !encoding.eq_ignore_ascii_case("base64") {
        return false;
    }

    // The media type may be omitted, including before a charset parameter.
    let mut parts = media.split(';');
    let mime = parts.next().unwrap_or_default();
    if !mime.is_empty()
        && !mime
            .split_once('/')
            .is_some_and(|(kind, subtype)| media_name(kind) && media_name(subtype))
    {
        return false;
    }
    parts.all(|part| {
        part.split_once('=')
            .is_some_and(|(name, value)| token(name) && parameter(value))
    }) && super::base64::valid(payload)
}

fn media_name(text: &str) -> bool {
    text.as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphanumeric)
        && token(text)
}

fn token(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(token_byte)
}

fn token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'!' | b'$' | b'&' | b'\'' | b'*' | b'+' | b'-' | b'.' | b'_' | b'~'
        )
}

// Delimiters and spaces in a parameter value must be percent-encoded.
fn parameter(text: &str) -> bool {
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            if !(0..2).all(|_| bytes.next().is_some_and(|digit| digit.is_ascii_hexdigit())) {
                return false;
            }
        } else if !token_byte(b) {
            return false;
        }
    }
    !text.is_empty()
}
