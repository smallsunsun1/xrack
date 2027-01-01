//! Encode color and stencil commands for fills, strokes, and clip changes.

use super::*;

pub(super) fn triangles(
    command: &crate::renderer::Command,
    pipeline_and_bindgroup_mapper: &mut CommandToPipelineAndBindGroupMapper,
    render_pass_builder: &mut RenderPassBuilder<'_>,
    params: &Params,
    images: &ImageStore<Image>,
) {
    if params.indexed_mesh {
        let Some(count) = render_pass_builder.subtree.as_ref().and_then(|b| b.joined) else {
            return;
        };
        pipeline_and_bindgroup_mapper.update_renderpass(
            render_pass_builder,
            blend_state(command).into(),
            wgpu::PrimitiveTopology::TriangleList,
            clip_guard(command.clip_active),
            None,
            params,
            images,
            command.image,
            command.glyph_texture,
        );
        let end = command
            .triangles_verts
            .map_or(count, |(_, n)| count.min(n as u32));
        render_pass_builder.draw_indices(0..end);
        return;
    }
    let Some((start, count)) = command.triangles_verts else {
        return;
    };
    pipeline_and_bindgroup_mapper.update_renderpass(
        render_pass_builder,
        blend_state(command).into(),
        if params.glyph_instances {
            wgpu::PrimitiveTopology::TriangleStrip
        } else if params.atlas_instances {
            atlas_topology()
        } else {
            wgpu::PrimitiveTopology::TriangleList
        },
        clip_guard(command.clip_active),
        Some(wgpu::Face::Back),
        params,
        images,
        command.image,
        command.glyph_texture,
    );
    if params.glyph_instances {
        if let Some(pass) = render_pass_builder.rpass.as_mut() {
            let instances = (start / 2) as u32..((start + count) / 2) as u32;
            if let Some(draw) = render_pass_builder
                .scroll
                .as_ref()
                .and_then(|s| s.compact.as_ref())
                && draw.command == render_pass_builder.command_index
            {
                if draw.leading && !draw.stream.is_empty() {
                    pass.draw(0..4, draw.stream.clone());
                }
                pass.set_vertex_buffer(0, draw.buffer.slice(..));
                pass.draw(
                    draw.first_vertex..draw.first_vertex + 4,
                    draw.resident.clone(),
                );
                pass.set_vertex_buffer(
                    0,
                    render_pass_builder
                        .vertex_buffer
                        .slice(render_pass_builder.vertex_base..),
                );
                if !draw.leading && !draw.stream.is_empty() {
                    pass.draw(0..4, draw.stream.clone());
                }
            } else if let Some(root) = &render_pass_builder.subtree
                && let Some((slot, offset)) = root.overlay
            {
                if slot > instances.start {
                    pass.draw(0..4, instances.start..slot);
                }
                let base = render_pass_builder.vertex_base + offset;
                pass.set_vertex_buffer(0, render_pass_builder.vertex_buffer.slice(base..base + 32));
                pass.draw(0..4, 0..1);
                pass.set_vertex_buffer(0, root.buffer.slice(..));
                if slot + 1 < instances.end {
                    pass.draw(0..4, slot + 1..instances.end);
                }
            } else {
                pass.draw(0..4, instances);
            }
        }
    } else if params.atlas_instances {
        render_pass_builder.draw_instances((start / 3) as u32..((start + count) / 3) as u32);
    } else {
        render_pass_builder.draw(start as u32..(start + count) as u32);
    }
}

