//! Reusable text ink for vertical scrolling. Keep only solid fills, strokes
//! and persistent glyph atlas quads. No image paints, masks or render targets.
use super::*;
use std::{mem::size_of, rc::Weak};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Surface {
    transform: Transform2D,
    scissor: Scissor,
    blend: CompositeOperationState,
    alpha: f32,
    ratio: f32,
    size: [u32; 2],
}

#[doc(hidden)]
#[derive(Debug)]
pub struct TextInkStart {
    surface: Surface,
    atlas: Weak<GlyphAtlas>,
    commands: usize,
    vertices: usize,
    top: f32,
    bottom: f32,
}

#[derive(Debug)]
enum Kind {
    Fill(Params),
    Stroke(Params),
    Stencil(Params, Box<Params>),
    Triangles(Params),
}

#[derive(Debug)]
struct Draw {
    kind: Kind,
    glyphs: GlyphTexture,
    quads: Option<Box<QuadBatch>>,
    triangles: Option<(usize, usize)>,
    shapes: Box<[Drawable]>,
    rule: FillRule,
}

/// A run of geometry for the same canvas and clip. References atlas IDs,
/// but never pins textures, scenes, or the renderer.
#[doc(hidden)]
#[derive(Debug)]
pub struct TextInk {
    surface: Surface,
    atlas: Weak<GlyphAtlas>,
    draws: Box<[Draw]>,
    vertices: Box<[Vertex]>,
    bytes: usize,
    // An interior draw can omit the fragment shader scissor. Replaying it
    // into the viewport fringe would allow glyphs and borders to bleed.
    minimum_dy: f32,
    maximum_dy: f32,
}

impl Surface {
    fn band(&self) -> Option<(f32, f32)> {
        let mut lo = 1f32;
        let mut hi = self.size[1] as f32 - 1.;
        if let Some([_, h]) = self.scissor.extent {
            let Transform2D([_, xy, yx, yy, _, cy]) = self.scissor.transform;
            if xy != 0. || yx != 0. || yy <= 0. {
                return None;
            }
            // The corners of a rounded clip cannot be translated vertically.
            let inner = (h - self.scissor.radius).max(0.) * yy;
            lo = lo.max(cy - inner + 1.);
            hi = hi.min(cy + inner - 1.);
        }
        (lo < hi).then_some((lo, hi))
    }
}

impl TextInk {
    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

fn supported(p: &Params) -> bool {
    p.shader_type == ShaderType::FillColor
        && p.clip.is_none()
        && p.clip_mask.is_none()
        && !p.resolve_canvas_coverage
        && !p.indexed_mesh
        && !p.atlas_instances
}

impl Draw {
    fn capture(cmd: &Command, base: usize, end: usize) -> Option<Self> {
        if cmd.clip_active
            || cmd.image.is_some()
            || cmd.filter_scratch.is_some()
            || cmd.batch.is_some()
            || cmd.crop.is_some()
        {
            return None;
        }
        let kind = match &cmd.cmd_type {
            CommandType::ConvexFill { params } if supported(params) => Kind::Fill(*params),
            CommandType::Stroke { params } if supported(params) => Kind::Stroke(*params),
            CommandType::StencilStroke { params1, params2 }
                if supported(params1) && supported(params2) =>
            {
                Kind::Stencil(*params1, Box::new(*params2))
            }
            CommandType::Triangles { params } if supported(params) => Kind::Triangles(*params),
            _ => return None,
        };
        let mut shapes = cmd.drawables.clone().into_boxed_slice();
        let mut triangles = cmd.triangles_verts;
        for (start, len) in shapes
            .iter_mut()
            .flat_map(|r| [&mut r.fill_verts, &mut r.stroke_verts])
            .chain([&mut triangles])
            .flatten()
        {
            if *start < base || start.checked_add(*len)? > end {
                return None;
            }
            *start -= base;
        }
        Some(Self {
            kind,
            glyphs: cmd.glyph_texture,
            quads: cmd.quads.clone(),
            triangles,
            shapes,
            rule: cmd.fill_rule,
        })
    }

    fn allocated(&self) -> usize {
        size_of::<Self>()
            + std::mem::size_of_val(&*self.shapes)
            + if matches!(self.kind, Kind::Stencil(..)) {
                size_of::<Params>()
            } else {
                0
            }
            + self.quads.as_ref().map_or(0, |q| {
                size_of::<QuadBatch>()
                    + q.quads.capacity() * size_of::<Quad>()
                    + q.swapped.capacity()
            })
    }

