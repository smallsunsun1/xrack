//! Browser host. The web server supplies independent content pages and a font.
//! No file access, special inputs or scoring path is needed in the simulation.
#![cfg(target_arch = "wasm32")]

mod assets;
mod auto;
mod game;
mod harbor;
mod host;
mod inspection;
mod paint;

use art::Result;
use std::collections::BTreeMap;
use wasm_bindgen::prelude::*;
use xrack::{
    effects::{self, art as view},
    game::{art2d as art, vfx as fx},
    web::{self, Backend, Options, WebApp},
};
xrack::include_modules!();

#[wasm_bindgen]
#[derive(Default)]
pub struct Pages {
    pages: BTreeMap<String, Vec<u8>>,
}
#[wasm_bindgen]
impl Pages {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, key: String, bytes: Vec<u8>) -> std::result::Result<(), JsValue> {
        if self.pages.contains_key(&key)
            || bytes.is_empty()
            || !xrack::game::asset_id::matches(&key, &bytes)
        {
            return Err(JsValue::from_str(&format!(
                "Duplicate, empty or damaged page {key}"
            )));
        }
        self.pages.insert(key, bytes);
        Ok(())
    }

    pub async fn play(
        self,
        canvas: web_sys::HtmlCanvasElement,
        language: String,
        font: Vec<u8>,
        sound: js_sys::Function,
    ) -> std::result::Result<Voyage, JsValue> {
        if font.is_empty() {
            return Err("Supply a font for the current language".into());
        }
        let harbor = harbor::Harbor::open(&assets::Source { pages: self.pages })?;
        let mut main = host::mount(harbor, &language, true)?;
        let view = main.ui.as_weak();
        main._session
            ._scope
            .keep(main.ui.cue().connect(move |index| {
                let _ = sound.call1(&JsValue::UNDEFINED, &JsValue::from_f64(*index as f64));
            }));
        let app = web::mount(
            canvas,
            main.ui,
            Options {
                backend: Backend::WebGpu,
                fonts: vec![(font, 0)],
            },
        )
        .await?;
        Ok(Voyage {
            app,
            view,
            _session: main._session,
        })
    }
}

#[wasm_bindgen]
pub struct Voyage {
    app: WebApp,
    view: xrack::WeakComponent<Tidelight>,
    _session: host::Session,
}

#[wasm_bindgen]
impl Voyage {
    pub fn backend(&self) -> String {
        self.app.backend()
    }
    pub fn frames(&self) -> u64 {
        self.app.submitted_frames()
    }
    pub fn mode(&self) -> Option<i64> {
        self.view.upgrade().map(|v| v.get_mode())
    }
    pub fn chapter(&self) -> Option<i64> {
        self.view.upgrade().map(|v| v.get_chapter())
    }
    pub fn medals(&self) -> Option<i64> {
        self.view.upgrade().map(|v| v.get_medals())
    }
    pub fn embers(&self) -> Option<i64> {
        self.view.upgrade().map(|v| v.get_lifetime_gold())
    }
    pub fn outfit(&self) -> bool {
        self.view.upgrade().is_some_and(|v| v.get_jade())
    }
    pub fn demo(&self) -> bool {
        self.view.upgrade().is_some_and(|v| v.get_demo())
    }
    pub fn progress(&self) -> Option<f64> {
        self.view.upgrade().map(|v| v.get_progress())
    }
    pub fn elapsed(&self) -> Option<f64> {
        self.view.upgrade().map(|v| v.get_elapsed())
    }
    pub fn error(&self) -> Option<String> {
        self.view.upgrade().map(|v| v.get_error_text())
    }
}