pub(super) fn stencil_stroke(
    command: &crate::renderer::Command,
    pipeline_and_bindgroup_mapper: &mut CommandToPipelineAndBindGroupMapper,
    render_pass_builder: &mut RenderPassBuilder<'_>,
    params2: Params,
    images: &ImageStore<Image>,
    params1: Params,
) {
    if !command
        .drawables
        .iter()
        .any(|drawable: &crate::renderer::Drawable| drawable.stroke_verts.is_some())
    {
        return;
    }

    let blend_state = blend_state(command).into();

    // Fill the stroke base without overlap

    pipeline_and_bindgroup_mapper.update_renderpass(
        render_pass_builder,
        blend_state,
        wgpu::PrimitiveTopology::TriangleStrip,
        StencilTest::Enabled {
            stencil_state: wgpu::StencilState {
                front: wgpu::StencilFaceState {
                    compare: wgpu::CompareFunction::Equal,
                    fail_op: wgpu::StencilOperation::Keep,
                    depth_fail_op: wgpu::StencilOperation::Keep,
                    pass_op: wgpu::StencilOperation::IncrementClamp,
                },
                back: wgpu::StencilFaceState {
                    compare: wgpu::CompareFunction::Equal,
                    fail_op: wgpu::StencilOperation::Keep,
                    depth_fail_op: wgpu::StencilOperation::Keep,
                    pass_op: wgpu::StencilOperation::IncrementClamp,
                },
                read_mask: !0,
                // With a clip armed the untouched in-clip value is 0x80 and
                // the stroke counter stays inside the winding bits.
                write_mask: if command.clip_active { 0x7f } else { !0 },
            },
            stencil_reference: if command.clip_active { 0x80 } else { 0 },
        },
        Some(wgpu::Face::Back),
        &params2,
        images,
        command.image,
        command.glyph_texture,
    );

    for drawable in &command.drawables {
        if let Some((start, count)) = drawable.stroke_verts {
            render_pass_builder.draw(start as u32..(start + count) as u32);
        }
    }

    // Draw anti-aliased pixels.

    pipeline_and_bindgroup_mapper.update_renderpass(
        render_pass_builder,
        blend_state,
        wgpu::PrimitiveTopology::TriangleStrip,
        StencilTest::Enabled {
            stencil_state: wgpu::StencilState {
                front: wgpu::StencilFaceState {
                    compare: wgpu::CompareFunction::Equal,
                    fail_op: wgpu::StencilOperation::Keep,
                    depth_fail_op: wgpu::StencilOperation::Keep,
                    pass_op: wgpu::StencilOperation::Keep,
                },
                back: wgpu::StencilFaceState {
                    compare: wgpu::CompareFunction::Equal,
                    fail_op: wgpu::StencilOperation::Keep,
                    depth_fail_op: wgpu::StencilOperation::Keep,
                    pass_op: wgpu::StencilOperation::Keep,
                },
                read_mask: !0,
                write_mask: !0,
            },
            stencil_reference: if command.clip_active { 0x80 } else { 0 },
        },
        Some(wgpu::Face::Back),
        &params1,
        images,
        command.image,
        command.glyph_texture,
    );

    for drawable in &command.drawables {
        if let Some((start, count)) = drawable.stroke_verts {
            render_pass_builder.draw(start as u32..(start + count) as u32);
        }
    }

    // Clear the stroke counters and preserve an active clip.

    pipeline_and_bindgroup_mapper.update_renderpass(
        render_pass_builder,
        None,
        wgpu::PrimitiveTopology::TriangleStrip,
        clear_stencil(command.clip_active),
        Some(wgpu::Face::Back),
        &params1,
        images,
        command.image,
        command.glyph_texture,
    );

    for drawable in &command.drawables {
        if let Some((start, count)) = drawable.stroke_verts {
            render_pass_builder.draw(start as u32..(start + count) as u32);
        }
    }
}

pub(super) fn stroke(
    command: &crate::renderer::Command,
    pipeline_and_bindgroup_mapper: &mut CommandToPipelineAndBindGroupMapper,
    render_pass_builder: &mut RenderPassBuilder<'_>,
    params: Params,
    images: &ImageStore<Image>,
) {
    for drawable in &command.drawables {
        let Some((start, count)) = drawable.stroke_verts else {
            continue;
        };
        pipeline_and_bindgroup_mapper.update_renderpass(
            render_pass_builder,
            blend_state(command).into(),
            wgpu::PrimitiveTopology::TriangleStrip,
            clip_guard(command.clip_active),
            Some(wgpu::Face::Back),
            &params,
            images,
            command.image,
            command.glyph_texture,
        );
        render_pass_builder.draw(start as u32..(start + count) as u32);
    }
}

pub(super) fn concave_winding(clip: bool) -> StencilTest {
    StencilTest::Enabled {
        stencil_state: wgpu::StencilState {
            front: wgpu::StencilFaceState {
                // With a clip armed, winding accumulates only inside
                // the clip and bit 7 stays write-protected.
                compare: wgpu::CompareFunction::Equal,
                fail_op: wgpu::StencilOperation::Keep,
                depth_fail_op: wgpu::StencilOperation::Keep,
                pass_op: wgpu::StencilOperation::IncrementWrap,
            },
            back: wgpu::StencilFaceState {
                compare: wgpu::CompareFunction::Equal,
                fail_op: wgpu::StencilOperation::Keep,
                depth_fail_op: wgpu::StencilOperation::Keep,
                pass_op: wgpu::StencilOperation::DecrementWrap,
            },
            read_mask: if clip { 0x80 } else { 0 },
            write_mask: if clip { 0x7f } else { !0 },
        },
        stencil_reference: if clip { 0x80 } else { 0 },
    }
}