    fn translated(&self, base: usize, dy: f32, blend: CompositeOperationState) -> Command {
        let mut cmd = Command::new(match &self.kind {
            Kind::Fill(p) => CommandType::ConvexFill { params: *p },
            Kind::Stroke(p) => CommandType::Stroke { params: *p },
            Kind::Stencil(a, b) => CommandType::StencilStroke {
                params1: *a,
                params2: **b,
            },
            Kind::Triangles(p) => CommandType::Triangles { params: *p },
        });
        cmd.composite_operation = blend;
        cmd.fill_rule = self.rule;
        cmd.glyph_texture = self.glyphs;
        cmd.triangles_verts = self.triangles.map(|(s, n)| (base + s, n));
        cmd.drawables = self.shapes.to_vec();
        for (start, _) in cmd
            .drawables
            .iter_mut()
            .flat_map(|r| [&mut r.fill_verts, &mut r.stroke_verts])
            .flatten()
        {
            *start += base;
        }
        cmd.quads = self.quads.clone();
        if let Some(batch) = &mut cmd.quads {
            batch.transform.0[5] += dy;
        }
        cmd
    }
}

impl<T: Renderer> Canvas<T> {
    fn text_surface(&self) -> Option<Surface> {
        let state = self.state();
        let Transform2D([xx, xy, yx, yy, _, _]) = state.transform;
        if xy != 0.
            || yx != 0.
            || xx <= 0.
            || xx != yy
            || !xx.is_finite()
            || self.clip_active()
            || self.shadow_enabled()
            || self.has_batch_root()
            || self.commands_suppressed()
            || self.device_pixel_coverage
            || self.current_render_target != RenderTarget::Screen
        {
            return None;
        }
        Some(Surface {
            transform: state.transform,
            scissor: state.scissor,
            blend: state.composite_operation,
            alpha: state.alpha,
            ratio: self.device_px_ratio,
            size: [self.width(), self.height()],
        })
    }

    /// A partially culled cell could have missing borders. Start only when
    /// the whole vertical extent has been drawn, including its AA fringe.
    #[doc(hidden)]
    pub fn begin_text_ink(&self, top: f32, bottom: f32) -> Option<TextInkStart> {
        let surface = self.text_surface()?;
        let Transform2D([_, _, _, scale, _, ty]) = surface.transform;
        let (top, bottom) = (top * scale + ty, bottom * scale + ty);
        let (low, high) = surface.band()?;
        if !(low <= top && top < bottom && bottom <= high) {
            return None;
        }
        Some(TextInkStart {
            surface,
            atlas: Rc::downgrade(&self.glyph_atlas),
            commands: self.commands.len(),
            vertices: self.verts.len(),
            top,
            bottom,
        })
    }

    #[doc(hidden)]
    pub fn finish_text_ink(&self, start: TextInkStart, budget: usize) -> Option<TextInk> {
        let surface = self.text_surface()?;
        if surface != start.surface || !start.atlas.ptr_eq(&Rc::downgrade(&self.glyph_atlas)) {
            return None;
        }
        let commands = self.commands.get(start.commands..)?;
        let vertices = self.verts.get(start.vertices..)?;
        if commands.is_empty() || commands.len() > 96 {
            return None;
        }
        let mut bytes = size_of::<TextInk>() + std::mem::size_of_val(vertices);
        if bytes > budget {
            return None;
        }
        let textures = self.glyph_atlas.glyph_textures.borrow();
        let mut draws = Vec::with_capacity(commands.len());
        for cmd in commands {
            if let Some(id) = cmd.glyph_texture.image_id()
                && !textures.iter().any(|t| t.image_id == id)
            {
                return None;
            }
            let draw = Draw::capture(cmd, start.vertices, self.verts.len())?;
            bytes = bytes.checked_add(draw.allocated())?;
            if bytes > budget {
                return None;
            }
            draws.push(draw);
        }
        let (mut top, mut bottom) = (start.top, start.bottom);
        for v in vertices {
            top = top.min(v.y);
            bottom = bottom.max(v.y);
        }
        for batch in commands.iter().filter_map(|cmd| cmd.quads.as_ref()) {
            let bounds = batch.bounds();
            top = top.min(bounds.miny);
            bottom = bottom.max(bounds.maxy);
        }
        let (low, high) = surface.band()?;
        if top < low || bottom > high {
            return None;
        }
        Some(TextInk {
            minimum_dy: low - top,
            maximum_dy: high - bottom,
            surface,
            atlas: start.atlas,
            draws: draws.into_boxed_slice(),
            vertices: vertices.into(),
            bytes,
        })
    }

    /// Fractional device translations are reshaped through the normal hinting path.
    #[doc(hidden)]
    pub fn replay_text_ink(&mut self, ink: &TextInk, delta_y: f32) -> bool {
        if self.text_surface() != Some(ink.surface)
            || !ink.atlas.ptr_eq(&Rc::downgrade(&self.glyph_atlas))
        {
            return false;
        }
        let dy = delta_y * ink.surface.transform.0[3];
        if !dy.is_finite()
            || dy < ink.minimum_dy
            || dy > ink.maximum_dy
            || dy.fract() != 0.
            || (delta_y * self.font_scale() * self.device_px_ratio).fract() != 0.
        {
            return false;
        }
        if ink.draws.iter().any(|d| {
            d.glyphs.image_id().is_some_and(|id| {
                self.pending_image_deletions.contains(&id) || self.images.info(id).is_none()
            })
        }) {
            return false;
        }
        let base = self.verts.len();
        self.verts
            .extend(ink.vertices.iter().map(|v| Vertex { y: v.y + dy, ..*v }));
        for draw in &ink.draws {
            self.append_cmd(draw.translated(base, dy, ink.surface.blend));
        }
        true
    }
}
