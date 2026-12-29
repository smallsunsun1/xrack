use super::*;
impl Renderer {
    pub(super) fn replay_editor(
        &mut self,
        item: ItemRef<'_, '_>,
        mode: Editor,
        path: &[usize],
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        let PaintFrame { input, theme, .. } = frame;
        let ItemRef { node, layout } = item;
        let bounds = layout.bounds;
        let is_input = matches!(
            mode,
            Editor::Line
                | Editor::Area
                | Editor::Search
                | Editor::Cell { editing: true }
                | Editor::Combo { editable: true, .. }
        );
        let (area, value) = if let Editor::Combo { editable, open } = mode {
            let geometry =
                xrack_layout::ComboGeometry::for_control(node, bounds, layout.layout_direction);
            controls::combo(&mut self.canvas, &self.text, theme, item, &geometry, open)?;
            if !editable {
                return Ok(());
            }
            (
                geometry.entry,
                std::borrow::Cow::Borrowed(text_input_value(node)),
            )
        } else if matches!(mode, Editor::Search) {
            let geometry = xrack_layout::SearchGeometry::for_layout(layout);
            controls::search_icons(&mut self.canvas, theme, node, &geometry, layout.enabled);
            (
                geometry.entry,
                std::borrow::Cow::Borrowed(text_input_value(node)),
            )
        } else if matches!(mode, Editor::Spin) {
            let geometry = SpinGeometry::for_layout(layout, node);
            controls::spin_buttons(
                &mut self.canvas,
                &geometry,
                node,
                theme,
                layout.enabled && !node.boolean("read-only", false),
            );
            let value = if input.is_focused(path) {
                input.editor_value(node)
            } else {
                std::borrow::Cow::Owned(spin_text(node))
            };
            (geometry.text, value)
        } else if matches!(mode, Editor::Cell { editing: true }) {
            (bounds, input.editor_value(node))
        } else {
            (
                bounds,
                std::borrow::Cow::Borrowed(node.text(Prop::TEXT).unwrap_or("")),
            )
        };
        let editor = if is_input || spin_editable(node) {
            input.displayed_editor(node, path)
        } else {
            None
        };
        let completion = if matches!(mode, Editor::Combo { editable: true, .. }) && layout.enabled {
            input.combo_completion(node, path)
        } else {
            None
        };
        let entry = entry::EntryText {
            value: &value,
            editor,
            active: input.editor_active(path),
            scroll: input.text_scroll(path),
            direction: layout.layout_direction_override(),
            completion: completion
                .as_ref()
                .map(|candidate| (candidate.suffix(), layout.clip)),
        };
        // Text editing clips to the entry, which must not clip sibling control parts.
        self.canvas.save();
        let drawn = if matches!(mode, Editor::Area) {
            entry::draw_area(
                &mut self.canvas,
                crate::text::inline_images::InlinePainter {
                    text: &self.text,
                    images: &mut self.images,
                    scale: frame.scale,
                },
                theme,
                node,
                area,
                entry,
                layout.enabled,
            )
            .map(|()| false)
        } else {
            entry::draw(
                &mut self.canvas,
                &self.text,
                theme,
                node,
                area,
                entry,
                layout.enabled,
            )
        };
        self.canvas.restore();
        if drawn? {
            self.painted_combo_completion = completion;
        }

        Ok(())
    }
    pub(super) fn replay_caption(
        &mut self,
        item: ItemRef<'_, '_>,
        is_button: bool,
        button_text_color: UiColor,
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        let ItemRef { node, layout } = item;
        let bounds = layout.bounds;
        let item_delegate = node.is_item_delegate();
        let PaintFrame { theme, scale, .. } = frame;
        let button = is_button.then(|| ButtonContent::new(node));
        let text = button
            .as_ref()
            .map_or_else(|| button_text(node), |button| button.label);
        let text_color = if !layout.enabled {
            theme.disabled_text
        } else {
            node.color(Prop::COLOR).unwrap_or(button_text_color)
        };
        let mut area = button
            .as_ref()
            .map_or(bounds, |button| bounds.inset(button.padding));
        let mut label_font_size = self.text.font_size(node);
        let scaled_button = button.as_ref().filter(|_| self.text.text_scale() > 1.0);
        if let Some(button) = scaled_button {
            (area, label_font_size) = button.scaled_label_metrics(bounds, label_font_size);
        }
        let centered = is_button && !item_delegate;
        let right_aligned = is_button
            && !centered
            && layout.layout_direction == xrack_runtime::LayoutDirection::RightToLeft;
        let mut paint =
            self.text
                .paint_node_at_size(node, label_font_size, color(text_color), centered);
        if right_aligned {
            paint.set_text_align(xrack_painter::Align::Right);
        }
        let line_height = label_font_size * 1.4;
        let label_width = button
            .as_ref()
            .map_or(area.width, |button| button.label_width(area, line_height));
        let lines = self.text.lines(text, &paint, label_width);
        let visible_lines = scaled_button.map_or(lines.len(), |button| {
            let height = button.label_height(area, line_height);
            (((height + 0.01) / line_height) as usize).min(lines.len())
        });
        let last = (visible_lines > 0 && visible_lines < lines.len()).then(|| {
            let last = text[lines[visible_lines - 1].clone()].trim_end();
            let preview = format!("{last}…");
            xrack_layout::elide_to_width(&preview, label_width, |line| {
                self.text.advance_painted(line, &paint)
            })
            .into_owned()
        });
        let shown_line = |index: usize| {
            if index + 1 == visible_lines
                && let Some(last) = last.as_deref()
            {
                last
            } else {
                &text[lines[index].clone()]
            }
        };
        let (label, clip) = if let Some(button) = button.as_ref() {
            let width = if button.icon.is_some() {
                (0..visible_lines)
                    .map(|index| self.text.advance_painted(shown_line(index), &paint))
                    .fold(0.0_f32, f32::max)
            } else {
                label_width
            };
            let size = Size::new(width, line_height * visible_lines as f32);
            let clip = scaled_button.is_some() || size.height > area.height;
            let placed = button.place(area, size, line_height, centered, layout.layout_direction);
            if let (Some((image, _)), Some(bounds)) = (button.icon.as_ref(), placed.icon) {
                let mut display = DisplayList::new(self, layout.clip.intersect(bounds), scale);
                display.push(Primitive::Icon {
                    bounds,
                    asset: image,
                    enabled: layout.enabled,
                    tint: node
                        .boolean("colorize-icon", false)
                        .then(|| color(text_color)),
                    scale,
                });
                display.submit(self)?;
            }
            (placed.label, placed.icon.is_some() || clip)
        } else {
            (bounds, false)
        };
        if clip {
            self.canvas.save();
            self.canvas
                .intersect_scissor(label.x, label.y, label.width, label.height);
        }
        let x = if centered {
            label.x + label.width * 0.5
        } else if right_aligned {
            label.x + label.width
        } else {
            label.x
        };
        let result = {
            let mut display = DisplayList::new(self, layout.clip.intersect(label), scale);
            for i in 0..visible_lines {
                let y = label.y + i as f32 * line_height;
                if y >= label.y + label.height {
                    break;
                }
                display.push(Primitive::Text {
                    origin: Point { x, y },
                    text: shown_line(i),
                    paint: &paint,
                    cell_clip: None,
                    cell_fonts: None,
                });
            }
            display.submit(self)
        };
        if clip {
            self.canvas.restore();
        }
        result?;
        Ok(())
    }
}
