use std::{sync::OnceLock, time::Duration};

use super::Cancellation;

#[derive(Default)]
pub(super) struct Http(OnceLock<Result<Driver, String>>);

impl Http {
    pub(super) fn read(&self, url: &str, cancellation: &Cancellation) -> Result<Vec<u8>, String> {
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

    async fn read(&self, url: &str) -> Result<Vec<u8>, String> {
        let mut response = self
            .client
            .get(url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| error.to_string())?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
            bytes
                .try_reserve(chunk.len())
                .map_err(|error| error.to_string())?;
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }
}
