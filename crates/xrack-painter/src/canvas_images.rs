//! Allocate and update canvas images and record image and triangle draws.

use super::*;

impl<T> Canvas<T>
where
    T: Renderer,
{
    // Images

    /// Allocates an empty image with the provided domensions and format.
    pub fn create_image_empty(
        &mut self,
        width: usize,
        height: usize,
        format: PixelFormat,
        flags: ImageFlags,
    ) -> Result<ImageId, ErrorKind> {
        let info = ImageInfo::new(flags, width, height, format);

        self.images.alloc(&mut self.renderer, info)
    }

    /// Allocates an image that wraps the given backend-specific texture.
    /// Use this function to import native textures into the rendering of a scene
    /// with this painter.
    ///
    /// It is necessary to call `[Self::delete_image`] to free XRack painter specific
    /// book-keeping data structures, the underlying backend-specific texture memory
    /// will not be freed. It is the caller's responsible to delete it.
    ///
    /// With the OpenGL renderer, the texture must belong to the same OpenGL context,
    /// or in the browser, the same WebGL context as the canvas that the renderer draws into.
    pub fn create_image_from_native_texture(
        &mut self,
        texture: T::NativeTexture,
        info: ImageInfo,
    ) -> Result<ImageId, ErrorKind> {
        self.images
            .register_native_texture(&mut self.renderer, texture, info)
    }

    /// Allocates an image that wraps the given backend-specific texture.
    /// Use this function to import native textures marked as external into the
    /// rendering of a scene with this painter.
    ///
    /// It is necessary to call `[Self::delete_image`] to free XRack painter specific
    /// book-keeping data structures, the underlying backend-specific texture memory
    /// will not be freed. It is the caller's responsible to delete it.
    pub fn create_image_from_external_texture(
        &mut self,
        texture: T::ExternalTexture,
        info: ImageInfo,
    ) -> Result<ImageId, ErrorKind> {
        self.images
            .register_external_texture(&mut self.renderer, texture, info)
    }

    /// Creates image from specified image data.
    pub fn create_image<'a, S: Into<ImageSource<'a>>>(
        &mut self,
        src: S,
        flags: ImageFlags,
    ) -> Result<ImageId, ErrorKind> {
        let src = src.into();
        let size = src.dimensions();
        let id = self.create_image_empty(size.width, size.height, src.format(), flags)?;
        self.images.update(&mut self.renderer, id, src, 0, 0)?;
        Ok(id)
    }

    /// Returns the native texture of an image given its ID.
    pub fn get_native_texture(&self, id: ImageId) -> Result<T::NativeTexture, ErrorKind> {
        self.get_image(id)
            .ok_or(ErrorKind::ImageIdNotFound)
            .and_then(|image| self.renderer.get_native_texture(image))
    }

    /// Retrieves a reference to the image with the specified ID.
    pub fn get_image(&self, id: ImageId) -> Option<&T::Image> {
        if self.pending_image_deletions.contains(&id) {
            return None;
        }
        self.images.get(id)
    }

    /// Retrieves a mutable reference to the image with the specified ID.
    pub fn get_image_mut(&mut self, id: ImageId) -> Option<&mut T::Image> {
        if self.pending_image_deletions.contains(&id) {
            return None;
        }
        self.images.get_mut(id)
    }

    /// Resizes an image to the new provided dimensions.
    pub fn realloc_image(
        &mut self,
        id: ImageId,
        width: usize,
        height: usize,
        format: PixelFormat,
        flags: ImageFlags,
    ) -> Result<(), ErrorKind> {
        if self.pending_image_deletions.contains(&id) || self.transients.owns(id) {
            return Err(ErrorKind::ImageIdNotFound);
        }
        let info = ImageInfo::new(flags, width, height, format);
        self.images.realloc(&mut self.renderer, id, info)?;
        if let Some(plane) = self.clip_planes.get_mut(&RenderTarget::Image(id)) {
            plane.dirty = true;
        }
        Ok(())
    }

    /// Updates image data specified by image handle.
    pub fn update_image<'a, S: Into<ImageSource<'a>>>(
        &mut self,
        id: ImageId,
        src: S,
        x: usize,
        y: usize,
    ) -> Result<(), ErrorKind> {
        if self.pending_image_deletions.contains(&id) || self.transients.owns(id) {
            return Err(ErrorKind::ImageIdNotFound);
        }
        self.images.update(&mut self.renderer, id, src.into(), x, y)
    }

    /// Deletes an image at the next flush, after earlier commands are encoded.
    /// An open layer borrowing it as a mask or a blend backdrop keeps it
    /// through that layer's composite and the following flush. A layer's own
    /// store is the canvas's, not the caller's: it is left alone here and by
    /// [`realloc_image`](Self::realloc_image) and
    /// [`update_image`](Self::update_image).
    pub fn delete_image(&mut self, id: ImageId) {
        self.defer_image_deletion(id);
    }

    /// Returns image info
    pub fn image_info(&self, id: ImageId) -> Result<ImageInfo, ErrorKind> {
        if self.pending_image_deletions.contains(&id) {
            return Err(ErrorKind::ImageIdNotFound);
        }
        if let Some(info) = self.images.info(id) {
            Ok(info)
        } else {
            Err(ErrorKind::ImageIdNotFound)
        }
    }

    /// Returns the size in pixels of the image for the specified id.
    pub fn image_size(&self, id: ImageId) -> Result<(usize, usize), ErrorKind> {
        let info = self.image_info(id)?;
        Ok((info.width(), info.height()))
    }

    /// After a flush the renderer starts the next command stream on the
    /// screen target; if drawing is currently redirected (an open layer, or a
    /// caller-selected image target), the redirect must be re-issued so the
    /// next frame's commands keep landing where the canvas state says.
    pub(super) fn reissue_render_target_after_flush(&mut self) {
        if self.current_render_target != RenderTarget::Screen {
            self.append_cmd(Command::new(CommandType::SetRenderTarget(
                self.current_render_target,
            )));
        }
    }

    pub(super) fn render_unclipped_image_blit(
        &mut self,
        target_rect: &Rect,
        transform: &Transform2D,
        paint_flavor: &PaintFlavor,
    ) {
        self.reconcile_current_clip_plane();
        let scissor = self.state().scissor;

        let mut params = Params::new(
            &self.images,
            transform,
            paint_flavor,
            &GlyphTexture::default(),
            &scissor,
            0.,
            0.,
            -1.0,
        );
        params.shader_type = ShaderType::TextureCopyUnclipped;

        let mut cmd = Command::new(CommandType::Triangles { params });
        cmd.composite_operation = self.state().composite_operation;

        let x0 = target_rect.x;
        let y0 = target_rect.y;
        let x1 = x0 + target_rect.w;
        let y1 = y0 + target_rect.h;

        let (p0, p1) = (x0, y0);
        let (p2, p3) = (x1, y0);
        let (p4, p5) = (x1, y1);
        let (p6, p7) = (x0, y1);

        // Apply the same mapping from vertex coordinates to texture coordinates as in the fragment shader,
        // but now ahead of time.
        let mut to_texture_space_transform =
            Transform2D::scaling(1. / params.extent[0], 1. / params.extent[1]);
        to_texture_space_transform.premultiply(&Transform2D([
            params.paint_mat[0],
            params.paint_mat[1],
            params.paint_mat[4],
            params.paint_mat[5],
            params.paint_mat[8],
            params.paint_mat[9],
        ]));

        let (s0, t0) = to_texture_space_transform.transform_point(target_rect.x, target_rect.y);
        let (s1, t1) = to_texture_space_transform
            .transform_point(target_rect.x + target_rect.w, target_rect.y + target_rect.h);

        let verts = [
            Vertex::new(p0, p1, s0, t0),
            Vertex::new(p4, p5, s1, t1),
            Vertex::new(p2, p3, s1, t0),
            Vertex::new(p0, p1, s0, t0),
            Vertex::new(p6, p7, s0, t1),
            Vertex::new(p4, p5, s1, t1),
        ];

        if let &PaintFlavor::Image { id, .. } = paint_flavor {
            cmd.image = Some(id);
        }

        cmd.triangles_verts = Some((self.verts.len(), verts.len()));
        self.append_cmd(cmd);

        self.verts.extend_from_slice(&verts);
    }

    pub(super) fn draw_atlas_quads(
        &mut self,
        quads: Vec<Quad>,
        transform: Transform2D,
        paint: &PaintFlavor,
        texture: GlyphTexture,
    ) {
        let [xx, xy, yx, yy, _, _] = transform.0;
        let compact = matches!(paint, PaintFlavor::Color(_))
            && quads.len() >= 64
            && matches!(texture, GlyphTexture::AlphaMask(_))
            && self.current_render_target == RenderTarget::Screen
            && xy == 0.
            && yx == 0.
            && xx > 0.
            && yy > 0.
            && self.renderer.accepts_glyph_instances();
        let batch = QuadBatch {
            quads,
            swapped: Vec::new(),
            transform,
        };
        // Resolving a rotated scissor against another clip can move the
        // entire clip stack to the stencil. An offscreen bitmap glyph must
        // not change how subsequent visible selection edges are covered.
        if self.device_pixel_coverage && !self.clip_stack.is_empty() {
            let bounds = batch.bounds();
            let (width, height) = self.render_target_size();
            if bounds.maxx <= 0.0
                || bounds.maxy <= 0.0
                || bounds.minx >= width
                || bounds.miny >= height
            {
                return;
            }
        }
        if self.renderer.accepts_quads() || compact {
            self.record_quads(batch, paint, texture, compact);
        } else {
            let vertices = Self::quad_vertices(&batch.quads, &batch.swapped, transform);
            self.render_triangles(&vertices, &transform, paint, texture);
        }
    }

    fn record_quads(
        &mut self,
        batch: QuadBatch,
        paint: &PaintFlavor,
        texture: GlyphTexture,
        compact: bool,
    ) {
        if batch.quads.is_empty() {
            return;
        }
        self.reconcile_current_clip_plane();
        // Keep clip generation and mask allocation on the recording side.
        // Most glyph runs do not need device-space bounds at all.
        let clip = self.draw_clip(|| batch.bounds(), None);
        let mut cmd = self.triangle_command(&batch.transform, paint, texture, &clip);
        if compact && let CommandType::Triangles { params } = &mut cmd.cmd_type {
            params.glyph_instances = true;
        }
        if self.renderer.accepts_quads() {
            cmd.quads = Some(Box::new(batch));
        } else {
            batch.emit(&mut cmd, &mut self.verts);
        }
        self.append_cmd(cmd);
    }

    /// Draw image quads sharing one texture. A swapped quad samples its horizontal
    /// texture coordinate along Y and its vertical coordinate along X. Missing
    /// entries in `swapped` use the ordinary texture axes. A texture with
    /// [`ImageFlags::PREMULTIPLIED`] already contains associated RGB.
    pub fn draw_image_quads(&mut self, image: ImageId, quads: &[text::Quad], swapped: &[bool]) {
        let transform = self.state().transform;
        let mut paint = Paint::color(Color::white()).flavor;
        paint.mul_alpha(self.state().alpha);
        // A pair of opposite corners fully specifies a non-transposed,
        // axis-aligned sprite. Preserve the existing diagonal and blend order.
        let [xx, xy, yx, yy, _, _] = transform.0;
        let compact = quads.len() >= 64
            && self.current_render_target == RenderTarget::Screen
            && xy == 0.
            && yx == 0.
            && xx > 0.
            && yy > 0.
            && self.renderer.accepts_color_instances()
            && !swapped.iter().any(|v| *v)
            && self
                .image_info(image)
                .is_ok_and(|info| info.is_nearest_atlas());
        if self.renderer.accepts_quads() || compact {
            return self.record_quads(
                QuadBatch {
                    quads: quads.to_vec(),
                    swapped: swapped.to_vec(),
                    transform,
                },
                &paint,
                GlyphTexture::ColorTexture(image),
                compact,
            );
        }
        let verts = Self::quad_vertices(quads, swapped, transform);
        self.render_triangles(
            &verts,
            &transform,
            &paint,
            GlyphTexture::ColorTexture(image),
        );
    }

    fn quad_vertices(
        quads: &[text::Quad],
        swapped: &[bool],
        transform: Transform2D,
    ) -> Vec<Vertex> {
        let mut verts = Vec::with_capacity(quads.len() * 6);
        QuadBatch::append(&mut verts, quads, swapped, transform);
        verts
    }

    pub(super) fn render_triangles(
        &mut self,
        verts: &[Vertex],
        transform: &Transform2D,
        paint_flavor: &PaintFlavor,
        glyph_texture: GlyphTexture,
    ) {
        self.reconcile_current_clip_plane();
        let clip = self.draw_clip(
            || {
                verts
                    .iter()
                    .fold(Bounds::default(), |bounds, vertex| Bounds {
                        minx: bounds.minx.min(vertex.x),
                        miny: bounds.miny.min(vertex.y),
                        maxx: bounds.maxx.max(vertex.x),
                        maxy: bounds.maxy.max(vertex.y),
                    })
            },
            None,
        );
        self.render_triangles_clipped(verts, transform, paint_flavor, glyph_texture, &clip);
    }

    /// Draw an image whose premultiplied pixels include the coverage in a rendered mask.
    /// Divide out that coverage before blending into a layer clipped at presentation.
    #[doc(hidden)]
    pub fn draw_coverage_normalized_image(
        &mut self,
        image: ImageId,
        bounds: [f32; 4],
        placement: [f32; 4],
        coverage: ImageId,
        origin: [f32; 2],
    ) {
        let Some(info) = self.images.info(coverage) else {
            return;
        };
        let size = [info.width() as f32, info.height() as f32];
        let [x, y, width, height] = bounds;
        let [px, py, pw, ph] = placement;
        let bounds = Bounds {
            minx: x,
            miny: y,
            maxx: x + width,
            maxy: y + height,
        };
        let paint = Paint::image(image, px, py, pw, ph, 0.0, 1.0);
        let verts = [
            Vertex::new(x, y, 0.5, 1.0),
            Vertex::new(x + width, y + height, 0.5, 1.0),
            Vertex::new(x + width, y, 0.5, 1.0),
            Vertex::new(x, y, 0.5, 1.0),
            Vertex::new(x, y + height, 0.5, 1.0),
            Vertex::new(x + width, y + height, 0.5, 1.0),
        ];
        let mut clip = self.draw_clip(|| bounds, None);
        clip.mask = Some(MaskCoverage {
            image: coverage,
            origin,
            size,
            texel: size.map(f32::recip),
            hard: false,
            normalize: true,
        });
        self.render_triangles_clipped(
            &verts,
            &Transform2D::identity(),
            &paint.flavor,
            GlyphTexture::None,
            &clip,
        );
    }

    pub(super) fn render_triangles_clipped(
        &mut self,
        verts: &[Vertex],
        transform: &Transform2D,
        paint_flavor: &PaintFlavor,
        glyph_texture: GlyphTexture,
        clip: &DrawClip,
    ) {
        let mut cmd = self.triangle_command(transform, paint_flavor, glyph_texture, clip);
        cmd.triangles_verts = Some((self.verts.len(), verts.len()));
        self.append_cmd(cmd);

        self.verts.extend_from_slice(verts);
    }

    pub(super) fn triangle_command(
        &mut self,
        transform: &Transform2D,
        paint_flavor: &PaintFlavor,
        glyph_texture: GlyphTexture,
        clip: &DrawClip,
    ) -> Command {
        let params = Params::new(
            &self.images,
            transform,
            paint_flavor,
            &glyph_texture,
            &clip.scissor,
            1.0,
            self.coverage_fringe(),
            -1.0,
        )
        .with_clip(clip);

        let mut cmd = Command::new(CommandType::Triangles { params });
        cmd.composite_operation = self.state().composite_operation;
        cmd.glyph_texture = glyph_texture;

        if let &PaintFlavor::Image { id, .. } = paint_flavor {
            cmd.image = Some(id);
        } else if let Some(paint::GradientColors::MultiStop { stops }) =
            paint_flavor.gradient_colors()
        {
            cmd.image = self
                .gradients
                .lookup_or_add(stops, &mut self.images, &mut self.renderer)
                .ok();
        }

        cmd
    }
}