pub(super) fn concave_fringe(clip: bool, rule: FillRule) -> StencilTest {
    StencilTest::Enabled {
        stencil_state: wgpu::StencilState {
            front: wgpu::StencilFaceState {
                compare: wgpu::CompareFunction::Equal,
                fail_op: wgpu::StencilOperation::Keep,
                depth_fail_op: wgpu::StencilOperation::Keep,
                pass_op: wgpu::StencilOperation::Keep,
            },
            back: wgpu::StencilFaceState {
                compare: wgpu::CompareFunction::Equal,
                fail_op: wgpu::StencilOperation::Keep,
                depth_fail_op: wgpu::StencilOperation::Keep,
                pass_op: wgpu::StencilOperation::Keep,
            },
            read_mask: match (clip, rule) {
                (false, FillRule::NonZero) => 0xff,
                (false, FillRule::EvenOdd) => 0x1,
                // Fringe where the clip bit is set and no winding
                // arrived (stencil == exactly 0x80).
                (true, FillRule::NonZero) => 0xff,
                (true, FillRule::EvenOdd) => 0x81,
            },
            write_mask: match rule {
                FillRule::NonZero => 0xff,
                FillRule::EvenOdd => 0x1,
            },
        },
        stencil_reference: if clip { 0x80 } else { 0 },
    }
}

pub(super) fn concave_cover(clip: bool, rule: FillRule) -> StencilTest {
    StencilTest::Enabled {
        stencil_state: wgpu::StencilState {
            front: wgpu::StencilFaceState {
                // Under a clip, only in-clip pixels can carry winding
                // and 0x80|w > 0x80 exactly when w != 0, so LESS
                // (reference < stencil) is the whole test; the ZERO
                // ops are masked to the winding bits below.
                compare: if clip {
                    wgpu::CompareFunction::Less
                } else {
                    wgpu::CompareFunction::NotEqual
                },
                fail_op: wgpu::StencilOperation::Zero,
                depth_fail_op: wgpu::StencilOperation::Zero,
                pass_op: wgpu::StencilOperation::Zero,
            },
            back: wgpu::StencilFaceState {
                compare: if clip {
                    wgpu::CompareFunction::Less
                } else {
                    wgpu::CompareFunction::NotEqual
                },
                fail_op: wgpu::StencilOperation::Zero,
                depth_fail_op: wgpu::StencilOperation::Zero,
                pass_op: wgpu::StencilOperation::Zero,
            },
            read_mask: match (clip, rule) {
                (false, FillRule::NonZero) => 0xff,
                (false, FillRule::EvenOdd) => 0x1,
                (true, FillRule::NonZero) => 0xff,
                (true, FillRule::EvenOdd) => 0x81,
            },
            // Even-odd reads only the parity bit, but the winding pass
            // wrote the full count (2 in overlaps, 0xff for a wrapped
            // -1); clear every winding bit so nothing leaks into the
            // next fill. The clip bit stays write-protected.
            write_mask: if clip { 0x7f } else { 0xff },
        },
        stencil_reference: if clip { 0x80 } else { 0 },
    }
}

