use crate::{Field, Rule};

#[derive(Debug)]
pub(crate) struct Hostname;

impl Rule for Hostname {
    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        Ok(field
            .value()
            .string()
            .is_some_and(|value| valid_rfc952(value.as_ref())))
    }
}

#[derive(Debug)]
pub(crate) struct Fqdn;

impl Rule for Fqdn {
    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        Ok(field
            .value()
            .string()
            .is_some_and(|value| valid_fqdn(value.as_ref())))
    }
}

fn valid_rfc952(value: &str) -> bool {
    value
        .bytes()
        .next()
        .is_some_and(|byte| byte.is_ascii_alphabetic())
        && valid_hostname(value)
}

pub(super) fn valid_rfc1123(value: &str) -> bool {
    valid_hostname(value)
}

fn valid_hostname(value: &str) -> bool {
    if value.is_empty() || value.starts_with('.') || value.ends_with('.') {
        return false;
    }

    value.split('.').all(is_label)
}

fn valid_fqdn(value: &str) -> bool {
    let value = value.strip_suffix('.').unwrap_or(value);
    let Some((_, tld)) = value.rsplit_once('.') else {
        return false;
    };
    tld.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) && valid_hostname(value)
}

fn is_label(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 63
        && !value.starts_with('-')
        && !value.ends_with('-')
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}