impl QuadBatch {
    pub(super) fn bounds(&self) -> Bounds {
        Bounds::from_points(
            self.quads
                .iter()
                .flat_map(|q| [(q.x0, q.y0), (q.x1, q.y0), (q.x1, q.y1), (q.x0, q.y1)])
                .map(|(x, y)| self.transform.transform_point(x, y)),
        )
    }
    pub(super) fn append(
        verts: &mut Vec<Vertex>,
        quads: &[Quad],
        swapped: &[bool],
        transform: Transform2D,
    ) {
        for (quad, swap) in quads
            .iter()
            .zip(swapped.iter().copied().chain(std::iter::repeat(false)))
        {
            let (tl_x, tl_y) = transform.transform_point(quad.x0, quad.y0);
            let (tr_x, tr_y) = transform.transform_point(quad.x1, quad.y0);
            let (br_x, br_y) = transform.transform_point(quad.x1, quad.y1);
            let (bl_x, bl_y) = transform.transform_point(quad.x0, quad.y1);
            let (top_right_uv, bottom_left_uv) = if swap {
                ([quad.s0, quad.t1], [quad.s1, quad.t0])
            } else {
                ([quad.s1, quad.t0], [quad.s0, quad.t1])
            };
            let tl = Vertex::new(tl_x, tl_y, quad.s0, quad.t0);
            let tr = Vertex::new(tr_x, tr_y, top_right_uv[0], top_right_uv[1]);
            let br = Vertex::new(br_x, br_y, quad.s1, quad.t1);
            let bl = Vertex::new(bl_x, bl_y, bottom_left_uv[0], bottom_left_uv[1]);
            verts.extend_from_slice(&[tl, br, tr, tl, bl, br]);
        }
    }

