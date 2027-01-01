//! Record instanced canvas layers, masks, and atlas draws.

use super::*;

impl crate::Canvas<WGPURenderer> {
    /// Replace only an untouched screen clear. A later pass loads the
    /// attachment produced by the scene instead of sampling a second image.
    #[doc(hidden)]
    pub fn take_opaque_background(&mut self, size: [u32; 2]) -> bool {
        use crate::renderer::CommandType;
        let state = self.state();
        if self.current_render_target != RenderTarget::Screen
            || self.width != size[0]
            || self.height != size[1]
            || state.alpha != 1.
            || state.composite_operation != crate::CompositeOperationState::default()
            || state.shadow_color.a != 0.
            || !self.layers.is_empty()
            || !self.clip_stack.is_empty()
            || self.clip_active()
            || state.scissor.radius != 0.
            || self.device_clip_boxes().into_iter().any(|b| b.is_some())
            || !self.commands.iter().all(|c| {
                matches!(
                    c.cmd_type,
                    CommandType::SetRenderTarget(RenderTarget::Screen)
                        | CommandType::ClearRect {
                            keep_clip: false,
                            ..
                        }
                )
            })
            || !self
                .commands
                .iter()
                .any(|c| matches!(c.cmd_type, CommandType::ClearRect { .. }))
        {
            return false;
        }
        if state.scissor.extent.is_some()
            && !self.device_scissor_bounds().is_some_and(|[x, y, w, h]| {
                x <= 0. && y <= 0. && x + w >= size[0] as f32 && y + h >= size[1] as f32
            })
        {
            return false;
        }
        self.commands.clear();
        true
    }

    /// A composited Canvas has already divided the paint by the visible
    /// area of its edge pixels. Round once after restoring that coverage.
    #[doc(hidden)]
    pub fn fill_fractional_canvas_layer(&mut self, path: &crate::Path, paint: &crate::Paint) {
        let start = self.commands.len();
        self.fill_path(path, paint);
        if let [command] = &mut self.commands[start..]
            && let crate::renderer::CommandType::ConvexFill { params } = &mut command.cmd_type
            && params.shader_type == ShaderType::FillImage
            && params.clip.is_none()
            && params.clip_mask.is_none()
        {
            params.resolve_canvas_coverage = true;
        }
    }

    /// Draw a single tinted image with the intermediate RGBA8 rounding
    /// of an isolated opacity layer. Keep the scissor outside the quantizer.
    #[doc(hidden)]
    pub fn fill_mask_layer(&mut self, path: &crate::Path, paint: &crate::Paint, opacity: f32) {
        let start = self.commands.len();
        let alpha = self.state().alpha;
        // A small or masked shape can use a coverage path instead of a
        // convex fill. Keep opacity on that path too.
        self.set_global_alpha(alpha * opacity);
        self.fill_path(path, paint);
        self.set_global_alpha(alpha);
        // Zero marks ordinary image draws. Retain their transparent tint
        // when a parent has already suppressed this layer.
        if alpha * opacity > 0.0
            && let [command] = &mut self.commands[start..]
            && let crate::renderer::CommandType::ConvexFill { params } = &mut command.cmd_type
            && matches!(params.shader_type, ShaderType::FillImage)
            && params.clip.is_none()
            && params.clip_mask.is_none()
            && let crate::PaintFlavor::Image { tint, .. } = &paint.flavor
        {
            params.inner_col = tint.premultiplied().to_array();
            // The final w component is padding for image transforms.
            params.paint_mat[11] = alpha * opacity;
        }
    }

