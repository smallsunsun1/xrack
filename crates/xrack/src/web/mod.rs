//! Browser host for Rust views and ahead-of-time compiled XRack components.
//! Keep the returned handle alive. Dropping it disconnects the canvas.
use crate::{
    Component, KeyEvent, KeyModifiers, Length, WheelEvent,
    layout::Point,
    renderer::{
        EmbeddedPointer, EmbeddedPresent, EmbeddedTouchPhase, EmbeddedView, Renderer, TextSystem,
    },
};
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

#[wasm_bindgen(module = "/src/web/host.js")]
extern "C" {
    type Controller;
    fn reserve(canvas: &HtmlCanvasElement) -> bool;
    fn release(canvas: &HtmlCanvasElement);
    #[wasm_bindgen(catch)]
    fn attach(canvas: &HtmlCanvasElement, session: CanvasSession) -> Result<Controller, JsValue>;
    #[wasm_bindgen(method)]
    fn schedule(this: &Controller);
    #[wasm_bindgen(method)]
    fn detach(this: &Controller);
}

/// The browser cannot enumerate system fonts. Supply font bytes (and face
/// indices for collections) or import fonts in the compiled .xr component.
#[derive(Default)]
pub struct Options {
    pub fonts: Vec<(Vec<u8>, u32)>,
    pub backend: Backend,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    /// Prefer WebGPU. Choose WebGL 2 if the browser cannot supply a WebGPU adapter.
    #[default]
    Auto,
    WebGpu,
    WebGl2,
}

// Reserve before the first await so competing mounts cannot reconfigure an
// existing surface. A failed or cancelled future releases its own reservation.
struct Reservation(HtmlCanvasElement);
impl Drop for Reservation {
    fn drop(&mut self) {
        release(&self.0);
    }
}

/// A live canvas. Call request_redraw after changing state outside XRack events.
#[wasm_bindgen]
pub struct WebApp {
    controller: Controller,
    _canvas: Reservation,
    backend: Backend,
}

#[wasm_bindgen]
impl WebApp {
    pub fn request_redraw(&self) {
        self.controller.schedule();
    }

    pub fn backend(&self) -> String {
        match self.backend {
            Backend::WebGpu => "webgpu",
            Backend::WebGl2 => "webgl2",
            Backend::Auto => unreachable!(),
        }
        .into()
    }
}

impl Drop for WebApp {
    fn drop(&mut self) {
        self.controller.detach();
    }
}

/// Mount one application into a canvas whose CSS size is controlled by its parent.
pub async fn mount(
    canvas: HtmlCanvasElement,
    component: impl Component + 'static,
    options: Options,
) -> Result<WebApp, JsValue> {
    if !reserve(&canvas) {
        return Err("This canvas already hosts an XRack application".into());
    }
    let reservation = Reservation(canvas.clone());
    let text = if options.fonts.is_empty() {
        TextSystem::bundled_only()
    } else {
        TextSystem::from_fonts(options.fonts)?
    };
    if options.backend == Backend::WebGl2 && !cfg!(feature = "webgl") {
        return Err("WebGL 2 requires the webgl feature".into());
    }
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = match options.backend {
        Backend::Auto => wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL,
        Backend::WebGpu => wgpu::Backends::BROWSER_WEBGPU,
        Backend::WebGl2 => wgpu::Backends::GL,
    };
    if (options.backend == Backend::WebGpu || !cfg!(feature = "webgl"))
        && !wgpu::util::is_browser_webgpu_supported().await
    {
        return Err("WebGPU requires a secure context and a compatible adapter".into());
    }
    let instance = if options.backend == Backend::Auto && cfg!(feature = "webgl") {
        wgpu::util::new_instance_with_webgpu_detection(descriptor).await
    } else {
        wgpu::Instance::new(descriptor)
    };
    let surface = instance
        .create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))
        .map_err(|e| JsValue::from_str(&format!("XRack canvas creation failed: {e}")))?;
    let renderer = Renderer::with_text(instance, Some(&surface), text).await?;
    let backend = match renderer.gpu_capabilities().info.backend {
        wgpu::Backend::BrowserWebGpu => Backend::WebGpu,
        wgpu::Backend::Gl => Backend::WebGl2,
        _ => return Err("unexpected browser rendering backend".into()),
    };
    if options.backend != Backend::Auto && backend != options.backend {
        return Err("requested browser backend is not available".into());
    }
    let mut view = EmbeddedView::new(
        component,
        renderer,
        [canvas.width().max(1), canvas.height().max(1)],
        1.,
    )?;
    view.set_display_synchronized_scroll(true);
    let controller = attach(
        &canvas,
        CanvasSession {
            surface,
            view,
            configured: false,
        },
    )?;
    Ok(WebApp {
        controller,
        _canvas: reservation,
        backend,
    })
}