    pub(super) fn emit(&self, cmd: &mut Command, verts: &mut Vec<Vertex>) {
        if matches!(&cmd.cmd_type,CommandType::Triangles{params} if params.glyph_instances) {
            // Two vertices form one instance. Padding belongs only to the
            // arena, so later ordinary draws retain their exact vertex ranges.
            if !verts.len().is_multiple_of(2) {
                verts.push(Vertex::default());
            }
            let first = verts.len();
            verts.reserve(self.quads.len() * 2);
            for q in &self.quads {
                let (x0, y0) = self.transform.transform_point(q.x0, q.y0);
                let (x1, y1) = self.transform.transform_point(q.x1, q.y1);
                verts.push(Vertex::new(x0, y0, q.s0, q.t0));
                verts.push(Vertex::new(x1, y1, q.s1, q.t1));
            }
            cmd.triangles_verts = Some((first, verts.len() - first));
        } else {
            let first = verts.len();
            verts.reserve(self.quads.len() * 6);
            Self::append(verts, &self.quads, &self.swapped, self.transform);
            cmd.triangles_verts = Some((first, verts.len() - first));
        }
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn expand(commands: &mut [Command], verts: &mut Vec<Vertex>) -> usize {
        let mut total = 0;
        for cmd in commands {
            if let Some(batch) = cmd.quads.take() {
                total += batch.quads.len();
                batch.emit(cmd, verts);
            }
        }
        total
    }
}
