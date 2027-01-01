//! Replay resolved item layers. Item-specific decisions belong to layout.
//! GPU resources, text shaping and capture state stay with this backend.
mod content;
mod overlay;
mod surface;
mod text;
use crate::*;
use xrack_layout::item::visual::{Children, Content, Editor, ItemPaintNode, Overlay, Surface};

impl Renderer {
    fn sync_visual(
        &mut self,
        item: ItemRef<'_, '_>,
        path: &[usize],
        frame: PaintFrame<'_>,
    ) -> Rc<ItemPaintNode> {
        use crate::Role;
        let theme = frame.theme;
        let style = || xrack_layout::item::ItemPaintStyle {
            border: theme.role(Role::Border),
            disabled: theme.disabled,
            disabled_text: theme.disabled_text,
            accent: theme.button,
            text: theme.text,
            hover: theme.role(Role::HoverSurface),
            inset: theme.role(Role::InsetSurface),
            focus: theme.focus,
            divider: theme.role(Role::Divider),
        };
        let slot = self.render_graph.visual(item.node);
        self.builtin_nodes.update_in_slot(
            item,
            path,
            &style,
            frame.input,
            frame.indicator_phase,
            slot,
        )
    }

    pub(crate) fn replay_captured_surface(
        &mut self,
        item: ItemRef<'_, '_>,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<(), String> {
        let visual = self.sync_visual(item, path, frame);
        self.replay_surface(item, &visual, path, frame, in_layout)
    }

    pub(crate) fn paint_element_prefix(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
        child_limit: usize,
    ) -> Result<(), String> {
        let item = ItemRef { node, layout };
        let visual = self.sync_visual(item, path, frame);
        let content = layout.clip.intersect(layout.bounds);
        if layout.allows_overflow() {
            self.paint_group(content, 1.0, |renderer| {
                renderer.replay_surface(item, &visual, path, frame, in_layout)
            })?;
        } else if let Some(damage) = frame.damage
            && window_damage::can_clip_surface(node, layout, frame)
        {
            // Large opaque surfaces no longer expand the damage plan.
            // Keep each fill's original geometry and restrict its writes.
            for rect in damage.regions.rectangles() {
                let clip = rect.as_rect().scaled(1.0 / frame.scale).intersect(content);
                if clip.width <= 0.0 || clip.height <= 0.0 {
                    continue;
                }
                self.canvas.save();
                self.canvas
                    .intersect_scissor(clip.x, clip.y, clip.width, clip.height);
                let result = self.replay_surface(item, &visual, path, frame, in_layout);
                self.canvas.restore();
                result?;
            }
        } else {
            self.replay_surface(item, &visual, path, frame, in_layout)?;
        }
        if matches!(visual.children, Children::Hidden) {
            return Ok(());
        }
        // A clipped window paints its own background instead of clearing the
        // entire attachment. Its opaque interior still covers a matching
        // first panel. Do not blend the same color into its rounded fringe.
        let painted = if path.is_empty()
            && frame.cleared_background.is_none()
            && frame.damage.is_none()
            && node.kind == ItemKind::Window
            && node.opacity() == 1.
            && layout.local_transform().is_identity()
            && corner_radii(node, layout.bounds) == [0.; 4]
            && let Some(color) = node.color(Prop::BACKGROUND).filter(|c| c.0 & 255 == 255)
            && let Some(panel) = first_clear_colored_panel(
                node,
                layout,
                color,
                Some(content.inset((1. / frame.scale).max(1.))),
            ) {
            Some(ClearBackground {
                color,
                root: node,
                surface: Some(panel),
            })
        } else {
            None
        };
        let frame = PaintFrame {
            cleared_background: frame.cleared_background.or(painted.as_ref()),
            ..frame
        };
        let visible_viewport = layout.scroll_viewport(Orientation::Vertical);
        let child_clip = layout.child_clip_shape().or_else(|| {
            // Canvas composition applies its viewport clip to the whole drawing.
            (node
                .length(Prop::BORDER_WIDTH)
                .is_some_and(|width| width > 0.0)
                && node.boolean(Prop::CLIP, false)
                && (node
                    .properties
                    .contains_key(xrack_runtime::scene_key!("canvas-content-w"))
                    || node.boolean(xrack_runtime::PropertyId::CANVAS_CONTENT, false)
                    || xrack_runtime::canvas_drawing_start(node).is_some()))
            .then(|| xrack_layout::RoundedClip::content_box(node, layout.bounds))
        });
        if matches!(visual.children, Children::Viewport) && visible_viewport != layout.bounds {
            self.paint_group(visible_viewport.intersect(layout.clip), 1.0, |renderer| {
                renderer.paint_children(node, layout, path, frame, 0..child_limit)
            })?;
        } else if let Some(close) = layout.tab_close
            && matches!(visual.children, Children::Tab)
        {
            let content =
                xrack_layout::tab_content_rect(layout.bounds, close).intersect(layout.clip);
            self.paint_group(content, 1.0, |renderer| {
                renderer.paint_children(node, layout, path, frame, 0..child_limit)
            })?;
        } else if let Some(clip) = child_clip {
            if let Some(slot) = node
                .int(xrack_runtime::scene_key!("__canvas-replay-child"))
                .and_then(|slot| usize::try_from(slot).ok())
            {
                self.paint_canvas_replay_children(item, path, frame, child_limit, clip, slot)?;
            } else {
                self.with_child_clip(clip, |renderer| {
                    renderer.paint_children(node, layout, path, frame, 0..child_limit)
                })?;
            }
        } else {
            self.paint_children(node, layout, path, frame, 0..child_limit)?;
        }
        if frame.theme.button_shapes && visual.surface.is_some_and(|s| s.button.is_some()) {
            let bounds = layout.bounds;
            let width = 1.5_f32.min(bounds.width.min(bounds.height) * 0.5);
            let tint = if layout.enabled {
                frame.theme.text
            } else {
                frame.theme.disabled_text
            };
            self.canvas.fill_path(
                &border_path(bounds, corner_radii(node, bounds), width),
                &Paint::color(color(tint)),
            );
        }
        if frame.theme.differentiate_without_color
            && let Content::Tabs { standalone } = visual.content
            && let Some(index) = group_index(node)
            && let Some(tab) = node.children.get(index)
            && let Some(page) = layout.child_at(index)
            && let Some(header) = page
                .tab_header
                .or_else(|| (standalone && page.visible).then_some(page.bounds))
        {
            let clip = header.intersect(content);
            self.paint_group(clip, tab.opacity(), |renderer| {
                controls::tab_selection_mark(
                    &mut renderer.canvas,
                    header,
                    frame.theme,
                    page.enabled,
                );
                Ok(())
            })?;
        }
        for header in layout.list_section_headers() {
            let clip = content.intersect(header.bounds);
            if clip.width > 0.0 && clip.height > 0.0 {
                self.paint_group(clip, 1.0, |renderer| {
                    if let Some((visual, item)) = header.content() {
                        renderer.paint(
                            visual,
                            item,
                            &mut Vec::new(),
                            PaintFrame {
                                input: &Interaction::default(),
                                transitions: None,
                                ..frame
                            },
                            false,
                        )
                    } else {
                        controls::list_section_header(
                            &mut renderer.canvas,
                            &renderer.text,
                            frame.theme,
                            node,
                            header,
                            layout.layout_direction,
                        )
                    }
                })?;
            }
        }
        if layout
            .table
            .as_ref()
            .is_some_and(|table| table.row_header.width > 0.0)
        {
            let hovered = frame
                .input
                .hovered
                .as_ref()
                .and_then(|target| target.path.strip_prefix(path.as_slice()))
                .and_then(|rest| match rest {
                    [slot] => Some(*slot),
                    _ => None,
                });
            let resize = frame.input.table_resize_row(path);
            let moving = frame.input.table_row_move_source(path, node);
            controls::table_row_headers(
                &mut self.canvas,
                &self.text,
                frame.theme,
                node,
                layout,
                |slot, key| {
                    (
                        hovered == Some(slot) || moving.is_some() && moving == key,
                        resize.is_some() && resize == key,
                    )
                },
            )?;
        }
        if layout.allows_overflow() {
            self.paint_group(content, 1.0, |renderer| {
                renderer.replay_overlay(node, layout, visual.overlay, path, frame)
            })
        } else {
            self.replay_overlay(node, layout, visual.overlay, path, frame)
        }
    }
}