/// Internal bridge owned by the DOM listeners in host.js.
#[doc(hidden)]
#[wasm_bindgen]
pub struct CanvasSession {
    surface: wgpu::Surface<'static>,
    view: EmbeddedView,
    configured: bool,
}

fn modifiers(bits: u8) -> KeyModifiers {
    KeyModifiers {
        control: bits & 1 != 0,
        alt: bits & 2 != 0,
        shift: bits & 4 != 0,
        meta: bits & 8 != 0,
        primary: bits & 16 != 0,
    }
}

#[wasm_bindgen]
impl CanvasSession {
    pub fn resize(&mut self, width: u32, height: u32, scale: f32) -> Result<(), JsValue> {
        if !self.configured
            || self.view.pixel_size() != [width, height]
            || self.view.scale() != scale
        {
            self.view.resize([width, height], scale)?;
            self.view.configure_surface(&self.surface)?;
            self.configured = true;
        }
        Ok(())
    }

    /// Delay until the next timer or animation, in milliseconds. A negative
    /// value leaves a static canvas idle until the next host notification.
    pub fn frame(&mut self) -> Result<f64, JsValue> {
        match self.view.present_display_frame(&self.surface, false)? {
            Some(EmbeddedPresent::Lost) => return Err("XRack lost its canvas surface".into()),
            Some(EmbeddedPresent::Retry) => return Ok(0.),
            Some(EmbeddedPresent::Occluded) => return Ok(100.),
            _ => {}
        }
        Ok(self
            .view
            .next_display_frame_delay()
            .map_or(-1., |d| d.as_secs_f64() * 1000.))
    }

    pub fn focus(&mut self, focused: bool) {
        if !focused {
            self.view.cancel_touches();
            self.view.pointer(EmbeddedPointer::Cancel);
            self.view.cancel_keyboard();
        }
        self.view.set_focused(focused);
    }

    pub fn pause(&mut self) {
        self.view.pause_frame_animations();
    }

    pub fn pointer(&mut self, kind: &str, id: i32, touch: bool, x: f32, y: f32) {
        let p = Point { x, y };
        if touch {
            let phase = match kind {
                "pointerdown" => EmbeddedTouchPhase::Begin,
                "pointermove" => EmbeddedTouchPhase::Move,
                "pointerup" => EmbeddedTouchPhase::End,
                "pointercancel" => EmbeddedTouchPhase::Cancel,
                _ => return,
            };
            self.view.touch(id as u64, phase, p);
        } else {
            self.view.pointer(match kind {
                "pointerdown" => EmbeddedPointer::Down(p),
                "pointermove" => EmbeddedPointer::Move(p),
                "pointerup" => EmbeddedPointer::Up(p),
                "pointerleave" => EmbeddedPointer::Leave,
                "pointercancel" => EmbeddedPointer::Cancel,
                _ => return,
            });
        }
    }

    pub fn key(
        &mut self,
        key: String,
        text: String,
        mask: u8,
        repeat: bool,
        pressed: bool,
    ) -> bool {
        self.view.keyboard(
            &KeyEvent {
                key,
                text,
                modifiers: modifiers(mask),
                repeat,
            },
            pressed,
        )
    }

    pub fn editing(&mut self) -> bool {
        self.view.sync_text_focus()
    }

    pub fn composition(&mut self, phase: &str, text: &str) {
        // The browser has one active composition per focused editor.
        match phase {
            "compositionstart" => {
                // A key or paste can change the model before the next animation frame.
                self.view.sync_text_focus() && self.view.begin_composition(1)
            }
            "compositionupdate" => self.view.update_composition(1, text.to_owned()),
            "compositionend" => self.view.commit_composition(1, text),
            _ => self.view.cancel_composition(1),
        };
    }

    pub fn insert(&mut self, text: &str) {
        self.view.insert_text(text);
    }

    pub fn wheel(&mut self, x: f32, y: f32, dx: f64, dy: f64, lines: bool, mask: u8) -> bool {
        let unit = if lines { 32. } else { 1. };
        self.view.try_wheel(
            Point { x, y },
            WheelEvent {
                delta_x: Length(-dx * unit),
                delta_y: Length(-dy * unit),
                lines_x: if lines { -dx } else { 0. },
                lines_y: if lines { -dy } else { 0. },
                is_line: lines,
                modifiers: modifiers(mask),
                ..Default::default()
            },
        )
    }
}
