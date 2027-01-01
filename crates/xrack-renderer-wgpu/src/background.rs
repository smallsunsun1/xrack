//! Prepare brushes and determine clears and background coverage.

use super::*;

pub(super) fn color(color: UiColor) -> Color {
    Color::rgba(
        (color.0 >> 24) as u8,
        (color.0 >> 16) as u8,
        (color.0 >> 8) as u8,
        color.0 as u8,
    )
}

pub(super) fn pixel_aligned(bounds: Rect, scale: f32) -> bool {
    [bounds.x, bounds.y, bounds.width, bounds.height]
        .into_iter()
        .all(|value| {
            let pixels = value * scale;
            pixels.is_finite() && pixels == pixels.round()
        })
}

/// The fractional sampling position in a device pixel. Integer translations
/// share it, and the quantization error is less than 1/256 of a pixel.
pub(super) fn pixel_phase(value: f32) -> u8 {
    ((value - value.floor()) * 256.0).round() as u8
}

pub(super) fn tint(value: UiColor, factor: f32) -> UiColor {
    let channel = |shift: u32| {
        let c = ((value.0 >> shift) & 255_u32) as f32;
        (if factor >= 0.0 {
            c + (255.0 - c) * factor
        } else {
            c * (1.0 + factor)
        }) as u32
    };
    UiColor(channel(24) << 24 | channel(16) << 16 | channel(8) << 8 | (value.0 & 255))
}

pub(super) fn brush_paint(node: &Node, name: &str, bounds: Rect, shade: f32) -> Option<Paint> {
    brush_paint_with(node, name, bounds, |value| color(tint(value, shade)))
}

pub(super) fn brush_paint_with(
    node: &Node,
    name: &str,
    bounds: Rect,
    map: impl Fn(UiColor) -> Color,
) -> Option<Paint> {
    match node.properties.get(name)? {
        xrack_runtime::PropertyRef::Color(value) => Some(Paint::color(map(value))),
        xrack_runtime::PropertyRef::Brush(brush) => Some(paint_brush_with(brush, bounds, map)),
        _ => None,
    }
}

pub(super) fn paint_brush(brush: &Brush, bounds: Rect, shade: f32) -> Paint {
    paint_brush_with(brush, bounds, |value| color(tint(value, shade)))
}

pub(super) fn gradient_stops(stops: &[GradientStop]) -> &[GradientStop] {
    const DEFAULT: [GradientStop; 2] = [
        GradientStop {
            offset: 0.0,
            color: UiColor(0x000000ff),
        },
        GradientStop {
            offset: 1.0,
            color: UiColor(0xffffffff),
        },
    ];
    if stops.is_empty() { &DEFAULT } else { stops }
}

pub(super) fn paint_brush_with(
    brush: &Brush,
    bounds: Rect,
    tinted: impl Fn(UiColor) -> Color,
) -> Paint {
    let stop = |stop: &GradientStop| (stop.offset as f32, tinted(stop.color));
    let cx = bounds.x + bounds.width * 0.5;
    let cy = bounds.y + bounds.height * 0.5;
    match brush {
        Brush::Solid(value) => Paint::color(tinted(*value)),
        Brush::Linear {
            angle_degrees,
            stops: colors,
        } => {
            let degrees = if angle_degrees.is_finite() {
                angle_degrees.rem_euclid(360.0)
            } else {
                0.0
            };
            let (dx, up) = (degrees as f32).to_radians().sin_cos();
            let dy = -up;
            // Project the corners onto the gradient line so the stops span the whole box.
            let half_span = (dx.abs() * bounds.width + dy.abs() * bounds.height) * 0.5;
            Paint::linear_gradient_stops(
                cx - dx * half_span,
                cy - dy * half_span,
                cx + dx * half_span,
                cy + dy * half_span,
                gradient_stops(colors).iter().map(stop),
            )
        }
        Brush::Radial { stops: colors } => {
            let radius = bounds.width.hypot(bounds.height) * 0.5;
            Paint::radial_gradient_stops(
                cx,
                cy,
                0.0,
                radius,
                gradient_stops(colors).iter().map(stop),
            )
        }
    }
}

