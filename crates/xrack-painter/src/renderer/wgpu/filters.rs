//! Encode separable and single-pass image filters.

use super::*;

impl FilterPass<'_, '_> {
    /// Points the pass builder back at `target`, the render target that was
    /// current before the filter drew into its own, and records it.
    fn restore_target(&mut self, target: RenderTarget) {
        *self.current_render_target = target;
        match target {
            RenderTarget::Screen => {
                self.render_pass_builder.set_render_target_screen();
            }
            RenderTarget::Image(image_id) => {
                self.render_pass_builder.set_render_target_image(
                    self.images,
                    image_id,
                    wgpu::LoadOp::Load,
                );
            }
        }
    }
}

/// A filter of two draws along the axes: the horizontal one, with the
/// parameters `axis_params(params, 0)` sets, into the command's reserved
/// transient scratch, then the vertical one, with `axis_params(params, 1)`,
/// from the scratch into `target_image`.
#[expect(
    clippy::expect_used,
    reason = "A recorded separable filter has a live source and a reserved scratch image."
)]
fn separable_filter(
    pass: &mut FilterPass<'_, '_>,
    command: crate::renderer::Command,
    target_image: ImageId,
    mut axis_params: impl FnMut(&mut Params, usize),
) {
    let FilterPass {
        images,
        current_render_target,
        render_pass_builder,
        pipeline_and_bindgroup_mapper,
    } = pass;
    let images: &ImageStore<Image> = images;
    let current_render_target: &mut RenderTarget = current_render_target;
    let render_pass_builder: &mut RenderPassBuilder<'_> = render_pass_builder;
    let pipeline_and_bindgroup_mapper: &mut CommandToPipelineAndBindGroupMapper =
        pipeline_and_bindgroup_mapper;
    let blend_state = blend_state(&command).into();

    let previous_render_target = *current_render_target;

    let source_image =
        images
            .get(command.image.expect(
                "A recorded separable filter has a live source and a reserved scratch image.",
            ))
            .expect("A recorded separable filter has a live source and a reserved scratch image.");

    let image_paint = crate::Paint::image(
        command
            .image
            .expect("A recorded separable filter has a live source and a reserved scratch image."),
        0.,
        0.,
        source_image.info.width() as _,
        source_image.info.height() as _,
        0.,
        1.,
    );

    let mut params = Params::new(
        images,
        &Default::default(),
        &image_paint.flavor,
        &Default::default(),
        &Scissor::default(),
        0.,
        0.,
        0.,
    );
    axis_params(&mut params, 0);
    params.image_blur_filter_direction = [1.0, 0.0];
    // The fused matrices ride parameters a filter draw leaves unused: an
    // alpha-only matrix before the filter is the `radius` flag on the first
    // draw, a matrix after it the `feather` flag and the matrix slots on
    // the second.
    params.radius = f32::from(u8::from(command.fused.source_alpha));

    let horizontal_buffer = command
        .filter_scratch
        .expect("a two-pass filter has a reserved scratch image");
    render_pass_builder.set_filter_target_image(
        images,
        horizontal_buffer,
        wgpu::LoadOp::Clear(wgpu::Color::default()),
    );

    if let Some((start, count)) = command.triangles_verts {
        pipeline_and_bindgroup_mapper.update_renderpass(
            render_pass_builder,
            blend_state,
            wgpu::PrimitiveTopology::TriangleList,
            StencilTest::Disabled,
            Some(wgpu::Face::Back),
            &params,
            images,
            command.image,
            command.glyph_texture,
        );
        render_pass_builder.draw(start as u32..(start + count) as u32);
    }

    render_pass_builder.set_filter_target_image(
        images,
        target_image,
        wgpu::LoadOp::Clear(wgpu::Color::default()),
    );

    axis_params(&mut params, 1);
    params.image_blur_filter_direction = [0.0, 1.0];
    // The horizontal draw stored premultiplied RGBA regardless of the source
    // image's format or premultiplication flag.
    params.tex_type = 0.0;
    params.radius = 0.0;
    if let Some(matrix) = command.fused.post_matrix {
        params.scissor_mat.copy_from_slice(&matrix[..12]);
        params.paint_mat[..8].copy_from_slice(&matrix[12..20]);
        params.feather = 1.0;
    }

    if let Some((start, count)) = command
        .triangles_verts
        .filter(|_| render_pass_builder.crop(command.crop))
    {
        pipeline_and_bindgroup_mapper.update_renderpass(
            render_pass_builder,
            blend_state,
            wgpu::PrimitiveTopology::TriangleList,
            StencilTest::Disabled,
            Some(wgpu::Face::Back),
            &params,
            images,
            Some(horizontal_buffer),
            command.glyph_texture,
        );
        render_pass_builder.draw(start as u32..(start + count) as u32);
    }

    pass.restore_target(previous_render_target);
}

