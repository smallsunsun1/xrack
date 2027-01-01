use super::*;
impl Renderer {
    pub(super) fn replay_overlay(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        overlay: Overlay,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        let PaintFrame { input, theme, .. } = frame;
        let bounds = layout.bounds;
        if layout.enabled && node.boolean(Prop::PULL_TO_REFRESH, false) {
            let refreshing = node.boolean("refreshing", false);
            let progress = if refreshing {
                Some(0.27)
            } else {
                input.pull_to_refresh_progress(node)
            };
            if let Some(progress) = progress.filter(|progress| *progress > 0.0) {
                let viewport = layout.scroll_viewport(Orientation::Vertical);
                let phase = frame
                    .indicator_phase
                    .filter(|_| refreshing && !input.reduce_motion());
                self.paint_group(viewport.intersect(layout.clip), 1.0, |renderer| {
                    range::refresh_indicator(
                        &mut renderer.canvas,
                        theme,
                        viewport,
                        progress,
                        phase,
                    );
                    Ok(())
                })?;
                self.needs_redraw |= phase.is_some();
            }
        }
        if let Some(marker) = input.tab_move_marker(node, layout, path) {
            let mut line = Path::new();
            line.rect(marker.x, marker.y, marker.width, marker.height);
            self.canvas
                .fill_path(&line, &Paint::color(color(theme.focus)));
        }
        if let Some((rect, _)) = layout
            .swipe_delegate
            .as_deref()
            .and_then(xrack_layout::SwipeDelegateGeometry::toggle)
        {
            let mut dots = Path::new();
            let center = (rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
            for x in [-5.0, 0.0, 5.0] {
                dots.circle(center.0 + x, center.1, 1.3);
            }
            self.canvas.fill_path(
                &dots,
                &Paint::color(color(if layout.enabled {
                    theme.text
                } else {
                    theme.disabled_text
                })),
            );
        }

        if overlay.outline && layout.enabled {
            let mut outline = Path::new();
            append_rect(&mut outline, bounds.inset(2.0), [0.0; 4]);
            let mut paint = Paint::color(color(theme.focus));
            paint.set_line_width(2.0);
            self.canvas.stroke_path(&outline, &paint);
        }
        if let Some(grip) = xrack_layout::drawer_grip(node, bounds) {
            let mut path = Path::new();
            path.rounded_rect(grip.x, grip.y, grip.width, grip.height, 1.5);
            self.canvas
                .fill_path(&path, &Paint::color(color(theme.role(Role::Grip))));
        }
        if overlay.list_row {
            let item_delegate = node.children.first().is_some_and(Node::is_item_delegate);
            controls::list_row(
                &mut self.canvas,
                theme,
                bounds,
                layout.layout_direction,
                !item_delegate && node.boolean("selected", false),
                !item_delegate && input.is_hovered(path) && layout.enabled,
                node.boolean("current", false)
                    && path
                        .split_last()
                        .is_some_and(|(_, table)| input.is_focused(table)),
            );
            if let Some((_, table)) = path.split_last()
                && node
                    .row_key
                    .is_some_and(|key| input.table_resize_row(table) == Some(key))
            {
                let grip = Rect::new(bounds.x, bounds.y + bounds.height - 2.0, bounds.width, 2.0)
                    .intersect(layout.clip);
                if grip.width > 0.0 && grip.height > 0.0 {
                    let mut path = Path::new();
                    path.rect(grip.x, grip.y, grip.width, grip.height);
                    self.canvas
                        .fill_path(&path, &Paint::color(color(theme.focus)));
                }
            }
            if node.boolean("tree-has-children", false)
                && node
                    .children
                    .first()
                    .is_none_or(|row| row.control_part(ItemKind::TreeDisclosure).is_none())
                && let Some(tree) = TreeRowGeometry::for_layout(node, layout)
            {
                controls::tree_indicator(
                    &mut self.canvas,
                    theme,
                    tree.indicator,
                    layout.layout_direction,
                    node.boolean("tree-expanded", false),
                    layout.enabled,
                    self.text.text_scale(),
                );
            }
        }
        let cell_selected = node.boolean(xrack_runtime::scene_key!("table-selected"), false);
        let cell_current = node.boolean(xrack_runtime::scene_key!("table-current"), false)
            && path.len() >= 3
            && input.is_focused(&path[..path.len() - 3]);
        if cell_selected || cell_current {
            controls::list_row(
                &mut self.canvas,
                theme,
                bounds,
                layout.layout_direction,
                cell_selected,
                false,
                cell_current,
            );
        }
        if let Some(table) = &layout.table
            && let Some(boundary) = table.frozen_boundary()
        {
            let seam = Rect::new(
                boundary - 1.0,
                table.header.y,
                1.0,
                table.header.height + table.body.height,
            )
            .intersect(layout.clip);
            if seam.width > 0.0 && seam.height > 0.0 {
                rectangle::fill_surface(
                    &mut self.canvas,
                    seam,
                    [0.0; 4],
                    Paint::color(color(theme.role(Role::Divider))),
                );
            }
        }
        if let Some(rect) = input.table_row_move_marker(path, node, layout) {
            let mut marker = Path::new();
            marker.rect(rect.x, rect.y, rect.width, rect.height);
            self.canvas
                .fill_path(&marker, &Paint::color(color(theme.focus)));
        }
        for rect in input.table_drag_preview(path, node, layout) {
            let mut region = Path::new();
            append_rect(&mut region, rect, [0.0; 4]);
            let translucent = UiColor((theme.focus.0 & 0xffff_ff00) | 42);
            self.canvas
                .fill_path(&region, &Paint::color(color(translucent)));
            let mut outline = Path::new();
            append_rect(&mut outline, rect.inset(0.5), [0.0; 4]);
            self.canvas
                .stroke_path(&outline, &Paint::color(color(theme.focus)));
        }
        for (index, rect) in input.table_selection_handle_parts(path, node, layout) {
            if let Some(part) = node.table_selection_part(index) {
                let item = xrack_layout::layout_choice_option(
                    part,
                    rect,
                    layout.layout_direction,
                    layout.enabled,
                    &mut self.text,
                );
                self.paint_group(rect, 1.0, |renderer| {
                    renderer.paint(
                        part,
                        &item,
                        &mut Vec::new(),
                        PaintFrame {
                            input: &Interaction::default(),
                            transitions: None,
                            ..frame
                        },
                        false,
                    )
                })?;
                continue;
            }
            let x = rect.x + rect.width * 0.5;
            let y = rect.y + rect.height * 0.5;
            let radius = 6.0_f32.min(rect.width * 0.5);
            let mut border = Path::new();
            border.circle(x, y, radius);
            self.canvas
                .fill_path(&border, &Paint::color(color(theme.role(Role::Surface))));
            let mut center = Path::new();
            center.circle(x, y, radius * 0.75);
            self.canvas
                .fill_path(&center, &Paint::color(color(theme.focus)));
        }
        let custom_parts = node.has_scroll_parts();
        for bar in layout.scroll_bars(node) {
            let focused = overlay.scroll_focus;
            let indicator = overlay.indicator;
            for kind in Node::SCROLL_PARTS {
                let replacement = custom_parts
                    .then(|| {
                        layout
                            .children_in_paint_order(node)
                            .find(|(_, child, _)| child.kind == kind)
                    })
                    .flatten();
                if let Some((slot, part, item)) = replacement {
                    path.push(slot);
                    let slot_bounds = if kind == ItemKind::ScrollThumb {
                        bar.thumb
                    } else {
                        bar.track
                    };
                    let painted =
                        self.paint_group(slot_bounds.intersect(layout.clip), 1.0, |renderer| {
                            renderer.paint(part, item, path, frame, false)
                        });
                    path.pop();
                    painted?;
                } else if kind == ItemKind::ScrollThumb {
                    range::scroll_thumb(
                        &mut self.canvas,
                        theme,
                        bar,
                        layout.enabled,
                        input.scroll_bar_highlighted(path, bar.orientation) || focused,
                    );
                } else if !indicator {
                    range::scroll_track(&mut self.canvas, theme, bar.track);
                }
            }
            if focused && layout.enabled && custom_parts {
                let bounds = bar.track.inset(1.0);
                let mut outline = Path::new();
                append_rect(
                    &mut outline,
                    bounds,
                    [bounds.width.min(bounds.height) * 0.5; 4],
                );
                let mut paint = Paint::color(color(theme.focus));
                paint.set_line_width(2.0);
                self.canvas.stroke_path(&outline, &paint);
            }
        }
        Ok(())
    }
}
