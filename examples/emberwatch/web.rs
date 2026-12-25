#![cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;
use xrack::web::{self, Backend, Options, WebApp};
xrack::include_modules!();

const SLOT: &str = "xrack.emberwatch.v1";

#[wasm_bindgen]
pub struct Expedition {
    _app: WebApp,
    view: xrack::WeakComponent<Emberwatch>,
}
#[wasm_bindgen]
impl Expedition {
    pub fn hero_x(&self) -> Option<i64> {
        self.view.upgrade().map(|ui| ui.get_hero_x())
    }
    pub fn ticks(&self) -> Option<i64> {
        self.view.upgrade().map(|ui| ui.get_ticks())
    }
    pub fn attacking(&self) -> bool {
        self.view.upgrade().is_some_and(|ui| ui.get_arc() > 0)
    }
    pub fn paused(&self) -> bool {
        self.view.upgrade().is_some_and(|ui| ui.get_paused())
    }
    pub fn phase(&self) -> Option<i64> {
        self.view.upgrade().map(|ui| ui.get_phase())
    }
    pub fn seals(&self) -> Option<i64> {
        self.view.upgrade().map(|ui| ui.get_shards())
    }
    pub fn gold(&self) -> Option<i64> {
        self.view.upgrade().map(|ui| ui.get_coins())
    }
}

#[wasm_bindgen]
pub async fn play(canvas: web_sys::HtmlCanvasElement) -> Result<Expedition, JsValue> {
    let mut ui = Emberwatch::new();
    let storage = web_sys::window().and_then(|w| w.local_storage().ok().flatten());
    if let Some(store) = &storage
        && let Ok(Some(text)) = store.get_item(SLOT)
        && text.len() <= 1024
        && let Ok(data) = serde_json::from_str::<Vec<i64>>(&text)
    {
        ui.set_checkpoint(data);
    }
    ui.on_store(move |data| {
        let (Some(store), Ok(text)) = (&storage, serde_json::to_string(&data)) else {
            return false;
        };
        store.set_item(SLOT, &text).is_ok()
    });
    let view = ui.as_weak();
    let app = web::mount(
        canvas,
        ui,
        Options {
            backend: Backend::WebGpu,
            fonts: vec![(epaint_default_fonts::HACK_REGULAR.to_vec(), 0)],
            ..Default::default()
        },
    )
    .await?;
    Ok(Expedition { _app: app, view })
}
