use super::*;
impl Renderer {
    pub(super) fn replay_surface(
        &mut self,
        item: ItemRef<'_, '_>,
        visual: &ItemPaintNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<(), String> {
        let foreground = if let Some(surface) = visual.surface {
            self.replay_background(item, surface, path, frame)?
        } else {
            frame.theme.text
        };
        self.replay_content(item, &visual.content, foreground, path, frame, in_layout)?;
        if item.node.table_view().header.is_some() {
            self.replay_table_header(item, path, frame)?;
        }
        Ok(())
    }
    fn replay_background(
        &mut self,
        item: ItemRef<'_, '_>,
        surface: Surface,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
    ) -> Result<UiColor, String> {
        let ItemRef { node, layout } = item;
        let bounds = layout.bounds;
        let PaintFrame { theme, scale, .. } = frame;
        let Surface {
            button: button_style,
            row: use_row_surface,
            field,
            checked,
            hovered,
            pressed,
            boxed,
            ..
        } = surface;
        let group_header = surface.group.map(|_| layout.group_header(node));
        let is_button = button_style.is_some();
        let mut button_text_color = theme.text;
        let background = if frame
            .cleared_background
            .is_some_and(|background| background.covers(node))
        {
            None
        } else if use_row_surface {
            brush_paint(node, "background", bounds, 0.0).or_else(|| {
                let role = if node.boolean("highlighted", false) || checked {
                    Some(Role::RowSelection)
                } else if layout.enabled && (hovered || pressed) {
                    Some(Role::RowHover)
                } else {
                    None
                };
                role.map(|role| Paint::color(color(theme.role(role))))
            })
        } else if !is_button {
            brush_paint(node, "background", bounds, 0.0).or_else(|| {
                let surface = if field && theme.is_light() {
                    Role::InsetSurface
                } else {
                    Role::Surface
                };
                boxed.then(|| Paint::color(color(theme.role(surface))))
            })
        } else if !layout.enabled {
            let shade = if checked { -0.2 } else { 0.0 };
            (!node.boolean("flat", false) || checked)
                .then(|| Paint::color(color(tint(theme.disabled, shade))))
        } else {
            let shade = if pressed {
                -0.18
            } else if hovered {
                0.12
            } else {
                0.0
            } - if checked { 0.28 } else { 0.0 };
            brush_paint(node, "background", bounds, shade).or_else(|| {
                let kind = node.standard_button_kind();
                let primary = node.boolean("primary", kind.is_none());
                let (base, foreground) = match kind {
                    Some(StandardButtonKind::Discard) => (
                        theme.role(Role::Danger),
                        if theme.is_light() {
                            UiColor(0xffffffff)
                        } else {
                            theme.text
                        },
                    ),
                    _ if !primary => (theme.role(Role::SecondaryButton), theme.text),
                    _ => (theme.button, theme.on_accent(theme.text)),
                };
                let flat = node.boolean(
                    "flat",
                    button_style == Some(ButtonStyle::Tool) && !node.boolean("primary", false),
                );
                (!flat || checked || hovered || pressed).then(|| {
                    button_text_color = foreground;
                    Paint::color(color(tint(base, shade)))
                })
            })
        };
        let radii = corner_radii(node, bounds);
        // A replacement background participates in normal frame preparation
        // and damage tracking, but paints before the label regardless of z/order.
        let artwork = ItemKind::ControlBackground
            .control_part()
            .filter(|part| part.accepts(node.kind))
            .and_then(|_| node.control_part_entry(ItemKind::ControlBackground));
        if let Some((index, child)) = artwork {
            if let Some(placed) = layout.child_at(index).filter(|placed| placed.visible) {
                path.push(index);
                let result = self.paint(child, placed, path, frame, false);
                path.pop();
                result?;
            }
        } else if let Some(background) = background {
            if radii == [0.0; 4] {
                rectangle::fill_surface(&mut self.canvas, bounds, radii, background);
            } else {
                let path = self.surface_paths.get(bounds, radii, 0.0);
                self.canvas.fill_path(path, &background);
            }
        }
        let image_scale = scale * layout.world_transform().max_scale();
        shadow::draw_inner(&mut self.canvas, node, bounds, radii, image_scale);
        if let Some((fraction, pending)) = surface.delay {
            let fraction = if checked { 1.0 } else { fraction };
            if fraction > 0.0 && layout.enabled {
                self.canvas.save();
                self.canvas.intersect_scissor(
                    bounds.x,
                    bounds.y,
                    bounds.width * fraction,
                    bounds.height,
                );
                let mut path = Path::new();
                append_rect(&mut path, bounds, radii);
                let tint = node
                    .color("progress-color")
                    .unwrap_or(theme.role(Role::DelayProgress));
                self.canvas.fill_path(&path, &Paint::color(color(tint)));
                self.canvas.restore();
            }
            self.needs_redraw |= pending && layout.enabled;
        }
        if let Some(size) = layout.dialog_title_font_size() {
            self.canvas.save();
            self.canvas.intersect_scissor(
                bounds.x,
                bounds.y,
                bounds.width,
                layout.dialog_title_height(node),
            );
            let result = controls::draw_title(
                &mut self.canvas,
                &self.text,
                node,
                bounds,
                node.color(Prop::COLOR).unwrap_or(theme.text),
                size,
                layout.dialog_title_lines(),
            );
            self.canvas.restore();
            result?;
        }
        if let Some(header) =
            group_header.filter(|header| header.width > 0.0 && header.height > 0.0)
        {
            self.canvas.save();
            self.canvas
                .intersect_scissor(header.x, header.y, header.width, header.height);
            let result = if surface.group == Some(true) {
                controls::expander_header(&mut self.canvas, &self.text, theme, node, header, layout)
            } else if node.group_checkable() {
                entry::toggle(&mut self.canvas, &self.text, theme, node, header, layout)
            } else {
                let foreground = if layout.enabled {
                    node.color(Prop::COLOR).unwrap_or(theme.text)
                } else {
                    theme.disabled_text
                };
                if let Some((size, lines)) = layout.group_title() {
                    controls::draw_title(
                        &mut self.canvas,
                        &self.text,
                        node,
                        header,
                        foreground,
                        size,
                        lines,
                    )
                } else {
                    let size = self.text.font_size(node);
                    self.text
                        .fill_text(
                            &mut self.canvas,
                            header.x,
                            header.y + ((header.height - size * 1.4) * 0.5).max(0.0),
                            node.text(Prop::TITLE).unwrap_or(""),
                            &self.text.paint_node(node, color(foreground), false),
                        )
                        .map(|_| ())
                        .map_err(|error| format!("group title drawing failed: {error}"))
                }
            };
            self.canvas.restore();
            result?;
        }
        let border = node
            .length(Prop::BORDER_WIDTH)
            .unwrap_or(
                if surface.frame_border
                    || group_header.is_some()
                    || field && theme.outlines_fields()
                {
                    1.0
                } else {
                    0.0
                },
            )
            .max(0.0)
            .min(bounds.width.min(bounds.height));
        if border > 0.0 {
            let path = self.surface_paths.get(bounds, radii, border);
            let paint = brush_paint(node, "border-color", bounds, 0.0)
                .unwrap_or_else(|| Paint::color(color(theme.role(Role::Border))));
            self.canvas.fill_path(path, &paint);
        }

        if surface.focus {
            let outline = if surface.invalid {
                theme.role(Role::Danger)
            } else {
                theme.focus
            };
            let mut paint = Paint::color(color(outline));
            paint.set_line_width(2.0);
            let mut path = Path::new();
            let focus = group_header.unwrap_or(bounds);
            append_rect(
                &mut path,
                focus.inset(2.0),
                corner_radii(node, focus).map(|r| (r - 2.0).max(0.0)),
            );
            self.canvas.stroke_path(&path, &paint);
        }

        Ok(button_text_color)
    }
    fn replay_table_header(
        &mut self,
        item: ItemRef<'_, '_>,
        path: &[usize],
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        let ItemRef { node, layout } = item;
        let PaintFrame { input, theme, .. } = frame;
        let table = layout.table.as_deref();
        if let (Some(header), Some(table)) = (&node.table_view().header, table) {
            let grip = input.table_resize_column(path);
            self.draw_table_header(frame, header, table, layout, |column| {
                (
                    input.table_column_hovered(path, column),
                    grip == Some(column),
                    node.list_view()
                        .selection
                        .as_ref()
                        .is_some_and(|view| view.columns().contains(&column)),
                )
            })?;
            if let Some(x) = input.table_column_move_marker(path, node, layout) {
                let marker = Rect::new(x - 1.0, table.header.y, 2.0, table.header.height)
                    .intersect(table.header)
                    .intersect(layout.clip);
                if marker.width > 0.0 && marker.height > 0.0 {
                    let mut path = Path::new();
                    path.rect(marker.x, marker.y, marker.width, marker.height);
                    self.canvas
                        .fill_path(&path, &Paint::color(color(theme.focus)));
                }
            }
        }
        Ok(())
    }
}
