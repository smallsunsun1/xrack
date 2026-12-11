use std::{sync::OnceLock, time::Duration};

use reqwest::{
    Url,
    header::{AGE, CACHE_CONTROL, HeaderMap, VARY},
};
use web_time::Instant;

use super::{Cancellation, ImageReuse};

#[derive(Default)]
pub(super) struct Http(OnceLock<Result<Driver, String>>);

impl Http {
    pub(super) fn read(
        &self,
        url: &str,
        cancellation: &Cancellation,
    ) -> Result<(Vec<u8>, ImageReuse), String> {
        let driver = self
            .0
            .get_or_init(Driver::new)
            .as_ref()
            .map_err(Clone::clone)?;
        driver.runtime.block_on(cancellation.run(driver.read(url)))
    }
}

struct Driver {
    client: reqwest::Client,
    runtime: tokio::runtime::Runtime,
}

impl Driver {
    fn new() -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|error| error.to_string())?;
        // Keep I/O running between image jobs so a dropped response can close
        // its connection even when all Canvas workers are idle.
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("xrack-canvas-http")
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        Ok(Self { client, runtime })
    }

    async fn read(&self, url: &str) -> Result<(Vec<u8>, ImageReuse), String> {
        let url = Url::parse(url).map_err(|error| error.to_string())?;
        let start = Instant::now();
        let mut response = self
            .client
            .get(url.clone())
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| error.to_string())?;
        let reuse = if response.url() == &url {
            freshness(response.headers())
                .and_then(|duration| start.checked_add(duration))
                .map_or(ImageReuse::Never, ImageReuse::Until)
        } else {
            ImageReuse::Never
        };
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
            bytes
                .try_reserve(chunk.len())
                .map_err(|error| error.to_string())?;
            bytes.extend_from_slice(&chunk);
        }
        Ok((bytes, reuse))
    }
}

// Honor explicit freshness. A response that needs validation is fetched again
// because the loader does not store a response body and its HTTP validators.
fn freshness(headers: &HeaderMap) -> Option<Duration> {
    for vary in headers.get_all(VARY) {
        if vary
            .to_str()
            .ok()?
            .split(',')
            .any(|field| field.trim() == "*")
        {
            return None;
        }
    }
    let mut max_age = None;
    for cache_control in headers.get_all(CACHE_CONTROL) {
        for directive in cache_control.to_str().ok()?.split(',') {
            let (name, value) = directive.split_once('=').unwrap_or((directive, ""));
            let name = name.trim();
            if name.eq_ignore_ascii_case("no-store") || name.eq_ignore_ascii_case("no-cache") {
                return None;
            }
            if name.eq_ignore_ascii_case("max-age") {
                if max_age.is_some() {
                    return None;
                }
                let value = value.trim();
                let value = match value.strip_prefix('"') {
                    Some(quoted) => quoted.strip_suffix('"')?,
                    None => value,
                };
                max_age = Some(delta_seconds(value)?);
            } else if directive.contains('"') {
                // A quoted extension may contain commas. Decline retention
                // instead of treating those commas as directive boundaries.
                return None;
            }
        }
    }
    let mut ages = headers.get_all(AGE).iter();
    let age = match ages.next() {
        Some(value) => delta_seconds(value.to_str().ok()?.trim())?,
        None => 0,
    };
    if ages.next().is_some() {
        return None;
    }
    let remaining = max_age?.checked_sub(age)?;
    (remaining != 0).then(|| Duration::from_secs(remaining))
}

fn delta_seconds(value: &str) -> Option<u64> {
    value
        .bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| value.parse().ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    #[test]
    fn response_reuse_requires_positive_explicit_freshness() {
        let mut headers = HeaderMap::new();
        assert_eq!(freshness(&headers), None);
        headers.insert(
            CACHE_CONTROL,
            HeaderValue::from_static("public, Max-Age=60"),
        );
        headers.insert(AGE, HeaderValue::from_static("15"));
        assert_eq!(freshness(&headers), Some(Duration::from_secs(45)));
        headers.insert(AGE, HeaderValue::from_static("60"));
        assert_eq!(freshness(&headers), None);
    }

    #[test]
    fn revalidation_and_unmatchable_variants_prevent_reuse() {
        for directive in ["no-store", "no-cache", "max-age=180", "max-age=abc"] {
            let mut headers = HeaderMap::new();
            headers.append(CACHE_CONTROL, HeaderValue::from_static("max-age=60"));
            headers.append(CACHE_CONTROL, HeaderValue::from_static(directive));
            assert_eq!(freshness(&headers), None, "{directive}");
        }
        let mut headers = HeaderMap::new();
        headers.append(CACHE_CONTROL, HeaderValue::from_static("max-age=60"));
        headers.insert(VARY, HeaderValue::from_static("*"));
        assert_eq!(freshness(&headers), None);
    }
}
