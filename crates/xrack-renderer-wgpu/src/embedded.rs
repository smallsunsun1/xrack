use crate::{
    Renderer, Snapshot,
    preview::{ClipboardRequest, PreviewScene},
};
use std::time::Duration;
use xrack_layout::{EditAction, Interaction, Point, PreparedFrame, Rect, Size};
use xrack_runtime::{Component, KeyEvent, WheelEvent};

/// Mouse events in logical coordinates relative to the embedded viewport.
#[derive(Clone, Copy, Debug)]
pub enum EmbeddedPointer {
    Move(Point),
    Down(Point),
    Up(Point),
    Cancel,
    Leave,
}

/// A reactive, interactive XRack view driven by the caller's event loop.
///
/// The host chooses when to redraw and forwards input in logical pixels.
/// The view and its component stay on the owner's UI thread.
pub struct EmbeddedView {
    scene: PreviewScene,
    renderer: Renderer,
    pixels: [u32; 2],
    scale: f32,
}

impl EmbeddedView {
    pub fn new(
        component: impl Component + 'static,
        renderer: Renderer,
        pixels: [u32; 2],
        scale: f32,
    ) -> Result<Self, String> {
        let mut view = Self {
            scene: PreviewScene::new(Box::new(component)),
            renderer,
            pixels,
            scale,
        };
        view.resize(pixels, scale)?;
        Ok(view)
    }

    pub fn resize(&mut self, pixels: [u32; 2], scale: f32) -> Result<(), String> {
        crate::validate_extent(
            pixels[0],
            pixels[1],
            scale,
            self.renderer.device.limits().max_texture_dimension_2d,
        )?;
        let width = pixels[0] as f32 / scale;
        let height = pixels[1] as f32 / scale;
        if !width.is_finite() || !height.is_finite() {
            return Err("invalid embedded logical size".into());
        }
        self.pixels = pixels;
        self.scale = scale;
        self.scene.set_embedded_viewport(Size::new(width, height));
        self.scene.advance(&mut self.renderer);
        Ok(())
    }

    pub fn pixel_size(&self) -> [u32; 2] {
        self.pixels
    }

    /// Draw into a texture created on the renderer's device, at the current pixel size.
    pub fn draw(&mut self, target: &wgpu::Texture) -> Result<(), String> {
        if [target.width(), target.height()] != self.pixels {
            return Err("embedded texture dimensions must match the view".into());
        }
        self.scene.advance(&mut self.renderer);
        self.scene
            .draw_embedded(&mut self.renderer, target, self.scale)
    }

    /// Read back RGBA8 pixels for native hosts with a different graphics API.
    pub fn snapshot(&mut self) -> Result<Snapshot, String> {
        self.scene.advance(&mut self.renderer);
        self.scene
            .snapshot_embedded(&mut self.renderer, self.pixels, self.scale)
    }

    pub fn pointer(&mut self, event: EmbeddedPointer) -> bool {
        let _canvas = self.scene.canvas_callback_scope(&mut self.renderer);
        match event {
            EmbeddedPointer::Move(point) => self.scene.move_pointer(point),
            EmbeddedPointer::Down(point) => self.scene.begin_pointer(point),
            EmbeddedPointer::Up(point) => self.scene.release_pointer(point, true),
            EmbeddedPointer::Cancel => self.scene.cancel_pointer(),
            EmbeddedPointer::Leave => self.scene.leave(),
        }
    }

    pub fn wheel(&mut self, position: Point, event: WheelEvent) {
        self.scene
            .wheel_event_with_renderer(&mut self.renderer, position, event);
    }

    pub fn keyboard(&mut self, event: &KeyEvent, pressed: bool) -> bool {
        self.scene.keyboard(&mut self.renderer, event, pressed)
    }

    pub fn set_focused(&mut self, focused: bool) {
        self.scene.set_window_active(focused);
    }

    pub fn insert_text(&mut self, text: &str) {
        self.scene.edit(EditAction::Insert(text));
    }

    pub fn begin_composition(&mut self, id: u64) -> bool {
        self.scene.begin_text_composition(&mut self.renderer, id)
    }

    pub fn update_composition(&mut self, id: u64, text: String) -> bool {
        self.scene.update_text_composition(id, text)
    }

    pub fn commit_composition(&mut self, id: u64, text: &str) -> bool {
        self.scene.finish_text_composition(id, text)
    }

    pub fn cancel_composition(&mut self, id: u64) -> bool {
        self.scene.cancel_text_composition(id)
    }

    pub fn ime_area(&self) -> Option<Rect> {
        self.scene.ime_area()
    }

    pub fn edit(&mut self, action: EditAction<'_>) {
        self.scene.edit(action);
    }

    pub fn take_clipboard_request(&mut self) -> Option<ClipboardRequest> {
        self.scene.take_clipboard_request()
    }

    pub fn finish_clipboard(&mut self, id: u64, success: bool, text: &str) -> bool {
        self.scene.finish_clipboard(id, success, text)
    }

    pub fn next_frame_delay(&self) -> Option<Duration> {
        self.scene.next_frame_delay()
    }

    /// The frame, input state, and renderer for an external accessibility adapter.
    pub fn frame_context(&self) -> Option<(&PreparedFrame, &Interaction, &Renderer)> {
        Some((
            self.scene.prepared_frame()?,
            self.scene.interaction(),
            &self.renderer,
        ))
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }
}
