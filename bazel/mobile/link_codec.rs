//! Shared by the generated app_links crates. Check the original URL before any
//! normalization can collapse dot segments or erase a port or userinfo.
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use std::collections::BTreeMap;

const ESCAPE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

pub struct Parts<'a> {
    pub origin: &'a str,
    pub path: Vec<String>,
    pub query: BTreeMap<String, String>,
}

fn valid_segment(value: &str) -> bool {
    !matches!(value, "" | "." | "..")
        && !value.contains(['/', '\\'])
        && !value.chars().any(char::is_control)
}

fn decode(value: &str) -> Option<String> {
    for (index, _) in value.match_indices('%') {
        let digits = value.as_bytes().get(index + 1..index + 3)?;
        if !digits.iter().all(u8::is_ascii_hexdigit) {
            return None;
        }
    }
    let text = percent_decode_str(value).decode_utf8().ok()?;
    (!text.chars().any(char::is_control)).then(|| text.into_owned())
}

fn query_text(value: &str) -> Option<String> {
    decode(&value.replace('+', " "))
}

pub fn split(input: &str) -> Option<Parts<'_>> {
    if input.contains(['#', '\\']) || input.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let (base, search) = input.split_once('?').unwrap_or((input, ""));
    let (_, rest) = base.split_once("://")?;
    let mut segments = rest.split('/');
    let host = segments.next()?;
    // The generated matcher requires an exact, declared scheme and host.
    let origin = &base[..base.len() - rest.len() + host.len()];
    // Browsers spell the root path of an HTTPS origin with a trailing slash.
    let path = if input.starts_with("https://") && base.strip_prefix(origin) == Some("/") {
        Vec::new()
    } else {
        segments
            .map(|segment| {
                let value = decode(segment)?;
                valid_segment(&value).then_some(value)
            })
            .collect::<Option<Vec<_>>>()?
    };
    let mut query = BTreeMap::new();
    if !search.is_empty() {
        for field in search.split('&') {
            let (name, value) = field.split_once('=').unwrap_or((field, ""));
            let key = query_text(name)?;
            if key.is_empty() || query.insert(key, query_text(value)?).is_some() {
                return None;
            }
        }
    }
    Some(Parts {
        origin,
        path,
        query,
    })
}

pub fn build(origin: &str, segments: &[&str], query: &[(&str, &str)]) -> Option<String> {
    let mut result = origin.to_owned();
    if segments.is_empty() && origin.starts_with("https://") {
        result.push('/');
    }
    for &segment in segments {
        if !valid_segment(segment) {
            return None;
        }
        result.push('/');
        result.extend(utf8_percent_encode(segment, ESCAPE));
    }
    let mut keys = std::collections::BTreeSet::new();
    for (index, &(name, value)) in query.iter().enumerate() {
        if name.is_empty()
            || name.chars().chain(value.chars()).any(char::is_control)
            || !keys.insert(name)
        {
            return None;
        }
        result.push(if index == 0 { '?' } else { '&' });
        result.extend(utf8_percent_encode(name, ESCAPE));
        result.push('=');
        result.extend(utf8_percent_encode(value, ESCAPE));
    }
    Some(result)
}