pub(super) fn concave_fill(
    command: &crate::renderer::Command,
    fans: u32,
    pipeline_and_bindgroup_mapper: &mut CommandToPipelineAndBindGroupMapper,
    render_pass_builder: &mut RenderPassBuilder<'_>,
    stencil_params: &Params,
    images: &ImageStore<Image>,
    fill_params: &Params,
) {
    if command
        .drawables
        .iter()
        .any(|drawable| drawable.fill_verts.is_some())
    {
        pipeline_and_bindgroup_mapper.update_renderpass(
            render_pass_builder,
            None,
            wgpu::PrimitiveTopology::TriangleList,
            concave_winding(command.clip_active),
            None,
            stencil_params,
            images,
            None,
            GlyphTexture::None,
        );

        let mut first = fans;
        for drawable in &command.drawables {
            if let Some((_, count)) = drawable.fill_verts {
                render_pass_builder.draw_fan(&mut first, count);
            }
        }
    }

    let blend_state = blend_state(command);

    if command
        .drawables
        .iter()
        .any(|drawable| drawable.stroke_verts.is_some())
    {
        for drawable in &command.drawables {
            // draw fringes
            pipeline_and_bindgroup_mapper.update_renderpass(
                render_pass_builder,
                blend_state.into(),
                wgpu::PrimitiveTopology::TriangleStrip,
                concave_fringe(command.clip_active, command.fill_rule),
                Some(wgpu::Face::Back),
                fill_params,
                images,
                command.image,
                command.glyph_texture,
            );

            if let Some((start, count)) = drawable.stroke_verts {
                render_pass_builder.draw(start as u32..(start + count) as u32);
            }
        }
    }

    if let Some((start, count)) = command.triangles_verts {
        pipeline_and_bindgroup_mapper.update_renderpass(
            render_pass_builder,
            blend_state.into(),
            wgpu::PrimitiveTopology::TriangleStrip,
            concave_cover(command.clip_active, command.fill_rule),
            Some(wgpu::Face::Back),
            fill_params,
            images,
            command.image,
            command.glyph_texture,
        );
        render_pass_builder.draw(start as u32..(start + count) as u32);
    }
}

/// Intersects the persistent stencil clip with the command's path (winding
/// gated on the current clip bit, then two resolve quads), color writes off.
pub(super) fn clip_fill(
    command: &crate::renderer::Command,
    pipeline_and_bindgroup_mapper: &mut CommandToPipelineAndBindGroupMapper,
    render_pass_builder: &mut RenderPassBuilder<'_>,
    images: &ImageStore<Image>,
) {
    let stencil_params = Params::stencil();

    // Winding, only where the clip bit is currently set; bit 7 protected.
    pipeline_and_bindgroup_mapper.update_renderpass(
        render_pass_builder,
        None,
        wgpu::PrimitiveTopology::TriangleList,
        StencilTest::Enabled {
            stencil_state: wgpu::StencilState {
                front: wgpu::StencilFaceState {
                    compare: wgpu::CompareFunction::Equal,
                    fail_op: wgpu::StencilOperation::Keep,
                    depth_fail_op: wgpu::StencilOperation::Keep,
                    pass_op: wgpu::StencilOperation::IncrementWrap,
                },
                back: wgpu::StencilFaceState {
                    compare: wgpu::CompareFunction::Equal,
                    fail_op: wgpu::StencilOperation::Keep,
                    depth_fail_op: wgpu::StencilOperation::Keep,
                    pass_op: wgpu::StencilOperation::DecrementWrap,
                },
                read_mask: 0x80,
                write_mask: 0x7f,
            },
            stencil_reference: 0x80,
        },
        None,
        &stencil_params,
        images,
        None,
        GlyphTexture::None,
    );
    for drawable in &command.drawables {
        if let Some((start, count)) = drawable.fill_verts {
            render_pass_builder.draw(start as u32..(start + count) as u32);
        }
    }

    let Some((start, count)) = command.triangles_verts else {
        return;
    };
    let winding_read_mask = match command.fill_rule {
        FillRule::NonZero => 0xff,
        FillRule::EvenOdd => 0x81,
    };

    // Quad 1: clip bit set but no winding -> outside the new clip.
    pipeline_and_bindgroup_mapper.update_renderpass(
        render_pass_builder,
        None,
        wgpu::PrimitiveTopology::TriangleStrip,
        StencilTest::Enabled {
            stencil_state: wgpu::StencilState {
                front: wgpu::StencilFaceState {
                    compare: wgpu::CompareFunction::Equal,
                    fail_op: wgpu::StencilOperation::Keep,
                    depth_fail_op: wgpu::StencilOperation::Keep,
                    pass_op: wgpu::StencilOperation::Zero,
                },
                back: wgpu::StencilFaceState {
                    compare: wgpu::CompareFunction::Equal,
                    fail_op: wgpu::StencilOperation::Keep,
                    depth_fail_op: wgpu::StencilOperation::Keep,
                    pass_op: wgpu::StencilOperation::Zero,
                },
                read_mask: winding_read_mask,
                write_mask: 0x80,
            },
            stencil_reference: 0x80,
        },
        None,
        &stencil_params,
        images,
        None,
        GlyphTexture::None,
    );
    render_pass_builder.draw(start as u32..(start + count) as u32);

    // Quad 2: clear the winding bits.
    pipeline_and_bindgroup_mapper.update_renderpass(
        render_pass_builder,
        None,
        wgpu::PrimitiveTopology::TriangleStrip,
        clear_stencil(true),
        None,
        &stencil_params,
        images,
        None,
        GlyphTexture::None,
    );
    render_pass_builder.draw(start as u32..(start + count) as u32);
}