/// Draws `src` of the render target the pass draws on over `target_image`:
/// see `CommandType::StartBlur`. Returns whether it drew.
pub(super) fn start_blur(
    pass: &mut FilterPass<'_, '_>,
    command: &crate::renderer::Command,
    reader: &mut RenderTargetReader,
    target_image: ImageId,
    src: [u32; 4],
    sigma: f32,
    sample_transform: Transform2D,
) -> bool {
    // The stencil plan ends the pass here (`StencilUse::PassEnd`), so the
    // pass ends whether the blur goes ahead or is skipped: a skipped blur
    // that left it open would have the draws after it run in a pass planned
    // only up to here, without the stencil they test or write.
    pass.render_pass_builder.end_render_pass();
    if pass.images.get(target_image).is_none() {
        return false;
    }
    let previous_render_target = *pass.current_render_target;
    // An image target is read where it is; the screen through a copy.
    let (source, size, flip_y) = match previous_render_target {
        RenderTarget::Image(id) => {
            let Some(Texture::Internal(texture)) = pass.images.get(id).map(|image| &image.texture)
            else {
                return false;
            };
            if !texture
                .usage()
                .contains(wgpu::TextureUsages::TEXTURE_BINDING)
            {
                reader.warn_skipped("the render target image can't be sampled");
                return false;
            }
            let size = [texture.width() as f32, texture.height() as f32];
            // A view, unlike the image, takes the default sampler, whatever
            // the image's flags: the taps clamp and the first halving
            // averages only through a linear, clamped lookup of the base level.
            let view = texture.create_view(&wgpu::TextureViewDescriptor {
                mip_level_count: Some(1),
                ..Default::default()
            });
            // An image target holds its rows bottom-up.
            (MainTexture::View(view), size, true)
        }
        RenderTarget::Screen => {
            let Some(view) = reader.copy_screen(pass.render_pass_builder, src) else {
                return false;
            };
            let size = view.texture().size();
            (
                MainTexture::View(view),
                [size.width as f32, size.height as f32],
                false,
            )
        }
    };
    let sample_transform = if flip_y {
        sample_transform * Transform2D([1.0, 0.0, 0.0, -1.0, 0.0, size[1]])
    } else {
        sample_transform
    };
    let params = Params::blur_axis(size, sigma, [1.0, 0.0], &sample_transform);

    pass.render_pass_builder.set_filter_target_image(
        pass.images,
        target_image,
        wgpu::LoadOp::Clear(wgpu::Color::default()),
    );
    if let Some((start, count)) = command.triangles_verts {
        pass.pipeline_and_bindgroup_mapper
            .update_renderpass_sampling(
                pass.render_pass_builder,
                blend_state(command).into(),
                wgpu::PrimitiveTopology::TriangleList,
                StencilTest::Disabled,
                None,
                &params,
                pass.images,
                source,
                GlyphTexture::None,
            );
        pass.render_pass_builder
            .draw(start as u32..(start + count) as u32);
    }
    pass.restore_target(previous_render_target);
    true
}

/// Two-pass Gaussian blur of `command.image` into `target_image`: horizontal
/// by `sigma[0]`, then vertical by `sigma[1]`. A degenerate sigma makes that
/// draw a copy.
pub(super) fn gaussian_blur_filter(
    pass: &mut FilterPass<'_, '_>,
    command: crate::renderer::Command,
    sigma: [f32; 2],
    target_image: ImageId,
) {
    separable_filter(pass, command, target_image, |params, axis| {
        params.shader_type = ShaderType::FilterImage;
        let (coeff, sigma) = crate::renderer::gaussian_blur_coefficients(sigma[axis]);
        params.image_blur_filter_coeff[..3].copy_from_slice(&coeff);
        params.image_blur_filter_sigma = sigma;
    });
}

