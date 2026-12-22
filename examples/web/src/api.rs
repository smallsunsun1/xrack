//! Compile the exact same host contract as the other language SDKs.
use wasm_bindgen::prelude::*;
use xrack::web::services::{self, LocalStorage, Store};

xrack::include_web_modules!();

#[wasm_bindgen]
pub fn demo_font() -> Vec<u8> {
    epaint_default_fonts::HACK_REGULAR.to_vec()
}

#[wasm_bindgen]
pub async fn load_bytes(url: &str, limit: usize) -> Result<Vec<u8>, JsValue> {
    services::fetch(url, limit).await
}

#[wasm_bindgen]
pub async fn post_bytes(url: &str, bytes: Vec<u8>) -> Result<Vec<u8>, JsValue> {
    services::post(url, "application/octet-stream", &bytes, 1024 * 1024).await
}

#[wasm_bindgen]
pub async fn after(ms: u32) -> Result<(), JsValue> {
    services::sleep(std::time::Duration::from_millis(ms.into())).await
}

#[wasm_bindgen]
pub async fn pick_text() -> Result<Option<String>, JsValue> {
    let Some(file) = services::open_file(".txt,.json", 1024 * 1024).await? else {
        return Ok(None);
    };
    String::from_utf8(file.bytes)
        .map(Some)
        .map_err(|_| "expected a UTF-8 file".into())
}

#[wasm_bindgen]
pub fn download_text(text: &str) -> Result<(), JsValue> {
    services::save_file(
        "xrack-notes.txt",
        "text/plain;charset=utf-8",
        text.as_bytes(),
    )
}

const KEY: &str = "xrack-demo:nickname";

#[wasm_bindgen]
pub fn remember(name: &str) -> Result<(), JsValue> {
    if name.is_empty() {
        LocalStorage::remove(KEY)
    } else {
        LocalStorage::set(KEY, name)
    }
}

#[wasm_bindgen]
pub fn nickname() -> Result<Option<String>, JsValue> {
    LocalStorage::get(KEY)
}

#[wasm_bindgen]
pub async fn save_note(value: Option<Vec<u8>>) -> Result<(), JsValue> {
    let store = Store::new("demo");
    match value {
        Some(bytes) => store.set("note", &bytes).await,
        None => store.remove("note").await,
    }
}

#[wasm_bindgen]
pub async fn read_note() -> Result<Option<Vec<u8>>, JsValue> {
    Store::new("demo").get("note").await
}