/// Rewrites the clip plane with a full-canvas quad: armed (0x80 everywhere)
/// or disarmed back to the zero ambient.
pub(super) fn clip_reset(
    command: &crate::renderer::Command,
    pipeline_and_bindgroup_mapper: &mut CommandToPipelineAndBindGroupMapper,
    render_pass_builder: &mut RenderPassBuilder<'_>,
    images: &ImageStore<Image>,
    visible: bool,
) {
    let stencil_params = Params::stencil();
    pipeline_and_bindgroup_mapper.update_renderpass(
        render_pass_builder,
        None,
        wgpu::PrimitiveTopology::TriangleStrip,
        StencilTest::Enabled {
            stencil_state: wgpu::StencilState {
                front: wgpu::StencilFaceState {
                    compare: wgpu::CompareFunction::Always,
                    fail_op: wgpu::StencilOperation::Replace,
                    depth_fail_op: wgpu::StencilOperation::Replace,
                    pass_op: wgpu::StencilOperation::Replace,
                },
                back: wgpu::StencilFaceState {
                    compare: wgpu::CompareFunction::Always,
                    fail_op: wgpu::StencilOperation::Replace,
                    depth_fail_op: wgpu::StencilOperation::Replace,
                    pass_op: wgpu::StencilOperation::Replace,
                },
                read_mask: 0xff,
                write_mask: 0xff,
            },
            stencil_reference: if visible { 0x80 } else { 0x00 },
        },
        None,
        &stencil_params,
        images,
        None,
        GlyphTexture::None,
    );
    if let Some((start, count)) = command.triangles_verts {
        render_pass_builder.draw(start as u32..(start + count) as u32);
    }
}

pub(super) fn convex_fill(
    command: &crate::renderer::Command,
    fans: u32,
    pipeline_and_bindgroup_mapper: &mut CommandToPipelineAndBindGroupMapper,
    render_pass_builder: &mut RenderPassBuilder<'_>,
    params: &Params,
    images: &ImageStore<Image>,
) {
    let blend_state = blend_state(command).into();

    if let Some(count) = render_pass_builder.subtree.as_ref().and_then(|b| b.joined) {
        pipeline_and_bindgroup_mapper.update_renderpass(
            render_pass_builder,
            blend_state,
            wgpu::PrimitiveTopology::TriangleList,
            clip_guard(command.clip_active),
            Some(wgpu::Face::Back),
            params,
            images,
            command.image,
            command.glyph_texture,
        );
        render_pass_builder.draw_indices(fans..fans + count);
        return;
    }
    let mut first = fans;
    for drawable in &command.drawables {
        if let Some((_, count)) = drawable.fill_verts {
            pipeline_and_bindgroup_mapper.update_renderpass(
                render_pass_builder,
                blend_state,
                wgpu::PrimitiveTopology::TriangleList,
                clip_guard(command.clip_active),
                Some(wgpu::Face::Back),
                params,
                images,
                command.image,
                command.glyph_texture,
            );
            render_pass_builder.draw_fan(&mut first, count);
        }

        if let Some((start, count)) = drawable.stroke_verts {
            pipeline_and_bindgroup_mapper.update_renderpass(
                render_pass_builder,
                blend_state,
                wgpu::PrimitiveTopology::TriangleStrip,
                clip_guard(command.clip_active),
                Some(wgpu::Face::Back),
                params,
                images,
                command.image,
                command.glyph_texture,
            );
            render_pass_builder.draw(start as u32..(start + count) as u32);
        }
    }
}

pub(super) fn covers_target(verts: &[crate::renderer::Vertex], viewport: [f32; 2]) -> bool {
    let (mut min, mut max) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    for vertex in verts {
        min = [min[0].min(vertex.x), min[1].min(vertex.y)];
        max = [max[0].max(vertex.x), max[1].max(vertex.y)];
    }
    min[0] <= 0. && min[1] <= 0. && max[0] >= viewport[0] && max[1] >= viewport[1]
}

