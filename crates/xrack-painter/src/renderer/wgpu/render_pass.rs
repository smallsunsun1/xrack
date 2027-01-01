//! Manage render attachments, clipping, stencil lifetime, and draw submission.

use super::*;

fn create_stencil(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Stencil buffer"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Stencil8,
        view_formats: &[],
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
    })
}

impl StencilUse {
    pub(super) fn of(command: &crate::renderer::Command) -> Self {
        use crate::renderer::CommandType;
        match command.cmd_type {
            CommandType::SetRenderTarget(_)
            | CommandType::RenderFilteredImage { .. }
            | CommandType::StartBlur { .. } => Self::PassEnd,
            // A blur's draw back is a fill: concave, or under the clip plane,
            // it takes the stencil as any fill does.
            CommandType::FinishBlur { stencil_params, .. } => {
                if stencil_params.is_some() || command.clip_active {
                    Self::Used
                } else {
                    Self::Unused
                }
            }
            CommandType::ClipReset { visible: true } => Self::Arms,
            CommandType::ClipReset { visible: false } => Self::Disarms,
            CommandType::ClipFill
            | CommandType::ConcaveFill { .. }
            | CommandType::StencilStroke { .. } => Self::Used,
            // Without a clip plane the stencil is zero wherever no fill is
            // counting winding, and a pass begins by clearing it: the clear's
            // own stencil clear has nothing left to do.
            CommandType::ClearRect { keep_clip, .. } => {
                if keep_clip {
                    Self::Used
                } else {
                    Self::Unused
                }
            }
            CommandType::ConvexFill { .. }
            | CommandType::Stroke { .. }
            | CommandType::Triangles { .. } => {
                if command.clip_active {
                    Self::Used
                } else {
                    Self::Unused
                }
            }
        }
    }

    /// Whether the commands of `uses` up to the end of their pass test or
    /// write the stencil, and whether a clip plane is armed when they are
    /// done, `armed` saying whether one is before them.
    pub(super) fn ahead(uses: &[Self], mut armed: bool) -> (bool, bool) {
        let mut used = false;
        for &stencil_use in uses {
            match stencil_use {
                Self::PassEnd => break,
                Self::Unused => {}
                Self::Used => used = true,
                Self::Arms => (used, armed) = (true, true),
                Self::Disarms => (used, armed) = (true, false),
            }
        }
        (used, armed)
    }
}

impl<'a> RenderPassBuilder<'a> {
    pub(super) fn new(
        device: wgpu::Device,
        frame: FrameEncoder<'a>,
        screen_surface_format: wgpu::TextureFormat,
        screen_view: [f32; 2],
        viewport_bind_groups: &'a mut ViewportBindGroups,
        flush_count: u64,
        screen_stencil: &'a mut TargetStencil,
        stencil_buffer_for_textures: &'a mut HashMap<wgpu::Texture, TargetStencil>,
        stencil_uses: Vec<StencilUse>,
        texture_view: wgpu::TextureView,
        vertex_buffer: wgpu::Buffer,
        fan_indices: wgpu::Buffer,
    ) -> Self {
        let viewport_bind_group = viewport_bind_groups.get(&device, screen_view, flush_count);
        Self {
            device: device.clone(),
            frame,
            surface_view: texture_view.clone(),
            surface_format: screen_surface_format,
            texture_view,
            stencil_buffer: None,
            stencil_target: StencilTarget::Screen,
            viewport: screen_view,
            vertex_buffer,
            vertex_base: 0,
            index_base: 0,
            fan_indices,
            rendering_to_texture: false,
            viewport_bind_groups,
            flush_count,
            rpass: None,
            pending_load: None,
            screen_stencil,
            screen_view,
            screen_surface_format,
            stencil_buffer_for_textures,
            stencil_uses,
            command_index: 0,
            subtree: None,
            scroll: None,
            viewport_bind_group,
            current_pipeline_state: None,
            current_stencil_reference: None,
            current_bound_offset: None,
            current_clip_bounds: None,
            clip_bounds: None,
        }
    }

