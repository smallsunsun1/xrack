//! Asynchronous services for a browser window or a dedicated worker.
//! Drop an unfinished request or timer to cancel it. Network failures,
//! permission failures and quota errors are returned to the caller.
use js_sys::{Promise, Uint8Array};
use std::time::Duration;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{AbortController, AbortSignal};

pub use wasm_bindgen_futures::spawn_local;

#[wasm_bindgen(module = "/src/web/services.js")]
extern "C" {
    #[wasm_bindgen(catch)]
    fn timer(ms: u32, signal: &AbortSignal) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn request(
        url: &str,
        data: Option<Uint8Array>,
        media_type: &str,
        limit: usize,
        signal: &AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch, js_name = pickFile)]
    fn pick_file(accept: &str, signal: &AbortSignal) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn download(name: &str, media_type: &str, data: &[u8]) -> Result<(), JsValue>;
    #[wasm_bindgen(catch)]
    fn local(key: &str, value: Option<&str>, remove: bool) -> Result<Option<String>, JsValue>;
    #[wasm_bindgen(catch)]
    fn stored(
        database: &str,
        key: &str,
        value: Option<Uint8Array>,
        remove: bool,
    ) -> Result<Promise, JsValue>;
}

/// A cancellation handle with the lifetime of the Rust future.
struct Pending(AbortController);
impl Drop for Pending {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn pending(
    start: impl FnOnce(&AbortSignal) -> Result<Promise, JsValue>,
) -> Result<JsValue, JsValue> {
    let guard = Pending(AbortController::new()?);
    let promise = start(&guard.0.signal())?;
    JsFuture::from(promise).await
}

/// Yield to the browser. Delay is rounded up to milliseconds.
pub async fn sleep(delay: Duration) -> Result<(), JsValue> {
    let ms = delay.as_nanos().div_ceil(1_000_000);
    if ms > i32::MAX as u128 {
        return Err("browser timer exceeds the signed millisecond limit".into());
    }
    pending(|signal| timer(ms as u32, signal)).await?;
    Ok(())
}

/// GET a URL relative to the page or worker. Only successful responses are read.
pub async fn fetch(url: &str, max_bytes: usize) -> Result<Vec<u8>, JsValue> {
    let bytes = pending(|signal| request(url, None, "", max_bytes, signal)).await?;
    Ok(bytes.dyn_into::<Uint8Array>()?.to_vec())
}

/// POST a buffer. A copy keeps the request independent of subsequent Wasm memory growth.
pub async fn post(
    url: &str,
    content_type: &str,
    payload: &[u8],
    max_bytes: usize,
) -> Result<Vec<u8>, JsValue> {
    let bytes =
        pending(|signal| request(url, Some(payload.into()), content_type, max_bytes, signal))
            .await?;
    Ok(bytes.dyn_into::<Uint8Array>()?.to_vec())
}

pub struct File {
    pub name: String,
    pub media_type: String,
    pub bytes: Vec<u8>,
}

/// Ask the user to choose a file from a click handler. Cancellation returns None.
pub async fn open_file(accept: &str, max_bytes: usize) -> Result<Option<File>, JsValue> {
    let result = pending(|signal| pick_file(accept, signal)).await?;
    if result.is_null() {
        return Ok(None);
    }
    let file = result.dyn_into::<web_sys::File>()?;
    if file.size() > max_bytes as f64 {
        return Err("file exceeds the requested byte limit".into());
    }
    let data = JsFuture::from(file.array_buffer()).await?;
    Ok(Some(File {
        name: file.name(),
        media_type: file.type_(),
        bytes: Uint8Array::new(&data).to_vec(),
    }))
}

/// Request a browser download. The user agent controls the destination.
pub fn save_file(name: &str, media_type: &str, bytes: &[u8]) -> Result<(), JsValue> {
    download(name, media_type, bytes)
}

/// Origin-local string storage, available in the window context.
pub struct LocalStorage;
impl LocalStorage {
    pub fn get(key: &str) -> Result<Option<String>, JsValue> {
        local(key, None, false)
    }
    pub fn set(key: &str, value: &str) -> Result<(), JsValue> {
        local(key, Some(value), false).map(drop)
    }
    pub fn remove(key: &str) -> Result<(), JsValue> {
        local(key, None, true).map(drop)
    }
}

/// Binary IndexedDB storage shared across windows and workers of the same origin.
pub struct Store(String);
impl Store {
    pub fn new(name: &str) -> Self {
        Self(format!("xrack:{name}"))
    }
    pub async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, JsValue> {
        let value = JsFuture::from(stored(&self.0, key, None, false)?).await?;
        if value.is_undefined() {
            return Ok(None);
        }
        Ok(Some(value.dyn_into::<Uint8Array>()?.to_vec()))
    }
    pub async fn set(&self, key: &str, bytes: &[u8]) -> Result<(), JsValue> {
        JsFuture::from(stored(&self.0, key, Some(bytes.into()), false)?).await?;
        Ok(())
    }
    pub async fn remove(&self, key: &str) -> Result<(), JsValue> {
        JsFuture::from(stored(&self.0, key, None, true)?).await?;
        Ok(())
    }
}
