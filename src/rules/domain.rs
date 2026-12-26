// A DNS wire name includes one length byte per label and a root byte.
// The caller removes a terminal root dot only where the rule permits it.
pub(super) fn valid(name: &str) -> bool {
    name.len() <= 253 && name.split('.').all(is_label)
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