pub(super) fn single_paint(
    commands: &[crate::renderer::Command],
    verts: &[crate::renderer::Vertex],
    viewport: [f32; 2],
) -> Option<UniformArray> {
    let mut paint = None;
    for cmd in commands {
        match &cmd.cmd_type {
            crate::renderer::CommandType::SetRenderTarget(RenderTarget::Screen)
                if paint.is_none() =>
            {
                ()
            }
            crate::renderer::CommandType::ClearRect {
                keep_clip: false, ..
            } if paint.is_none() => {
                let (start, count) = cmd.triangles_verts?;
                if !covers_target(&verts[start..start + count], viewport) {
                    return None;
                }
            }
            crate::renderer::CommandType::Triangles { params } if paint.is_none() => {
                paint = Some(UniformArray::from(params))
            }
            _ => return None,
        }
    }
    paint
}

pub(super) fn clear_rect(
    images: &ImageStore<Image>,
    color: crate::Color,
    command: &crate::renderer::Command,
    keep_clip: bool,
    verts: &[crate::renderer::Vertex],
    pipeline_and_bindgroup_mapper: &mut CommandToPipelineAndBindGroupMapper,
    render_pass_builder: &mut RenderPassBuilder<'_>,
) {
    let mut params = Params::new(
        images,
        &Default::default(),
        &crate::paint::PaintFlavor::Color(color),
        &Default::default(),
        &Scissor::default(),
        0.,
        0.,
        0.,
    );
    params.shader_type = ShaderType::FillColorUnclipped;
    if let Some((start, count)) = command.triangles_verts {
        // A clear of the whole target before anything is drawn into it is the
        // load op of the target's pass: on a tiler each tile then starts out
        // as the color instead of being read from memory and painted over.
        // Keeping a clip plane takes the quad, which zeroes the winding bits
        // only; a stencil load op clears all of them or none.
        if !keep_clip
            && render_pass_builder.clear_on_load(&verts[start..start + count], params.inner_col)
        {
            return;
        }
        // Zero the stencil under the cleared rect, as the GL backend's
        // stencil clear does: a winding count a cover pass missed must not
        // leak into the next fills. With a clip armed on the target the clip
        // plane (bit 7) is left alone. A pass with no stencil has none to
        // clear: the next one to attach it clears it as it loads.
        render_pass_builder.ensure_pass();
        let stencil_test = if render_pass_builder.stencil_buffer.is_some() {
            clear_stencil(keep_clip)
        } else {
            StencilTest::Disabled
        };
        pipeline_and_bindgroup_mapper.update_renderpass(
            render_pass_builder,
            Some(wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::Zero,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::Zero,
                    operation: wgpu::BlendOperation::Add,
                },
            }),
            wgpu::PrimitiveTopology::TriangleList,
            stencil_test,
            None,
            &params,
            images,
            None,
            Default::default(),
        );

        render_pass_builder.draw(start as u32..(start + count) as u32);
    }
}

/// A zero read mask makes both sides of the comparison zero, including
/// inside a clip. Only the write mask controls which bits get cleared.
pub(super) fn clear_stencil(keep_clip: bool) -> StencilTest {
    let face = wgpu::StencilFaceState {
        compare: wgpu::CompareFunction::Equal,
        fail_op: wgpu::StencilOperation::Zero,
        depth_fail_op: wgpu::StencilOperation::Zero,
        pass_op: wgpu::StencilOperation::Zero,
    };
    StencilTest::Enabled {
        stencil_state: wgpu::StencilState {
            front: face,
            back: face,
            read_mask: 0,
            write_mask: if keep_clip { 0x7f } else { 0xff },
        },
        stencil_reference: 0,
    }
}

/// Stencil test for plain color draws under an armed clip plane: pass only
/// where the clip bit (0x80) is set; never write.
fn clip_guard(active: bool) -> StencilTest {
    if !active {
        return StencilTest::Disabled;
    }
    let face = wgpu::StencilFaceState {
        compare: wgpu::CompareFunction::Equal,
        fail_op: wgpu::StencilOperation::Keep,
        depth_fail_op: wgpu::StencilOperation::Keep,
        pass_op: wgpu::StencilOperation::Keep,
    };
    StencilTest::Enabled {
        stencil_state: wgpu::StencilState {
            front: face,
            back: face,
            read_mask: 0x80,
            write_mask: 0,
        },
        stencil_reference: 0x80,
    }
}
