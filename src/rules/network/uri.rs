use crate::{Field, Rule};

#[derive(Debug)]
pub(crate) struct Uri;

impl Rule for Uri {
    async fn check(&self, field: &Field<'_>) -> Result<bool, crate::Error> {
        Ok(field
            .value()
            .string()
            .is_some_and(|value| valid(value.as_ref())))
    }
}

fn valid(value: &str) -> bool {
    if value.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let value = value.split_once('#').map_or(value, |(value, _)| value);
    if value.is_empty() {
        return false;
    }

    if value.starts_with('/') {
        return value.parse::<http::Uri>().is_ok();
    }

    url::Url::parse(value).is_ok()
}
