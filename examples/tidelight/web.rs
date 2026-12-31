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
mod rehearsal;
use host::Host;
use xrack::game::stage2d::{Plan, Scene, Take, asset};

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
            || asset("", &key).is_err()
            || !xrack::game::asset_id::matches(key.rsplit('/').next().unwrap_or_default(), &bytes)
        {
            return Err(JsValue::from_str(&format!(
                "Duplicate, empty or damaged page {key}"
            )));
        }
        self.pages.insert(key, bytes);
        Ok(())
    }

    /// The loader requests this list before giving the stage to the live
    /// player. A windowed map does not force every region into the browser.
    pub fn spatial(&self, stage: &str, tier: &str) -> std::result::Result<js_sys::Array, JsValue> {
        let scene = Scene::decode(self.pages.get(stage).ok_or("Missing scene manifest")?)?;
        let plan = Plan::catalog(scene, fx::DeviceTier::parse(tier)?, |key| {
            let name = asset(stage, key)?;
            self.pages
                .get(&name)
                .cloned()
                .ok_or_else(|| format!("Missing stage dependency {name}"))
        })?;
        let list = js_sys::Array::new();
        for file in plan.playback_pages()? {
            list.push(&JsValue::from_str(&asset(stage, &file)?));
        }
        Ok(list)
    }

    pub async fn play(
        self,
        canvas: web_sys::HtmlCanvasElement,
        language: String,
        tier: String,
        stage: String,
        take: String,
        font: Vec<u8>,
        sound: js_sys::Function,
    ) -> std::result::Result<Voyage, JsValue> {
        if font.is_empty() {
            return Err("Supply a font for the current language".into());
        }
        let requested = fx::DeviceTier::parse(&tier)?;
        let mut main = if stage.is_empty() {
            if !take.is_empty() {
                return Err("Choose a stage for this recording".into());
            }
            let harbor = harbor::Harbor::open(&assets::Source { pages: self.pages }, requested)?;
            host::mount(harbor, &language, true)?
        } else {
            asset("", &stage)?;
            let scene = Scene::decode(self.pages.get(&stage).ok_or("Missing stage")?)?;
            let files = std::rc::Rc::new(self.pages);
            let input = files.clone();
            let root = stage.clone();
            let mut player = effects::stage2d::Production::open(scene, requested, move |key| {
                let name = asset(&root, key)?;
                input
                    .get(&name)
                    .cloned()
                    .ok_or_else(|| format!("Missing stage asset '{name}'"))
            })?;
            if !take.is_empty() {
                let data = files.get(&take).ok_or("Missing take")?;
                let recording = Take::decode(&player.plan, data)?;
                player.use_take(Some(std::sync::Arc::new(recording)))?;
            }
            let cue = sound.clone();
            rehearsal::bind_stage(player, &language, true, false, move |_, key| {
                if let Ok(name) = asset(&stage, key) {
                    let _ = cue.call1(&JsValue::UNDEFINED, &JsValue::from_str(&name));
                }
            })?
        };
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
            tier: requested,
            app,
            view,
            _session: main._session,
        })
    }
}

#[wasm_bindgen]
pub struct Voyage {
    tier: fx::DeviceTier,
    app: WebApp,
    view: xrack::WeakComponent<Tidelight>,
    _session: host::Session,
}

#[wasm_bindgen]
impl Voyage {
    pub fn tier(&self) -> String {
        self.tier.label().into()
    }
    pub fn stage_tick(&self) -> Option<i64> {
        self.view.upgrade().map(|v| v.get_stage_tick())
    }
    pub fn recorded(&self) -> bool {
        self.view.upgrade().is_some_and(|v| v.get_baked_stage())
    }
    pub fn effect_backend(&self) -> Option<String> {
        self.view.upgrade().map(|v| v.get_backend())
    }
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
