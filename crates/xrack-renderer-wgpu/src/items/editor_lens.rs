//! The loupe paints the owning editor at a larger scale. It never reads back
//! a swapchain or samples the surrounding window, including password fields.
use super::entry;
use crate::{PaintFrame, Renderer, TextSystem, TouchSelectionHandle, color, theme::PaletteRole};
use xrack_layout::{Interaction, LayoutNode, Point, Rect};
use xrack_painter::{Paint, Path};
use xrack_runtime::{Node, is_multiline_text_input};

struct Lens<'a> {
    field: &'a Node,
    item: &'a LayoutNode,
    handle: &'a TouchSelectionHandle,
    frame: Rect,
    zoom: f32,
}

fn placement(window: Rect, focus: Point, obstruction: Option<Rect>) -> Option<Rect> {
    let space = window.inset(6.);
    let w = space.width.min(148.);
    let h = space.height.min(48.);
    if w < 56. || h < 28. || !space.width.is_finite() || !space.height.is_finite() {
        return None;
    }
    let x = (focus.x - 0.5 * w - space.x).clamp(0., (space.width - w).max(0.)) + space.x;
    let y = (focus.y - 0.5 * h - space.y).clamp(0., (space.height - h).max(0.)) + space.y;
    let gap = 22.;
    [
        Rect::new(x, focus.y - gap - h, w, h),
        Rect::new(x, focus.y + gap, w, h),
        Rect::new(focus.x - gap - w, y, w, h),
        Rect::new(focus.x + gap, y, w, h),
    ]
    .into_iter()
    .find(|p| {
        p.x >= space.x
            && p.y >= space.y
            && p.x + w <= space.x + space.width
            && p.y + h <= space.y + space.height
            && obstruction.is_none_or(|rect| {
                let cut = rect.intersect(*p);
                cut.width <= 0. || cut.height <= 0.
            })
    })
}

fn lens<'a>(
    input: &Interaction,
    scene: &'a Node,
    root: &'a LayoutNode,
    handles: &'a [TouchSelectionHandle],
    window: Rect,
) -> Option<Lens<'a>> {
    input.touch_editor_drag_selecting()?;
    let target = input.touch_selection_target()?;
    let field = target.text_node_in(scene)?;
    let item = root.at_path(&target.path)?;
    if field.has_sensitive_input()
        || !item.enabled
        || !item.visible
        || !input.editor_active(&target.path)
    {
        return None;
    }
    let zoom = field
        .float("selection-magnification")
        .filter(|n| n.is_finite())
        .unwrap_or(1.6)
        .min(3.);
    if zoom <= 1. {
        return None;
    }
    let value = input.editor_value(field);
    let pos = input.editor.as_ref()?.caret(&value);
    let handle = handles.iter().find(|h| h.position.offset == pos)?;
    let frame = placement(window, handle.center, input.floating_keyboard())?;
    Some(Lens {
        field,
        item,
        handle,
        frame,
        zoom,
    })
}

impl TextSystem {
    /// Window-space placement of the active touch loupe, if the view can fit one.
    #[doc(hidden)]
    pub fn touch_magnifier_rect(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        input: &Interaction,
        window: Rect,
    ) -> Option<Rect> {
        let handles = self.touch_selection_handles(scene, layout, input);
        lens(input, scene, layout, &handles, window).map(|l| l.frame)
    }
}

impl Renderer {
    pub(crate) fn paint_editor_lens(
        &mut self,
        scene: &Node,
        root: &LayoutNode,
        handles: &[TouchSelectionHandle],
        window: Rect,
        paint: PaintFrame<'_>,
    ) -> Result<(), String> {
        let PaintFrame {
            input,
            theme,
            scale,
            ..
        } = paint;
        let Some(Lens {
            field,
            item,
            handle,
            frame,
            zoom,
        }) = lens(input, scene, root, handles, window)
        else {
            return Ok(());
        };
        let Some(at) = item.map_from_window(handle.caret) else {
            return Ok(());
        };
        let Some(owner) = input.touch_selection_target() else {
            return Ok(());
        };
        let value = input.editor_value(field);
        let bounds = entry::editor_part(field, item).unwrap_or(item.bounds);
        let text = entry::EntryText {
            value: &value,
            editor: input.displayed_editor(field, &owner.path),
            active: true,
            scroll: input.text_scroll(&owner.path),
            direction: item.layout_direction_override(),
            completion: None,
        };
        let edge = color(field.color("selection-handle-color").unwrap_or(theme.focus));
        let mut panel = Path::new();
        panel.rounded_rect(frame.x, frame.y, frame.width, frame.height, 9.);
        let surface = theme.role(PaletteRole::Surface);
        self.canvas.fill_path(&panel, &Paint::color(color(surface)));
        if let Some(bg) = field.color("background") {
            self.canvas.fill_path(&panel, &Paint::color(color(bg)));
        }
        self.canvas.save();
        let inner = frame.inset(3.);
        self.canvas
            .intersect_scissor(inner.x, inner.y, inner.width, inner.height);
        self.canvas
            .translate(frame.x + frame.width * 0.5, frame.y + frame.height * 0.5);
        self.canvas.scale(zoom, zoom);
        self.canvas.translate(-at.x, -at.y);
        let result = if is_multiline_text_input(field.kind) {
            entry::draw_area(
                &mut self.canvas,
                crate::text::inline_images::InlinePainter {
                    text: &self.text,
                    images: &mut self.images,
                    scale: scale * zoom,
                },
                theme,
                field,
                bounds,
                text,
                true,
            )
        } else {
            entry::draw(
                &mut self.canvas,
                &self.text,
                theme,
                field,
                bounds,
                text,
                true,
            )
            .map(|_| ())
        };
        self.canvas.restore();
        result?;
        self.canvas
            .stroke_path(&panel, &Paint::color(edge).with_line_width(1.5));
        Ok(())
    }
}