    /// Ordered HUD markers. One instance replaces up to nine coverage
    /// quads and their palette entries. Validate the complete run first.
    #[doc(hidden)]
    pub fn draw_solid_instances(
        &mut self,
        bounds: [f32; 4],
        scale: f32,
        items: impl ExactSizeIterator<Item = ([f32; 4], [f32; 3])>,
    ) -> bool {
        use crate::renderer::{Command, CommandType};
        if items.len() == 0
            || self.unclipped_marker(bounds).is_none()
            || self.has_batch_root()
            || self.has_device_outline_clip()
            || atlas_topology() != wgpu::PrimitiveTopology::TriangleStrip
            || self.state().transform != crate::Transform2D([scale, 0., 0., scale, 0., 0.])
        {
            return false;
        }
        self.verts
            .resize(self.verts.len().next_multiple_of(3), Vertex::default());
        let first = self.verts.len();
        let mut command = Command::new(CommandType::Triangles {
            params: Params {
                atlas_instances: true,
                ..Default::default()
            },
        });
        self.verts.reserve(items.len() * 3);
        for ([l, t, r, b], [red, green, blue]) in items {
            self.verts.extend([
                Vertex::new(l.floor(), t.floor(), r.ceil(), b.ceil()),
                Vertex::new(l, t, r, b),
                Vertex::new(red, green, blue, scale),
            ]);
        }
        command.triangles_verts = Some((first, self.verts.len() - first));
        self.append_cmd(command);
        true
    }

    /// Append a pixel-aligned, premultiplied opacity tile to an ordered
    /// sprite run. Returns whether a new draw was needed, or None for the
    /// ordinary path painter when the current state cannot be represented.
    #[doc(hidden)]
    pub fn draw_atlas_instance(
        &mut self,
        image: ImageId,
        [x, y, w, h]: [f32; 4],
        [u, v]: [f32; 2],
        opacity: f32,
    ) -> Option<bool> {
        use crate::renderer::{Command, CommandType};
        let state = self.state();
        if self.current_render_target != RenderTarget::Screen
            || !self.clip_stack.is_empty()
            || self.commands_suppressed()
            || state.shadow_color.a != 0.0
            || state.transform != Transform2D::identity()
            || state.composite_operation != crate::CompositeOperationState::default()
            || !(0.0..=1.0).contains(&opacity)
            || ![x, y, w, h, u, v].into_iter().all(|n| n.fract() == 0.0)
        {
            return None;
        }
        let info = self.image_info(image).ok()?;
        if info.flags() != (crate::ImageFlags::PREMULTIPLIED | crate::ImageFlags::NEAREST)
            || info.format() != crate::PixelFormat::Rgba8
            || u < 0.
            || v < 0.
            || w <= 0.
            || h <= 0.
            || u + w > info.width() as f32
            || v + h > info.height() as f32
        {
            return None;
        }
        let scissor = state.scissor;
        let clip = scissor.as_rect(self.width as f32, self.height as f32)?;
        // Match fill_path_internal's pixel-centre blit at 1x. At other
        // scales, keep the entire texel and modulate its coverage below.
        let hard_clip = !self.device_pixel_coverage && self.device_px_ratio <= 1.0;
        let mut rect = crate::geometry::Rect::new(x, y, w, h);
        if hard_clip {
            rect = rect.intersection(&clip)?;
        }
        let [cx, cy, ex, ey] = if let Some([ex, ey]) = scissor.extent.filter(|_| !hard_clip) {
            [scissor.transform.0[4], scissor.transform.0[5], ex, ey]
        } else {
            [x + w * 0.5, y + h * 0.5, w * 0.5 + 1., h * 0.5 + 1.]
        };
        // Instances share the frame's existing vertex upload. Align once
        // per run so first_instance indexes a whole three-vector record.
        let data = [
            Vertex::new(rect.x, rect.y, rect.w, rect.h),
            Vertex::new(
                u - x,
                v - y,
                opacity * state.alpha,
                self.coverage_fringe().recip(),
            ),
            Vertex::new(cx, cy, ex, ey),
        ];
        if let Some(previous) = self.commands.last_mut()
            && previous.image == Some(image)
            && let CommandType::Triangles { params } = &previous.cmd_type
            && params.atlas_instances
            && let Some((start, count)) = &mut previous.triangles_verts
            && *start + *count == self.verts.len()
        {
            self.verts.extend(data);
            *count += data.len();
            return Some(false);
        }
        self.verts
            .resize(self.verts.len().next_multiple_of(3), Vertex::default());
        let mut cmd = Command::new(CommandType::Triangles {
            params: Params {
                atlas_instances: true,
                ..Default::default()
            },
        });
        cmd.image = Some(image);
        cmd.triangles_verts = Some((self.verts.len(), data.len()));
        self.append_cmd(cmd);
        self.verts.extend(data);
        Some(true)
    }
}