pub(super) fn window_clear_background(
    scene: &Node,
    layout: &LayoutNode,
    viewport: Rect,
    scale: f32,
) -> Option<UiColor> {
    scene.color(Prop::BACKGROUND).filter(|background| {
        background.0 & 0xff == 0xff
            && matches!(item_paint(scene), ItemPaint::Window)
            && covers_frame(scene, layout, viewport, scale)
    })
}

pub(super) fn covers_frame(node: &Node, layout: &LayoutNode, viewport: Rect, scale: f32) -> bool {
    node.opacity() == 1.0
        && layout.visible
        && layout.bounds == viewport
        && layout.clip.intersect(layout.bounds) == viewport
        && pixel_aligned(viewport, scale)
        && layout.local_transform().is_identity()
        && layout.table_pane_clip().is_none()
        && corner_radii(node, layout.bounds) == [0.0; 4]
}

pub(super) fn first_clear_colored_panel<'a>(
    scene: &'a Node,
    layout: &'a LayoutNode,
    background: UiColor,
    opaque_interior: Option<Rect>,
) -> Option<&'a Node> {
    if scene.application_window
        || scene.is_item_delegate()
        || layout.table.is_some()
        || layout.allows_overflow()
        || !DisplayList::plain_window(scene)
    {
        return None;
    }
    let (_, panel, item) = layout
        .paint_entries(scene)
        .find(|(_, node, item)| item.visible && node.opacity() != 0.0)?;
    // Only the first panel can rely on the window background underneath
    // it. A clipped window has a smaller fully covered region than a clear.
    // The child clip remains active when we omit the redundant fill.
    (opaque_interior.is_none_or(|area| area.intersect(item.bounds) == item.bounds)
        && panel.opacity() == 1.0
        && !panel.children.is_empty()
        && panel.color(Prop::BACKGROUND) == Some(background)
        && item.child_clip_shape().is_some()
        && item.local_transform().is_identity()
        && item.table_pane_clip().is_none()
        && rectangle::plain_surface(panel, item))
    .then_some(panel)
}

pub(super) fn view_frame_background<'a>(
    scene: &'a Node,
    layout: &'a LayoutNode,
    viewport: Rect,
    frame: PaintFrame<'_>,
) -> Option<ClearBackground<'a>> {
    if frame.input.has_system_back_offset()
        || frame.transitions.is_some_and(StackTransitions::is_active)
    {
        return None;
    }
    // A plain Window contributes only its own background before its first
    // visible child. A full opaque row view can supply both background fills.
    let (view, item) = if matches!(item_paint(scene), ItemPaint::Window) {
        let (_, child, item) = layout
            .paint_entries(scene)
            .find(|(_, _, item)| item.visible)?;
        if !matches!(item_paint(child), ItemPaint::TableView | ItemPaint::Rows)
            || scene.application_window
            || scene.is_item_delegate()
            || layout.table.is_some()
            || !DisplayList::plain_window(scene)
            || !covers_frame(scene, layout, viewport, frame.scale)
            || layout.has_ancestor_clip_chain()
        {
            return None;
        }
        (child, item)
    } else {
        (scene, layout)
    };
    if !matches!(item_paint(view), ItemPaint::TableView | ItemPaint::Rows)
        || view.is_item_delegate()
        || view
            .control_part_entry(ItemKind::ControlBackground)
            .is_some()
        || view.scene_texture_only()
        || item.has_ancestor_clip_chain()
        || !covers_frame(view, item, viewport, frame.scale)
        || shadow::OuterShadow::for_node(
            view,
            item.bounds,
            frame.scale,
            frame.theme.role(Role::Border),
        )
        .is_some()
    {
        return None;
    }
    let background = match view.properties.get(Prop::BACKGROUND) {
        Some(
            xrack_runtime::PropertyRef::Color(value)
            | xrack_runtime::PropertyRef::Brush(&Brush::Solid(value)),
        ) => value,
        None => frame.theme.role(Role::Surface),
        Some(_) => return None,
    };
    (background.0 & 0xff == 0xff).then_some(ClearBackground {
        color: background,
        root: scene,
        surface: (!std::ptr::eq(view, scene)).then_some(view),
    })
}
