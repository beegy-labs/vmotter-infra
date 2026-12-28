pub(crate) mod accounts;
pub(crate) mod auth;
pub(crate) mod device_keys;
pub(crate) mod ssh;

pub(crate) fn valid_slug(value: &str) -> bool {
    (1..=63).contains(&value.len())
        && value.as_bytes()[0].is_ascii_lowercase()
        && value.as_bytes().last().is_some_and(u8::is_ascii_alphanumeric)
        && value.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}