    pub(super) fn finish(mut self) -> (wgpu::CommandEncoder, Vec<u32>) {
        self.end_pass();
        self.frame.seal()
    }

    /// Ends the current target's pass. One that no draw began is begun here
    /// only if it clears, which has to happen without a draw too.
    fn end_pass(&mut self) {
        if matches!(self.pending_load, Some(wgpu::LoadOp::Clear(_))) {
            self.ensure_pass();
        }
        self.pending_load = None;
        drop(self.rpass.take());
    }

    /// Scissors the target's draws to the pixels `command`'s clip leaves
    /// them, or to the whole target again.
    pub(super) fn set_clip_bounds(&mut self, command: &crate::renderer::Command) {
        self.clip_bounds = command.clip_bounds([self.viewport[0] as u32, self.viewport[1] as u32]);
        if self.rpass.is_some() {
            self.apply_clip_bounds();
        }
    }

    #[expect(
        clippy::expect_used,
        reason = "A clip bound is applied inside an active render pass."
    )]
    fn apply_clip_bounds(&mut self) {
        if self.current_clip_bounds == self.clip_bounds {
            return;
        }
        self.current_clip_bounds = self.clip_bounds;
        let (width, height) = (self.viewport[0] as u32, self.viewport[1] as u32);
        let [x, y, w, h] = self.clip_bounds.unwrap_or([0, 0, width, height]);
        // An image target stores its rows bottom up.
        let y = if self.rendering_to_texture {
            height - (y + h)
        } else {
            y
        };
        self.rpass
            .as_mut()
            .expect("A clip bound is applied inside an active render pass.")
            .set_scissor_rect(x, y, w, h);
    }

    fn set_viewport(&mut self, viewport: [f32; 2]) {
        if self.viewport == viewport {
            return;
        }
        self.viewport = viewport;
        self.viewport_bind_group =
            self.viewport_bind_groups
                .get(&self.device, viewport, self.flush_count);
    }

    pub(super) fn create_binding_resource_and_sampler(
        device: &wgpu::Device,
        images: &ImageStore<Image>,
        image: Option<&ImageId>,
        empty_texture_view: &wgpu::TextureView,
        sampler_cache: &RefCell<HashMap<crate::ImageFlags, wgpu::Sampler>>,
    ) -> (OwnedBindingResource, wgpu::Sampler) {
        let flags = image
            .and_then(|image_id| images.get(*image_id).map(|img| img.info.flags()))
            .unwrap_or_else(crate::ImageFlags::empty);

        let filter_mode = if flags.contains(crate::ImageFlags::NEAREST) {
            wgpu::FilterMode::Nearest
        } else {
            wgpu::FilterMode::Linear
        };

        let sampler = sampler_cache
            .borrow_mut()
            .entry(flags & SAMPLER_FLAGS)
            .or_insert_with(|| {
                device.create_sampler(&wgpu::SamplerDescriptor {
                    address_mode_u: if flags.contains(crate::ImageFlags::REPEAT_X) {
                        wgpu::AddressMode::Repeat
                    } else {
                        wgpu::AddressMode::ClampToEdge
                    },
                    address_mode_v: if flags.contains(crate::ImageFlags::REPEAT_Y) {
                        wgpu::AddressMode::Repeat
                    } else {
                        wgpu::AddressMode::ClampToEdge
                    },
                    address_mode_w: wgpu::AddressMode::ClampToEdge,
                    mag_filter: filter_mode,
                    min_filter: filter_mode,
                    // Across the levels the way OpenGL's LINEAR_MIPMAP_LINEAR
                    // and NEAREST_MIPMAP_NEAREST go; a single-level image
                    // has nothing to filter between.
                    mipmap_filter: match (
                        flags.contains(crate::ImageFlags::GENERATE_MIPMAPS),
                        filter_mode,
                    ) {
                        (true, wgpu::FilterMode::Linear) => wgpu::MipmapFilterMode::Linear,
                        _ => wgpu::MipmapFilterMode::Nearest,
                    },
                    ..Default::default()
                })
            })
            .clone();

        let binding_resource = image
            .and_then(|image_id| {
                images.get(*image_id).map(|img| match &img.texture {
                    Texture::Internal(texture) => {
                        OwnedBindingResource::TextureView(texture.create_view(&Default::default()))
                    }
                    Texture::External(texture) => {
                        OwnedBindingResource::ExternalTexture(texture.clone())
                    }
                })
            })
            .unwrap_or_else(|| OwnedBindingResource::TextureView(empty_texture_view.clone()));

        (binding_resource, sampler)
    }

    fn set_render_target_texture(
        &mut self,
        texture: &wgpu::Texture,
        stencil_target: StencilTarget,
        load: wgpu::LoadOp<wgpu::Color>,
    ) {
        self.end_pass();
        self.texture_view = texture.create_view(&base_level());
        self.set_viewport([texture.width() as f32, texture.height() as f32]);
        self.stencil_target = stencil_target;
        self.surface_format = texture.format();
        self.rendering_to_texture = true;

        self.defer_pass(load);
    }

    #[expect(
        clippy::expect_used,
        reason = "Recorded render targets remain in the image store until submission."
    )]
    pub(super) fn set_render_target_image(
        &mut self,
        images: &ImageStore<Image>,
        image_id: ImageId,
        load: wgpu::LoadOp<wgpu::Color>,
    ) {
        let image = images
            .get(image_id)
            .expect("Recorded render targets remain in the image store until submission.");

        if let Texture::Internal(texture) = &image.texture {
            let texture = texture.clone();
            self.set_render_target_texture(&texture, StencilTarget::Image(texture.clone()), load);
        }
    }

    #[expect(
        clippy::expect_used,
        reason = "Recorded filter targets remain in the image store until submission."
    )]
    pub(super) fn set_filter_target_image(
        &mut self,
        images: &ImageStore<Image>,
        image_id: ImageId,
        load: wgpu::LoadOp<wgpu::Color>,
    ) {
        let image = images
            .get(image_id)
            .expect("Recorded filter targets remain in the image store until submission.");
        if let Texture::Internal(texture) = &image.texture {
            self.set_render_target_texture(texture, StencilTarget::None, load);
        }
    }

    pub(super) fn set_render_target_screen(&mut self) {
        self.end_pass();
        self.texture_view = self.surface_view.clone();
        self.stencil_target = StencilTarget::Screen;
        self.set_viewport(self.screen_view);
        self.surface_format = self.screen_surface_format;
        self.rendering_to_texture = false;

        self.defer_pass(wgpu::LoadOp::Load);
    }

    /// Ends the current target's pass - beginning one that only clears, so
    /// that the clear lands first - for work the encoder records outside a
    /// pass; the next draw on the target begins another.
    pub(super) fn end_render_pass(&mut self) -> &mut wgpu::CommandEncoder {
        self.end_pass();
        self.defer_pass(wgpu::LoadOp::Load);
        &mut self.frame.encoder
    }

    /// Leaves the pass on the target just set to the first draw into it.
    fn defer_pass(&mut self, load: wgpu::LoadOp<wgpu::Color>) {
        // A new render pass resets state, so nothing set on the previous one still counts.
        self.current_pipeline_state = None;
        self.current_stencil_reference = None;
        self.current_bound_offset = None;
        self.current_clip_bounds = None;
        self.clip_bounds = None;
        self.pending_load = Some(load);
    }

    /// Makes a clear of the rect `verts` outline to `color` (what its quad
    /// writes) the load op of the current target's pass, if no draw has
    /// begun the pass and the rect covers the target; returns whether it did.
    pub(super) fn clear_on_load(
        &mut self,
        verts: &[crate::renderer::Vertex],
        [r, g, b, a]: [f32; 4],
    ) -> bool {
        if self.rpass.is_some() {
            return false;
        }
        if !covers_target(verts, self.viewport) {
            return false;
        }
        self.pending_load = Some(wgpu::LoadOp::Clear(wgpu::Color {
            r: r.into(),
            g: g.into(),
            b: b.into(),
            a: a.into(),
        }));
        true
    }

    pub(super) fn select_geometry(&mut self, binding: Option<&subtree::Binding>) {
        let changed = self.subtree.as_ref().map(|b| b.instance) != binding.map(|b| b.instance);
        if changed {
            self.subtree = binding.cloned();
            self.bind_geometry();
        } else if let (Some(active), Some(current)) = (&mut self.subtree, binding) {
            active.joined = current.joined;
        }
    }

    fn bind_geometry(&mut self) {
        let Some(pass) = self.rpass.as_mut() else {
            return;
        };
        if let Some(root) = self.subtree.as_ref() {
            let first = u64::from(root.positions.unwrap_or_default()) * 24;
            pass.set_vertex_buffer(0, root.buffer.slice(first..root.index_base));
            let offset = self.vertex_base + root.instance;
            if root.positions.is_some() {
                pass.set_vertex_buffer(1, self.vertex_buffer.slice(offset..));
            } else {
                pass.set_vertex_buffer(1, self.vertex_buffer.slice(offset..offset + 32));
            }
            if let Some(start) = root.color_base {
                pass.set_vertex_buffer(2, root.buffer.slice(start..));
            }
            if root.index_base < root.buffer.size() {
                pass.set_index_buffer(
                    root.buffer
                        .slice(root.index_base..root.color_base.unwrap_or(root.buffer.size())),
                    wgpu::IndexFormat::Uint32,
                );
            }
        } else {
            pass.set_vertex_buffer(0, self.vertex_buffer.slice(self.vertex_base..));
            pass.set_index_buffer(
                self.fan_indices.slice(self.index_base..),
                wgpu::IndexFormat::Uint32,
            );
        }
    }

    /// Begins the current target's pass unless a draw already has.
    pub(super) fn ensure_pass(&mut self) {
        if self.rpass.is_some() {
            return;
        }
        let load = self.pending_load.take().unwrap_or(wgpu::LoadOp::Load);
        self.frame.begin_pass();
        let stencil = self.stencil_for_pass();
        self.stencil_buffer = stencil.as_ref().map(|(texture, _)| texture.clone());
        let stencil_view = stencil
            .as_ref()
            .map(|(texture, ops)| (texture.create_view(&Default::default()), *ops));

        let mut rpass = crate::renderer::timing::render(
            &mut self.frame.encoder,
            &wgpu::RenderPassDescriptor {
                label: Some(if self.surface_view == self.texture_view {
                    "UI canvas"
                } else {
                    "UI offscreen layer"
                }),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.texture_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: stencil_view.as_ref().map(|(view, ops)| {
                    wgpu::RenderPassDepthStencilAttachment {
                        view,
                        depth_ops: None,
                        stencil_ops: Some(*ops),
                    }
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            },
        );
        rpass.set_vertex_buffer(0, self.vertex_buffer.slice(self.vertex_base..));
        rpass.set_index_buffer(
            self.fan_indices.slice(self.index_base..),
            wgpu::IndexFormat::Uint32,
        );
        rpass.set_viewport(0., 0., self.viewport[0], self.viewport[1], 0., 0.);
        rpass.set_bind_group(0, &self.viewport_bind_group, &[]);
        self.rpass = Some(rpass.forget_lifetime());
        if self.subtree.is_some() {
            self.bind_geometry();
        }
        self.apply_clip_bounds();
    }

    /// The stencil the pass about to begin attaches, and how. A pass that
    /// draws nothing testing or writing it attaches none: on a tiler a
    /// stencil attachment costs tile memory, and the target keeps any clip
    /// plane in its texture for a later pass. A pass that does attach one
    /// clears it on load unless a clip plane is armed when it begins, and
    /// discards it on store unless one is armed when it ends, so that on a
    /// tiler the stencil is neither read from memory nor written back.
    fn stencil_for_pass(&mut self) -> Option<(wgpu::Texture, wgpu::Operations<u32>)> {
        let (state, width, height) = match &self.stencil_target {
            StencilTarget::None => return None,
            StencilTarget::Screen => (
                &mut *self.screen_stencil,
                self.screen_view[0] as u32,
                self.screen_view[1] as u32,
            ),
            StencilTarget::Image(texture) => (
                self.stencil_buffer_for_textures
                    .entry(texture.clone())
                    .or_default(),
                texture.width(),
                texture.height(),
            ),
        };
        let armed = state.clip_armed;
        let ahead = self
            .stencil_uses
            .get(self.command_index..)
            .unwrap_or_default();
        let (used, armed_at_end) = StencilUse::ahead(ahead, armed);
        if !used {
            return None;
        }
        state.clip_armed = armed_at_end;
        let texture = state
            .texture
            .get_or_insert_with(|| create_stencil(&self.device, width, height))
            .clone();
        let ops = wgpu::Operations {
            load: if armed {
                wgpu::LoadOp::Load
            } else {
                wgpu::LoadOp::Clear(0)
            },
            store: if armed_at_end {
                wgpu::StoreOp::Store
            } else {
                wgpu::StoreOp::Discard
            },
        };
        Some((texture, ops))
    }

    #[expect(
        clippy::expect_used,
        reason = "A draw is recorded after the GPU render pass has begun."
    )]
    pub(super) fn draw(&mut self, vertices: std::ops::Range<u32>) {
        self.ensure_pass();
        let pass = self
            .rpass
            .as_mut()
            .expect("A draw is recorded after the GPU render pass has begun.");
        if let Some(scroll) = &mut self.scroll
            && scroll
                .draws
                .last()
                .is_some_and(|(index, _, _)| *index == self.command_index)
            && let Some((_, buffer, offset)) = scroll.draws.pop()
        {
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..vertices.len() as u32, offset..offset + 1);
            pass.set_vertex_buffer(0, self.vertex_buffer.slice(self.vertex_base..));
        } else {
            pass.draw(vertices, 0..1);
        }
    }

    #[expect(
        clippy::expect_used,
        reason = "The atlas pipeline is bound inside a render pass."
    )]
    pub(super) fn draw_instances(&mut self, range: std::ops::Range<u32>) {
        self.rpass.as_mut().expect("atlas render pass").draw(
            0..if atlas_topology() == wgpu::PrimitiveTopology::TriangleStrip {
                4
            } else {
                6
            },
            range,
        );
    }

    /// Draws the fan of `count` vertices whose triangles start at `first` in
    /// the frame's fan indices, and moves `first` past them.
    pub(super) fn draw_fan(&mut self, first: &mut u32, count: usize) {
        let end = *first + FanIndices::count(count);
        self.draw_indices(*first..end);
        *first = end;
    }

    #[expect(
        clippy::expect_used,
        reason = "The material setup has opened the indexed draw's render pass."
    )]
    pub(super) fn draw_indices(&mut self, range: std::ops::Range<u32>) {
        let base = self
            .subtree
            .as_ref()
            .and_then(|b| b.positions)
            .unwrap_or_default() as i32;
        self.rpass
            .as_mut()
            .expect("Indexed geometry is drawn inside an active render pass.")
            .draw_indexed(range, -base, 0..1);
    }

    /// Limits the open pass to `crop` - x, y, width and height in the
    /// target's texel rows - and says whether that leaves anything to draw.
    #[expect(
        clippy::expect_used,
        reason = "The clip is applied after the pass is prepared."
    )]
    pub(super) fn crop(&mut self, crop: Option<[u32; 4]>) -> bool {
        let Some([x, y, width, height]) = crop else {
            return true;
        };
        if width == 0 || height == 0 {
            return false;
        }
        self.ensure_pass();
        self.rpass
            .as_mut()
            .expect("The clip is applied after the pass is prepared.")
            .set_scissor_rect(x, y, width, height);
        true
    }
}
