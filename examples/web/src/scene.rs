use super::*;

xrack::include_modules!("scene");

#[wasm_bindgen]
pub struct RingView {
    app: WebApp,
    scene: xrack::WeakComponent<Ring>,
}

#[wasm_bindgen]
impl RingView {
    pub fn rotate(&self, angle: f64) {
        if let Some(mut scene) = self.scene.upgrade() {
            scene.set_angle(angle);
            self.app.request_redraw();
        }
    }
}

#[wasm_bindgen]
pub async fn ring(canvas: HtmlCanvasElement) -> Result<RingView, JsValue> {
    let scene = Ring::new();
    let weak = scene.as_weak();
    let app = web::mount(
        canvas,
        scene,
        Options {
            backend: Backend::WebGpu,
            ..Default::default()
        },
    )
    .await?;
    Ok(RingView { app, scene: weak })
}