/// Two-pass morphology of `command.image` into `target_image`: the
/// per-channel maximum (dilate) or minimum (erode) over `radius[0]` whole
/// pixels either side along x, then over `radius[1]` along y. The radius
/// rides the blur's sigma parameter and the operator its first coefficient.
pub(super) fn morphology_filter(
    pass: &mut FilterPass<'_, '_>,
    command: crate::renderer::Command,
    radius: [f32; 2],
    operator: crate::MorphologyOperator,
    target_image: ImageId,
) {
    separable_filter(pass, command, target_image, |params, axis| {
        params.shader_type = ShaderType::FilterImageMorphology;
        params.image_blur_filter_sigma = radius[axis];
        params.image_blur_filter_coeff[0] =
            f32::from(u8::from(operator == crate::MorphologyOperator::Dilate));
    });
}

/// Single-pass color-matrix filter: sample the source once and apply the 4x5
/// matrix. Mirrors `gaussian_blur_filter` but without the intermediate texture.
/// Runs a one-pass filter (color matrix, turbulence, transfer) over the
/// command's quad into `target_image`, sampling the command's image.
#[expect(
    clippy::expect_used,
    reason = "A recorded filter has live source and target images until submission."
)]
pub(super) fn single_pass_filter(
    pass: &mut FilterPass<'_, '_>,
    command: crate::renderer::Command,
    shader_type: ShaderType,
    slots: [f32; 20],
    target_image: ImageId,
) {
    let FilterPass {
        images,
        current_render_target,
        render_pass_builder,
        pipeline_and_bindgroup_mapper,
    } = pass;
    let images: &ImageStore<Image> = images;
    let current_render_target: &mut RenderTarget = current_render_target;
    let render_pass_builder: &mut RenderPassBuilder<'_> = render_pass_builder;
    let pipeline_and_bindgroup_mapper: &mut CommandToPipelineAndBindGroupMapper =
        pipeline_and_bindgroup_mapper;
    let blend_state = blend_state(&command).into();
    let previous_render_target = *current_render_target;

    let source_image = images
        .get(
            command
                .image
                .expect("A recorded filter has live source and target images until submission."),
        )
        .expect("A recorded filter has live source and target images until submission.");
    let image_paint = crate::Paint::image(
        command
            .image
            .expect("A recorded filter has live source and target images until submission."),
        0.,
        0.,
        source_image.info.width() as _,
        source_image.info.height() as _,
        0.,
        1.,
    );
    // A blend pass binds its backdrop in the glyph-texture slot; every other
    // pass binds nothing there.
    let mut params = Params::new(
        images,
        &Default::default(),
        &image_paint.flavor,
        &command.glyph_texture,
        &Scissor::default(),
        0.,
        0.,
        0.,
    );
    let target_info = images
        .get(target_image)
        .expect("A recorded filter has live source and target images until submission.")
        .info;
    params.shader_type = shader_type;
    let mut slots = slots;
    if shader_type == ShaderType::FilterImageBlend {
        let pass = command.blend_pass;
        slots[1] = f32::from(u8::from(pass.backdrop_flipped));
        slots[2] = pass.source_alpha;
        slots[3] = f32::from(u8::from(pass.contribution));
    }
    // The filter's parameters ride the dead scissor/paint-mat slots during the
    // pass (see `ImageFilter::single_pass`) — no uniform-array growth.
    params.scissor_mat.copy_from_slice(&slots[..12]);
    params.paint_mat[..8].copy_from_slice(&slots[12..20]);
    // A generating pass binds its lookup table as the image, so the output
    // extent comes from the target rather than from what is sampled.
    params.extent = [target_info.width() as f32, target_info.height() as f32];

    render_pass_builder.set_filter_target_image(
        images,
        target_image,
        wgpu::LoadOp::Clear(wgpu::Color::default()),
    );

    if let Some((start, count)) = command
        .triangles_verts
        .filter(|_| render_pass_builder.crop(command.crop))
    {
        pipeline_and_bindgroup_mapper.update_renderpass(
            render_pass_builder,
            blend_state,
            wgpu::PrimitiveTopology::TriangleList,
            StencilTest::Disabled,
            Some(wgpu::Face::Back),
            &params,
            images,
            command.image,
            command.glyph_texture,
        );
        render_pass_builder.draw(start as u32..(start + count) as u32);
    }

    pass.restore_target(previous_render_target);
}
