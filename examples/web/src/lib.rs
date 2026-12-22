use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;
use xrack::{
    ui::{Button, Color, LineEdit, State, VerticalLayout, Window, app, px},
    web::{self, Backend, Options, WebApp},
};

xrack::include_modules!("counter");

#[cfg(feature = "sdk")]
mod api;

#[wasm_bindgen]
pub fn supports_webgl() -> bool {
    cfg!(feature = "webgl")
}

#[wasm_bindgen]
pub struct Demo {
    app: WebApp,
    count: State<i64>,
    text: State<String>,
}

#[wasm_bindgen]
impl Demo {
    pub fn backend(&self) -> String {
        self.app.backend()
    }

    pub fn count(&self) -> i64 {
        self.count.get()
    }

    pub fn text(&self) -> String {
        self.text.get()
    }
}

#[wasm_bindgen]
pub async fn start(
    canvas: HtmlCanvasElement,
    native: bool,
    backend: &str,
) -> Result<Demo, JsValue> {
    console_error_panic_hook::set_once();
    let options = Options {
        backend: match backend {
            "webgpu" => Backend::WebGpu,
            "webgl2" => Backend::WebGl2,
            "auto" => Backend::Auto,
            _ => return Err("expected auto, webgpu or webgl2".into()),
        },
        fonts: vec![(epaint_default_fonts::HACK_REGULAR.to_vec(), 0)],
    };
    let count = State::new(0);
    let text = State::new(String::new());
    let clicks = count.clone();
    let field = text.clone();
    let mounted = if native {
        let view = app(move || {
            Window::new().background(Color(0xf1f5f9ff)).child(
                VerticalLayout::new()
                    .padding(px(20))
                    .spacing(px(12))
                    .child(
                        LineEdit::new()
                            .link_text(&field)
                            .placeholder_text("Enter a name"),
                    )
                    .child(
                        Button::new()
                            .text(clicks.map(|n| format!("Rust clicks: {n}")))
                            .on_clicked(clicks.action(|n| *n += 1)),
                    ),
            )
        });
        web::mount(canvas, view, options).await?
    } else {
        let counter = counter(count.clone());
        web::mount(canvas, counter, options).await?
    };
    Ok(Demo {
        app: mounted,
        count,
        text,
    })
}

#[cfg(all(feature = "scene", feature = "sdk"))]
pub mod relay {
    xrack::include_web_modules!("relay");
}

#[cfg(feature = "scene")]
mod scene;

fn counter(clicks: State<i64>) -> Counter {
    let mut counter = Counter::new();
    let weak = counter.as_weak();
    counter.on_increment(move || {
        if let Some(mut ui) = weak.upgrade() {
            ui.set_count(ui.get_count() + 1);
            clicks.set(ui.get_count());
        }
    });

    counter
}

#[wasm_bindgen]
pub async fn worker_view(
    canvas: web_sys::OffscreenCanvas,
    kind: &str,
) -> Result<web::CanvasSession, JsValue> {
    console_error_panic_hook::set_once();
    let options = Options {
        fonts: vec![(epaint_default_fonts::HACK_REGULAR.to_vec(), 0)],
        ..Default::default()
    };
    match kind {
        "counter" => web::offscreen(canvas, counter(State::new(0)), options).await,
        #[cfg(feature = "scene")]
        "game" => {
            web::offscreen(
                canvas,
                xrack_rust_native::game(),
                Options {
                    backend: Backend::WebGpu,
                    ..options
                },
            )
            .await
        }
        _ => Err("unknown worker view or missing scene feature".into()),
    }
}

#[cfg(feature = "scene")]
#[wasm_bindgen]
pub async fn game(canvas: HtmlCanvasElement) -> Result<WebApp, JsValue> {
    web::mount(
        canvas,
        xrack_rust_native::game(),
        Options {
            fonts: vec![(epaint_default_fonts::HACK_REGULAR.to_vec(), 0)],
            backend: Backend::WebGpu,
        },
    )
    .await
}
