use super::*;
impl Renderer {
    pub(super) fn replay_content(
        &mut self,
        item: ItemRef<'_, '_>,
        content: &Content,
        foreground: UiColor,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<(), String> {
        let ItemRef { node, layout } = item;
        let bounds = layout.bounds;
        let PaintFrame {
            theme,
            scale,
            input,
            ..
        } = frame;
        match *content {
            Content::Empty => {}
            Content::Drawing {
                ref commands,
                reused,
            } => {
                if crate::items::primitive::usable_rect(bounds) {
                    self.replay_node(commands, reused, bounds, scale)?;
                }
            }
            Content::Menu { active } => {
                controls::menu_header(&mut self.canvas, &self.text, theme, node, layout, active)?
            }
            Content::Video => {
                if let (Some(key), Some(frame)) = (node.media_key(), &node.media_view().frame) {
                    self.images.draw_video(
                        &mut self.canvas,
                        key,
                        frame,
                        bounds,
                        ImagePresentation::for_node(node, frame.size(), in_layout),
                    )?;
                }
            }
            Content::Image { animated } => self.replay_image(item, animated, in_layout, scale)?,
            Content::Tiles => self.paint_tile_map(node, layout)?,
            Content::Path => {
                self.draw_primitive(Primitive::Vector {
                    node,
                    layout,
                    scale,
                })?;
            }
            Content::Scene => {
                if !SCENE_3D_ENABLED {
                    return Err("SceneView3D requires the web-3d feature".into());
                }
                self.paint_scene3d(node, layout, path, frame)?;
            }
            Content::External => self.paint_custom(node, layout, path, scale)?,
            Content::Native => self.paint_native_item(node, layout, frame)?,
            Content::ColorPlane => controls::color_plane(&mut self.canvas, node, bounds),
            Content::Title => {
                let tint = if layout.enabled {
                    theme.text
                } else {
                    theme.disabled_text
                };
                controls::group_title(
                    &mut self.canvas,
                    &self.text,
                    node,
                    bounds,
                    tint,
                    layout.layout_direction,
                )?;
            }
            Content::Tabs { standalone } => {
                let selected = group_index(node);
                for (index, tab, page) in layout.children_in_paint_order(node) {
                    let Some(header) = page
                        .tab_header
                        .or_else(|| (standalone && page.visible).then_some(page.bounds))
                    else {
                        continue;
                    };
                    let clip = header.intersect(layout.clip).intersect(bounds);
                    if clip.width <= 0.0 || clip.height <= 0.0 {
                        continue;
                    }
                    path.push(index);
                    let result = self.paint_group(clip, tab.opacity(), |renderer| {
                        controls::tab(
                            &mut renderer.canvas,
                            &renderer.text,
                            theme,
                            header,
                            tab.text(if standalone { "text" } else { "title" })
                                .unwrap_or(""),
                            tab,
                            controls::TabAppearance {
                                selected: selected == Some(index),
                                enabled: page.enabled,
                                focused: input.is_focused(path),
                                close: page.tab_close,
                                close_hovered: input.tab_close_hovered(path),
                                direction: page.layout_direction,
                            },
                        )
                    });
                    path.pop();
                    result?;
                }
            }
            Content::Wheel { background } => {
                if let Some(wheel) = &layout.tumbler {
                    if background {
                        controls::tumbler_background(
                            &mut self.canvas,
                            theme,
                            wheel,
                            layout.enabled,
                        );
                    }
                    let input = Interaction::default();
                    let option_frame = PaintFrame {
                        input: &input,
                        transitions: None,
                        ..frame
                    };
                    for row in &wheel.rows {
                        if let Some((content, row_layout)) = row.content() {
                            self.paint(content, row_layout, &mut Vec::new(), option_frame, false)?;
                        } else {
                            controls::tumbler_row(
                                &mut self.canvas,
                                &self.text,
                                theme,
                                node,
                                row,
                                layout.enabled,
                            )?;
                        }
                    }
                }
            }
            Content::Calendar => {
                controls::calendar(
                    &mut self.canvas,
                    &self.text,
                    theme,
                    node,
                    &xrack_layout::CalendarGeometry::for_layout(node, layout),
                    layout.enabled,
                )?;
            }
            Content::Slider { active, preview } => {
                range::slider(&mut self.canvas, theme, node, layout, active, preview)
            }
            Content::Dial { active } => range::dial(
                &mut self.canvas,
                theme,
                node,
                bounds,
                layout.enabled,
                active,
            ),
            Content::Interval { preview } => {
                let active = Self::range_thumb_activity(path, input);
                range::interval(&mut self.canvas, theme, node, layout, active, preview);
            }
            Content::Progress { state, phase } => {
                self.needs_redraw |=
                    range::indicator(&mut self.canvas, theme, node, layout, state, phase)
            }
            Content::RowLabel => {
                controls::row_label(
                    &mut self.canvas,
                    &self.text,
                    node,
                    Rect::new(
                        bounds.x + 12.0,
                        bounds.y,
                        (bounds.width - 24.0).max(0.0),
                        bounds.height,
                    ),
                    node.text(Prop::TEXT)
                        .unwrap_or("")
                        .lines()
                        .next()
                        .unwrap_or(""),
                    if layout.enabled {
                        theme.text
                    } else {
                        theme.disabled_text
                    },
                    if self.text.text_scale() > 1.0 {
                        layout.layout_direction
                    } else {
                        xrack_runtime::LayoutDirection::LeftToRight
                    },
                )?;
            }
            Content::Toggle => {
                entry::toggle(&mut self.canvas, &self.text, theme, node, bounds, layout)?
            }
            Content::Editor(mode) => self.replay_editor(item, mode, path, frame)?,
            Content::Styled => {
                let focused = input
                    .focused
                    .as_ref()
                    .filter(|target| target.path == *path)
                    .and_then(xrack_layout::Target::text_link_index);
                let selection = input.displayed_editor(node, path).map_or(0..0, |editor| {
                    editor.selection(node.text(Prop::TEXT).unwrap_or_default())
                });
                styled_text::draw(
                    &mut self.canvas,
                    crate::text::inline_images::InlinePainter {
                        text: &self.text,
                        images: &mut self.images,
                        scale,
                    },
                    node,
                    layout,
                    frame,
                    focused,
                    selection,
                )?;
            }
            Content::Label => {
                self.paint_label(
                    node,
                    layout,
                    display_list::label_tint(node, layout, theme),
                    scale,
                )?;
            }
            Content::Text { button } => self.replay_caption(item, button, foreground, frame)?,
        }
        Ok(())
    }

    fn replay_image(
        &mut self,
        item: ItemRef<'_, '_>,
        animated: bool,
        in_layout: bool,
        scale: f32,
    ) -> Result<(), String> {
        let ItemRef { node, layout } = item;
        let bounds = layout.bounds;
        let image_scale = scale * layout.world_transform().max_scale();
        if let Some(texture) = node
            .image_texture_input()
            .and_then(|name| self.scene3d.item_color_texture(name))
        {
            let texture = self.viewport_display_texture(texture);
            let size = [texture.width(), texture.height()];
            let presentation = ImagePresentation::for_node(node, size, in_layout);
            if node.boolean("__canvas-image-coverage", false) {
                image::draw_canvas_image_coverage(&mut self.canvas, bounds, presentation);
            } else {
                image::draw_live_texture(
                    &mut self.canvas,
                    texture,
                    bounds,
                    presentation,
                    image::Colorize::from_value(node.properties.get(Prop::COLORIZE)),
                )?;
            }
        } else if let Some(image) = node.image_asset(Prop::SOURCE) {
            let image = if animated {
                image.frame(node.int("current-frame").unwrap_or_default().max(0) as usize)
            } else {
                image
            };
            let size = image.size();
            let presentation = ImagePresentation::for_node(node, size, in_layout);
            let presentation = image.sampling_region().map_or(presentation, |window| {
                presentation.with_sampling_window(size, window)
            });
            if node.boolean("__canvas-image-coverage", false) {
                image::draw_canvas_image_coverage(&mut self.canvas, bounds, presentation);
            } else {
                self.draw_primitive(Primitive::Image {
                    bounds,
                    clip: None,
                    quad: None,
                    asset: image,
                    presentation,
                    colorize: image::Colorize::from_value(node.properties.get(Prop::COLORIZE)),
                    scale: image_scale,
                })?;
            }
        }
        Ok(())
    }
}
