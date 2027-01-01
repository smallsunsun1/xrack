use super::shader_effect::{display_rgba, linear_rgba};
use crate::{
    Canvas, Color, ImagePresentation, LayoutNode, Node, Paint, Path, Point, Rect, Renderer,
    WGPURenderer, canvas_transform, color, image_colorize, rectangle,
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::{Rc, Weak},
};
use xrack_painter::{ImageFlags, ImageInfo, PixelFormat};
use xrack_runtime::{Color as UiColor, ImageAsset};
use xrack_runtime::{ViewportRenderWork, scene_effect::SceneScissor, scene3d::SceneCamera};

pub(crate) enum SceneOutput<'a> {
    Paint,
    Underlay(&'a wgpu::Texture),
    Export {
        color: bool,
        reads: &'a BTreeSet<xrack_runtime::scene_effect::CaptureRead>,
        captures: &'a mut crate::scene3d::color_capture::CaptureViews,
    },
}

pub(crate) fn scene_view_content(
    node: &Node,
    bounds: Rect,
) -> (Option<SceneCamera>, Rect, Option<[f64; 4]>) {
    let camera = SceneCamera::for_view(node, [f64::from(bounds.width), f64::from(bounds.height)]);
    let content = camera.map_or(bounds, |camera| {
        let [x, y, width, height] = camera.content_rect();
        Rect::new(
            bounds.x + x as f32,
            bounds.y + y as f32,
            width as f32,
            height as f32,
        )
    });
    let scissor = SceneScissor::for_view(node)
        .map(|scissor| {
            scissor.relative_to(camera.map_or(
                [0.0, 0.0, f64::from(bounds.width), f64::from(bounds.height)],
                |camera| camera.content_rect(),
            ))
        })
        .filter(|bounds| *bounds != [0.0, 0.0, 1.0, 1.0]);
    (camera, content, scissor)
}

impl From<xrack_runtime::RectPaint> for Geometry {
    fn from(panel: xrack_runtime::RectPaint) -> Self {
        if let Some(color) = panel.simple_fill() {
            let b = panel.bounds;
            Self::Rectangle {
                bounds: Rect::new(b.x, b.y, b.width, b.height),
                color,
            }
        } else {
            Self::Surface(Box::new(panel))
        }
    }
}

/// Geometry in the custom element's local logical coordinates.
pub enum Geometry {
    Surface(Box<xrack_runtime::RectPaint>),
    Rectangle {
        bounds: Rect,
        color: UiColor,
    },
    Polyline {
        points: Vec<Point>,
        width: f32,
        color: UiColor,
    },
    Polygon {
        points: Vec<Point>,
        color: UiColor,
    },
    Image {
        bounds: Rect,
        image: ImageAsset,
    },
    Text {
        origin: Point,
        text: String,
        size: f32,
        color: UiColor,
    },
}

/// Data resolved from the current scene and layout before invoking a painter.
#[derive(Clone, Copy)]
pub struct PaintContext<'a> {
    pub bounds: Rect,
    pub scale: f32,
    pub data: &'a str,
    pub revision: i64,
}

/// Record commands to the element's transparent, premultiplied RGBA target.
pub struct GpuPaintContext<'a> {
    pub paint: PaintContext<'a>,
    pub device: &'a wgpu::Device,
    pub encoder: &'a mut wgpu::CommandEncoder,
    pub target: &'a wgpu::TextureView,
    pub size: [u32; 2],
    pub format: wgpu::TextureFormat,
}

/// An ordered GPU pass with viewport and scissor already restricted to the element.
pub struct GpuPassContext<'a, 'pass> {
    pub paint: PaintContext<'a>,
    pub device: &'a wgpu::Device,
    pub pass: &'a mut wgpu::RenderPass<'pass>,
    pub format: wgpu::TextureFormat,
    pub size: [u32; 2],
    pub inline: bool,
}

type GeometrySource = dyn Fn(PaintContext<'_>) -> Vec<Geometry>;
type GpuSource = dyn Fn(GpuPaintContext<'_>) -> Result<(), String>;
type QueuedSource = dyn Fn(GpuPaintContext<'_>, &wgpu::Queue) -> Result<(), String>;
type PassSource = dyn Fn(GpuPassContext<'_, '_>) -> Result<(), String>;

enum Source {
    Geometry(Box<GeometrySource>),
    Gpu(Box<GpuSource>),
    Queued(Box<QueuedSource>),
    Pass(Box<PassSource>),
    Shader(String),
}

thread_local! {
    static SOURCES: RefCell<BTreeMap<String, Weak<Source>>> = const { RefCell::new(BTreeMap::new()) };
}

/// Keep this handle alive on the UI thread while the renderer is registered.
#[must_use]
pub struct PaintRegistration {
    name: String,
    source: Rc<Source>,
}

impl Drop for PaintRegistration {
    fn drop(&mut self) {
        let _ = SOURCES.try_with(|sources| {
            let mut sources = sources.borrow_mut();
            if sources
                .get(&self.name)
                .is_some_and(|entry| entry.ptr_eq(&Rc::downgrade(&self.source)))
            {
                sources.remove(&self.name);
            }
        });
    }
}

pub(crate) const LIT_LAYER: &str = "xrack.lit-layer-2d";

/// Register the source of geometry for a `CustomRender` element on this UI thread.
pub fn register_geometry(
    name: impl Into<String>,
    source: impl Fn(PaintContext<'_>) -> Vec<Geometry> + 'static,
) -> Result<PaintRegistration, String> {
    register(name.into(), Source::Geometry(Box::new(source)))
}

/// Register a wgpu painter for a `CustomRender` element on this UI thread.
pub fn register_gpu(
    name: impl Into<String>,
    source: impl Fn(GpuPaintContext<'_>) -> Result<(), String> + 'static,
) -> Result<PaintRegistration, String> {
    register(name.into(), Source::Gpu(Box::new(source)))
}

/// Register a native painter that must submit a separate command buffer
/// before the current encoder. The queue belongs to the context device.
pub fn register_gpu_with_queue(
    name: impl Into<String>,
    source: impl Fn(GpuPaintContext<'_>, &wgpu::Queue) -> Result<(), String> + 'static,
) -> Result<PaintRegistration, String> {
    register(name.into(), Source::Queued(Box::new(source)))
}

/// Record directly into the frame target when the element has an aligned,
/// rectangular viewport. Other placements use a transparent intermediate.
/// Pipelines must use premultiplied alpha blending. Leave viewport and scissor
/// under the renderer's control.
pub fn register_gpu_pass(
    name: impl Into<String>,
    source: impl Fn(GpuPassContext<'_, '_>) -> Result<(), String> + 'static,
) -> Result<PaintRegistration, String> {
    register(name.into(), Source::Pass(Box::new(source)))
}

pub(super) fn register_shader_source(
    name: String,
    source: String,
) -> Result<PaintRegistration, String> {
    register(name, Source::Shader(source))
}

fn register(name: String, source: Source) -> Result<PaintRegistration, String> {
    if name.trim().is_empty() {
        return Err("a custom renderer needs a name".into());
    }
    SOURCES.with(|sources| {
        let mut sources = sources.borrow_mut();
        if sources.get(&name).and_then(Weak::upgrade).is_some() {
            return Err(format!("custom renderer {name:?} is already registered"));
        }
        let source = Rc::new(source);
        sources.insert(name.clone(), Rc::downgrade(&source));
        Ok(PaintRegistration { name, source })
    })
}

/// Drawable content in paint order within the current canvas transform and clip.
pub(crate) enum Primitive<'a> {
    Rectangle(rectangle::Solid),
    // A consecutive run of already clipped, pixel-aligned rectangles.
    // Keep one display entry and let submission join adjacent squares.
    SquareRun(Vec<rectangle::Solid>),
    OpacityBackground(rectangle::Solid),
    FillRect(Rect, Color),
    RoundedSurface {
        bounds: Rect,
        clip: Rect,
        radii: [f32; 4],
        tint: Color,
    },

    PreparedShape {
        path: Rc<Option<Path>>,
        stroke_width: Option<f32>,
        color: Color,
    },
    Shape {
        points: &'a [Point],
        stroke_width: Option<f32>,
        color: Color,
    },
    Image {
        bounds: Rect,
        clip: Option<Rect>,
        quad: Option<crate::image::QuadBounds>,
        asset: ImageAsset,
        presentation: ImagePresentation,
        colorize: image_colorize::Colorize<'a>,
        scale: f32,
    },
    Icon {
        bounds: Rect,
        asset: &'a ImageAsset,
        enabled: bool,
        tint: Option<Color>,
        scale: f32,
    },
    Vector {
        node: &'a Node,
        layout: &'a LayoutNode,
        scale: f32,
    },
    Text {
        origin: Point,
        text: &'a str,
        paint: &'a Paint,
        /// Passive table cells use the window's default entry text style.
        cell_clip: Option<Rect>,
        cell_fonts: Option<&'a crate::text::CellFonts>,
    },
    Label {
        node: &'a Node,
        bounds: Rect,
        direction: Option<xrack_runtime::LayoutDirection>,
        clip: Rect,
        rounded_clip: Option<xrack_layout::RoundedClip>,
        tint: UiColor,
        scale: f32,
        // Atlas captures may supply a slot that is disjoint from other slots
        // in this display list. Ordinary labels have no such guarantee.
        capture_slot: Option<usize>,
    },
    Native {
        bounds: Rect,
        context: PaintContext<'a>,
        source: &'a GpuSource,
    },
}

impl Renderer {
    pub(crate) fn draw_primitive(&mut self, primitive: Primitive<'_>) -> Result<(), String> {
        let _scope = if let Primitive::Label { node, .. } = &primitive {
            Some(xrack_runtime::update_profile::work(
                "paint-label",
                node.element_id().unwrap_or("<unnamed>"),
                None,
            ))
        } else {
            None
        };
        xrack_runtime::update_profile::draw_primitive();
        match primitive {
            Primitive::Rectangle(rectangle) => rectangle.draw(&mut self.canvas),
            Primitive::SquareRun(run) => {
                for rectangle in run {
                    rectangle.draw(&mut self.canvas);
                }
            }
            Primitive::OpacityBackground(background) => {
                background.draw_capture_background(&mut self.canvas)
            }
            Primitive::FillRect(bounds, color) => {
                fill_rect(&mut self.canvas, bounds, &Paint::color(color))
            }
            Primitive::RoundedSurface {
                bounds,
                clip,
                radii,
                tint,
            } => self.paint_group(clip, 1.0, |renderer| {
                renderer.paint_surface_layer(bounds, radii, 0., Paint::color(tint));
                Ok(())
            })?,
            Primitive::Shape {
                points,
                stroke_width,
                color,
            } => {
                let Some((first, rest)) = points.split_first() else {
                    return Ok(());
                };
                if !points.iter().all(|p| p.x.is_finite() && p.y.is_finite()) {
                    return Ok(());
                }
                let mut path = Path::new();
                path.move_to(first.x, first.y);
                for point in rest {
                    path.line_to(point.x, point.y);
                }
                let mut paint = Paint::color(color);
                if let Some(width) = stroke_width {
                    if width.is_finite() && width > 0.0 && points.len() >= 2 {
                        paint.set_line_width(width);
                        self.canvas.stroke_path(&path, &paint);
                    }
                } else if points.len() >= 3 {
                    path.close();
                    self.canvas.fill_path(&path, &paint);
                }
            }

            Primitive::PreparedShape {
                path,
                stroke_width,
                color,
            } => {
                if let Some(path) = path.as_ref() {
                    let mut paint = Paint::color(color);
                    if let Some(width) = stroke_width {
                        paint.set_line_width(width);
                        self.canvas.stroke_path(path, &paint);
                    } else {
                        self.canvas.fill_path(path, &paint);
                    }
                }
            }
            Primitive::Image {
                bounds,
                clip,
                asset,
                presentation,
                colorize,
                scale,
                quad,
            } => {
                if let Some(crate::image::QuadBounds::Antialiased { clip, opacity, .. }) = quad
                    && opacity < 1.0
                {
                    return self.paint_group(clip, opacity, |renderer| {
                        renderer.images.draw(
                            &mut renderer.canvas,
                            &asset,
                            bounds,
                            scale,
                            presentation,
                            colorize,
                        )
                    });
                }
                if let Some(clip) = clip {
                    self.canvas.save();
                    self.canvas
                        .intersect_scissor(clip.x, clip.y, clip.width, clip.height);
                }
                let result = self.images.draw(
                    &mut self.canvas,
                    &asset,
                    bounds,
                    scale,
                    presentation,
                    colorize,
                );
                if clip.is_some() {
                    self.canvas.restore();
                }
                result?;
            }
            Primitive::Icon {
                bounds,
                asset,
                enabled,
                tint,
                scale,
            } => {
                self.images
                    .draw_icon(&mut self.canvas, asset, bounds, scale, enabled, tint)?;
            }
            Primitive::Vector {
                node,
                layout,
                scale,
            } => self.paint_vector(node, layout, scale)?,
            Primitive::Text {
                origin,
                text,
                paint,
                cell_clip,
                cell_fonts,
            } => {
                if let (Some(clip), Some(fonts)) = (cell_clip, cell_fonts)
                    && self.draw_shaped_cell(origin, text, paint, clip, fonts)?
                {
                    return Ok(());
                }
                if let Some(clip) = cell_clip {
                    self.canvas.save();
                    self.canvas
                        .intersect_scissor(clip.x, clip.y, clip.width, clip.height);
                }
                let result = self
                    .text
                    .fill_text(&mut self.canvas, origin.x, origin.y, text, paint);
                if cell_clip.is_some() {
                    self.canvas.restore();
                }
                let metrics = result.map_err(|error| format!("text drawing failed: {error}"))?;
                if !cfg!(any(target_os = "android", target_os = "ios"))
                    && let Some(clip) = cell_clip
                    && text.len() <= 128
                    && paint.text_align() == xrack_painter::Align::Left
                    && paint.text_baseline() == xrack_painter::Baseline::Top
                    && paint.letter_spacing() == 0.0
                    && self.display_batching
                    && self.can_cache_on_main_canvas()
                    && !self.retained_layers.vectors.opacity_passthrough
                    && paint.text_decoration().is_none()
                {
                    let transform = canvas_transform(&self.canvas);
                    if let Some([scale, sy]) = transform.axis_scales()
                        && scale == sy
                        && matches!(scale, 1.0 | 2.0 | 4.0)
                        && transform.translation() == [0.0, 0.0]
                        && crate::pixel_aligned(clip, scale)
                    {
                        self.glyph_masks.prime_fallback(
                            &mut self.canvas,
                            &self.text,
                            &metrics,
                            paint,
                            scale,
                        );
                    }
                }
            }
            Primitive::Label {
                node,
                bounds,
                direction,
                clip,
                rounded_clip,
                tint,
                scale,
                ..
            } => {
                let draw = |renderer: &mut Self| {
                    renderer.paint_group(clip, 1.0, |renderer| {
                        renderer.paint_label_at(node, bounds, direction, tint, scale)
                    })
                };
                if let Some(shape) = rounded_clip {
                    self.with_rounded_clip(shape, draw)?;
                } else {
                    draw(self)?;
                }
            }
            Primitive::Native {
                bounds,
                context,
                source,
            } => self.draw_native(bounds, context, wgpu::TextureFormat::Rgba8Unorm, source)?,
        }
        Ok(())
    }

    pub(crate) fn paint_custom(
        &mut self,
        node: &Node,
        item: &LayoutNode,
        path: &[usize],
        scale: f32,
    ) -> Result<(), String> {
        let bounds = item.bounds;
        if !usable_rect(bounds) {
            return Ok(());
        }
        let context = PaintContext {
            bounds: Rect::new(0.0, 0.0, bounds.width, bounds.height),
            scale,
            data: node.text("data").unwrap_or_default(),
            revision: node.int("revision").unwrap_or_default(),
        };
        if let Some(shader) = node
            .text("fragment-shader")
            .filter(|source| !source.is_empty())
        {
            return self.paint_shader_effect(node, bounds, context, shader, display_rgba);
        }
        let Some(name) = node.text("renderer") else {
            return Ok(());
        };
        let source = SOURCES.with(|sources| sources.borrow().get(name).and_then(Weak::upgrade));
        let Some(source) = source else {
            if name == LIT_LAYER {
                // Light positions are local to the layer. A parent zoom
                // changes the target density independently of the window DPI.
                let (_, effective) = self.native_texture_extent(bounds);
                return self.paint_shader_effect(
                    node,
                    bounds,
                    PaintContext {
                        scale: effective,
                        ..context
                    },
                    super::shader_effect::LAYER_LIGHTING,
                    linear_rgba,
                );
            }
            return Ok(());
        };
        match source.as_ref() {
            Source::Shader(shader) => {
                self.paint_shader_effect(node, bounds, context, shader, display_rgba)
            }
            Source::Geometry(source) => {
                let geometry = source(context);
                self.draw_placed_geometry(
                    geometry.iter().map(super::custom_item::Drawing::from),
                    bounds,
                    bounds,
                    context.scale,
                )
            }
            Source::Queued(source) => {
                let queue = self.queue.clone();
                self.draw_native(bounds, context, wgpu::TextureFormat::Rgba8Unorm, &|ctx| {
                    source(ctx, &queue)
                })
            }
            Source::Gpu(source) => self.draw_primitive(Primitive::Native {
                bounds,
                context,
                source: source.as_ref(),
            }),
            Source::Pass(source) => {
                let direct = path.len() == 1
                    && node.opacity() == 1.0
                    && !item.has_ancestor_clip_chain()
                    && item.clip.intersect(bounds) == bounds;
                self.draw_custom_pass(bounds, context, direct, source.as_ref())
            }
        }
        .map_err(|error| format!("custom renderer {name:?}: {error}"))
    }

    fn paint_shader_effect(
        &mut self,
        node: &Node,
        bounds: Rect,
        context: PaintContext<'_>,
        source: &str,
        uniform_color: fn(UiColor) -> [f32; 4],
    ) -> Result<(), String> {
        if cfg!(all(
            target_arch = "wasm32",
            target_os = "unknown",
            not(feature = "web-shaders")
        )) {
            return Err("Custom WGSL effects require the web-shaders feature".into());
        }
        let limit = xrack_runtime::SHADER_EFFECT_TEXTURE_LIMIT;
        if node.strings("texture-inputs").len() > limit {
            return Err(format!(
                "2D shader texture-inputs accepts at most {limit} slots"
            ));
        }
        let inputs: Vec<_> = node
            .sampled_texture_slots()
            .map(|name| {
                self.scene3d.item_color_texture(name).map(|texture| {
                    self.viewport_display_texture(texture)
                        .create_view(&Default::default())
                })
            })
            .collect();
        let program = self
            .shader_effects
            .program(&self.device, source, inputs.len().max(1))?;
        let uniforms = match node.properties.get("shader-uniforms") {
            Some(xrack_runtime::PropertyRef::Record(values)) => Some(values),
            _ => None,
        };
        let (size, scale) = self.native_texture_extent(bounds);
        crate::validate_extent(
            size[0],
            size[1],
            scale,
            self.device.limits().max_texture_dimension_2d,
        )?;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let (texture, _) =
            self.scene3d
                .transient_textures
                .acquire_render_view(&self.device, size, format);
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(format),
            ..Default::default()
        });
        let draw = program.prepare(
            view,
            [
                size[0] as f32,
                size[1] as f32,
                context.scale,
                context.revision as f32,
            ],
            inputs,
            uniforms,
            uniform_color,
        )?;
        if self.detach_composition() {
            self.window_passes
                .push(crate::frame::composition::Pass::Shader(draw));
        } else {
            let encoder = native_encoder(&mut self.custom_encoder, &self.device);
            draw.encode(&self.device, encoder);
        }
        self.composite_native_texture(bounds, texture, false)
    }

    pub(crate) fn compose_fullscreen_viewport(
        &mut self,
        root: &Node,
        layout: &LayoutNode,
        target: &wgpu::Texture,
        frame: crate::PaintFrame<'_>,
        bounds: Rect,
    ) -> Result<bool, String> {
        use crate::scene3d::retained_view::{ViewSize, viewport_format};

        if !matches!(
            target.format(),
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm
        ) || target.dimension() != wgpu::TextureDimension::D2
            || target.mip_level_count() != 1
            || target.sample_count() != 1
            || target.depth_or_array_layers() != 1
            || root.application_window
            || root.is_item_delegate()
            || layout.allows_overflow()
            || !crate::DisplayList::plain_window(root)
            || !crate::covers_frame(root, layout, bounds, frame.scale)
        {
            return Ok(false);
        }
        let mut children = layout.children_in_paint_order(root);
        let Some((index, node, item)) = children.next() else {
            return Ok(false);
        };
        let path = [index];
        if children.next().is_some()
            || node.kind != xrack_runtime::ItemKind::SceneView3D
            || !node.children.is_empty()
            || node.scene_texture_only()
            || node.boolean("__xr-spatial-ui", false)
            || node.scene_view_render_mode() != xrack_runtime::SceneViewRenderMode::Offscreen
            || !crate::covers_frame(node, item, bounds, frame.scale)
            || !crate::scene3d::is_opaque_viewport(node)
            || self
                .scene_item_textures
                .viewport_output(node, &path)
                .is_some()
        {
            return Ok(false);
        }
        let (camera, content, scissor) = scene_view_content(node, item.bounds);
        let pixels = [target.width(), target.height()];
        let format = viewport_format(&self.device, node);
        if content != bounds
            || scissor.is_some()
            || format != crate::scene3d::COLOR_FORMAT
            || crate::scene3d::texture_extent(
                node,
                pixels,
                self.device.limits().max_texture_dimension_2d,
            ) != pixels
        {
            return Ok(false);
        }
        let logical_size = [bounds.width, bounds.height];
        let owner = crate::scene3d::effect_history::Owner {
            path: &path,
            generation: self.scene_generation,
            scope: [self.geometry_row, self.effect_mount],
            id: node.element_id(),
            capture: None,
            logical_size,
            revision: node.int("scene-effect-history-revision").unwrap_or(0),
        };
        let context = PaintContext {
            bounds,
            scale: frame.scale,
            data: "",
            revision: 0,
        };
        let size = ViewSize {
            pixels,
            logical: logical_size,
            scissor,
            format,
        };
        let Some(output) = self.render_scene_output(
            node,
            context,
            camera,
            owner,
            size,
            frame.scale,
            (item, frame),
            SceneOutput::Paint,
        )?
        else {
            return Ok(false);
        };
        self.scene_texture_sizes.record(node, pixels, false);
        if self.allow_offscreen_alias
            && output.texture.format() == target.format()
            && output
                .texture
                .usage()
                .contains(wgpu::TextureUsages::COPY_SRC)
            && let Some(reader) = output.readers.upgrade()
        {
            self.viewport_blit.release_source();
            self.offscreen_alias = Some(crate::OffscreenFrame {
                texture: output.texture,
                _reader: Some(reader),
            });
        } else {
            self.blit_fullscreen_viewport(output.texture, target);
        }
        Ok(true)
    }

    pub(crate) fn blit_fullscreen_viewport(
        &mut self,
        source: wgpu::Texture,
        target: &wgpu::Texture,
    ) {
        let encoder = native_encoder(&mut self.custom_encoder, &self.device);
        let copied = self
            .viewport_blit
            .encode(&self.device, encoder, source, target);
        self.scene3d.stats.viewport_copies += u64::from(copied);
        self.scene3d.stats.viewport_texture_composites += 1;
        self.scene3d.stats.viewport_blits += 1;
    }

    pub(crate) fn paint_scene3d(
        &mut self,
        node: &Node,
        item: &LayoutNode,
        path: &[usize],
        frame: crate::PaintFrame<'_>,
    ) -> Result<(), String> {
        let scale = frame.scale;
        use crate::scene3d::retained_view::{
            INLINE_COPY, Sampling, ViewInputs, ViewSize, ViewTexture, viewport_format,
        };

        let bounds = item.bounds;
        if !usable_rect(bounds) {
            self.scene_texture_sizes.record(node, [0; 2], false);
            return Ok(());
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            use crate::compilation::{GameProgram as P, Priority};
            if self.scene_extensions.ambient_occlusion(node) {
                self.compilation
                    .prime(&self.device, P::AmbientOcclusion, Priority::Soon);
            }
            if node.properties.contains_key("scene-tone-map") {
                self.compilation
                    .prime(&self.device, P::Display, Priority::Soon);
            }
            if node.boolean("bloom", false) {
                self.compilation
                    .prime(&self.device, P::Bloom, Priority::Background);
            }
            if node.boolean("depth-of-field", false) {
                self.compilation
                    .prime(&self.device, P::DepthOfField, Priority::Background);
            }
            if node.boolean("scene-grid", false) {
                self.compilation
                    .prime(&self.device, P::Grid, Priority::Background);
            }
        }
        let (camera, content, scissor) = scene_view_content(node, bounds);
        let background = crate::scene3d::background(node);
        let alpha = background.0.to_be_bytes()[3];
        if content != bounds && alpha == 255 {
            fill_rect(&mut self.canvas, bounds, &Paint::color(color(background)));
        } else if content != bounds && alpha != 0 {
            let right = content.x + content.width;
            let bottom = content.y + content.height;
            let bars = [
                Rect {
                    width: content.x - bounds.x,
                    ..bounds
                },
                Rect {
                    x: right,
                    width: bounds.x + bounds.width - right,
                    ..bounds
                },
                Rect {
                    x: content.x,
                    width: content.width,
                    height: content.y - bounds.y,
                    ..bounds
                },
                Rect {
                    x: content.x,
                    y: bottom,
                    width: content.width,
                    height: bounds.y + bounds.height - bottom,
                },
            ];
            let paint = Paint::color(color(background));
            for bar in bars.into_iter().filter(|bar| usable_rect(*bar)) {
                fill_rect(&mut self.canvas, bar, &paint);
            }
        }
        if !usable_rect(content) {
            self.scene_texture_sizes.record(node, [0; 2], false);
            return Ok(());
        }
        if let Some(texture) = self.scene_item_textures.viewport_output(node, path) {
            let texture = self.viewport_display_texture(texture);
            self.composite_native_texture(content, texture, false)?;
            self.scene3d.stats.viewport_texture_composites += 1;
            return Ok(());
        }
        let (nominal, pixel_scale) = self.native_texture_extent(content);
        let texture_size = crate::scene3d::texture_extent(
            node,
            nominal,
            self.device.limits().max_texture_dimension_2d,
        );
        let context = PaintContext {
            bounds: content,
            scale,
            data: "",
            revision: 0,
        };
        let scope = [self.geometry_row, self.effect_mount];
        let effect_owner = crate::scene3d::effect_history::Owner {
            path,
            generation: self.scene_generation,
            scope,
            id: node.element_id(),
            capture: None,
            logical_size: [content.width, content.height],
            revision: node.int("scene-effect-history-revision").unwrap_or(0),
        };
        let format = viewport_format(&self.device, node);
        if format == crate::scene3d::COLOR_FORMAT
            && node.int("render-fps").unwrap_or(0) <= 0
            && node.scene_view_render_mode() != xrack_runtime::SceneViewRenderMode::Offscreen
            && path.len() == 1
            && node.opacity() == 1.0
            && !item.has_ancestor_clip_chain()
            && item.clip.intersect(content) == content
            && texture_size == nominal
            && let Some(camera) = camera
            && let Some((target, origin, extent)) = self.inline_surface(content, scale)
            && let Some(geometry) =
                crate::scene3d::prepare_inline_geometry(node, &camera, target.format())
        {
            let recording = self.scene3d.begin_viewport_recording(node);
            self.scene3d
                .visit_viewport(effect_owner, node, false, false);
            self.viewport_textures
                .clear_disabled_temporal((path, self.scene_generation, scope), Sampling::default());
            // Draw and copy at the original window coordinates. Switching a
            // settled view to offscreen rendering changes edge pixels and
            // exposes a different effective texture size to the component.
            let size = ViewSize {
                pixels: extent,
                logical: effect_owner.logical_size,
                scissor,
                format: target.format(),
            };
            let retained = if frame.prepared_layout.is_some()
                && target.usage().contains(INLINE_COPY)
                && !self.using_capture_canvas()
                && self
                    .viewport_textures
                    .admit_stable(node, effect_owner, size, true)
            {
                let inputs = ViewInputs {
                    inline: Some((origin, [target.width(), target.height()])),
                    fps: 0,
                    reflections: Vec::new(),
                    items: self.scene3d.viewport_item_versions(node, &self.device),
                    extensions: Default::default(),
                    automatic_camera: crate::scene3d::retained_view::automatic_camera(node),
                };
                let result = self.viewport_textures.get(
                    &self.device,
                    node,
                    (path, self.scene_generation, scope),
                    size,
                    inputs,
                    (Sampling::default(), false),
                );
                self.viewport_textures
                    .observe_cache(effect_owner, result.as_ref());
                self.scene3d.stats.viewport_cache_allocations = self.viewport_textures.allocations;
                result
            } else {
                None
            };
            if !matches!(retained, Some(ViewTexture::Ready(_))) {
                fill_rect(&mut self.canvas, content, &Paint::color(color(background)));
            }
            self.submit_opacity_atlas();
            self.rectangle_batches.upload(&mut self.canvas)?;
            self.submit_canvas(&target);
            let view = target.create_view(&Default::default());
            let _gpu_scope = recording.as_ref().map(|recording| {
                self.viewport_gpu_timing.enter(
                    &self.device,
                    effect_owner.path,
                    effect_owner.id,
                    &recording.samples,
                    &recording.commands,
                )
            });
            let _gpu_scope = _gpu_scope.or_else(|| {
                self.viewport_gpu_timing
                    .tune_view(&self.device, effect_owner.path, effect_owner.id)
            });
            let encoder = native_encoder(&mut self.custom_encoder, &self.device);
            if let Some(ViewTexture::Ready(output)) = &retained {
                output.transfer_inline(encoder, &target, origin, true);
                self.scene3d.stats.viewport_cache_hits =
                    self.scene3d.stats.viewport_cache_hits.saturating_add(1);
                self.scene3d.finish_viewport_recording(
                    recording,
                    effect_owner,
                    ViewportRenderWork::Retained,
                    extent,
                );
                self.scene_texture_sizes.record(node, [0; 2], false);
                return Ok(());
            }
            self.scene3d.draw_inline(
                node,
                GpuPaintContext {
                    paint: context,
                    device: &self.device,
                    encoder,
                    target: &view,
                    size: extent,
                    format: target.format(),
                },
                &self.queue,
                effect_owner,
                camera,
                (origin, &geometry, scissor),
            );
            if let Some(ViewTexture::Render { output, .. }) = &retained {
                output.transfer_inline(encoder, &target, origin, false);
            }
            self.scene3d.finish_viewport_recording(
                recording,
                effect_owner,
                ViewportRenderWork::Inline,
                extent,
            );
            self.scene_texture_sizes.record(node, [0; 2], false);
            return Ok(());
        }
        let size = ViewSize {
            pixels: texture_size,
            logical: [content.width, content.height],
            scissor,
            format,
        };
        let viewport_pixels = u64::from(texture_size[0]) * u64::from(texture_size[1]);
        // A substantial offscreen viewport can render while the CPU records
        // the remaining UI. Keep captures and interdependent passes queued
        // together, and use at most one extra submission per frame.
        // The window worker owns the command encoder until submission.
        // Keep the scene producer and its UI consumers in that ordered job
        // instead of finishing the 3D encoder synchronously on the UI thread.
        let submit_early = self.overlap_viewports
            && !self.detach_composition()
            && !self.viewport_submitted_early
            && frame.damage.is_none()
            && self.custom_encoder.is_none()
            && !self.using_capture_canvas()
            && self.scene_item_textures.is_idle()
            && self.inline_target.as_ref().is_some_and(|target| {
                let window_pixels = u64::from(target.width()) * u64::from(target.height());
                viewport_pixels >= 256 * 1024 && viewport_pixels >= window_pixels.div_ceil(4)
            });
        let underlay = self
            .queue_underlay
            .as_ref()
            .filter(|texture| {
                let transform = canvas_transform(&self.canvas);
                self.inline_target.as_ref() == Some(*texture)
                    && !self.using_capture_canvas()
                    && frame.damage.is_none()
                    && camera.is_some()
                    && self.scene_item_textures.is_idle()
                    && !self.viewport_submitted_early
                    && self.custom_encoder.is_none()
                    && format == crate::scene3d::COLOR_FORMAT
                    && texture_size == [texture.width(), texture.height()]
                    && viewport_pixels >= 1024 * 1024
                    && content == bounds
                    && node.opacity() == 1.
                    && transform
                        .axis_scales()
                        .is_some_and(|[x, y]| x > 0. && y > 0.)
                    && transform.map_rect(content)
                        == Rect::new(0., 0., texture.width() as f32, texture.height() as f32)
                    && crate::scene3d::is_opaque_viewport(node)
            })
            .cloned();
        if let Some(output) = self.render_scene_output(
            node,
            context,
            camera,
            effect_owner,
            size,
            pixel_scale,
            (item, frame),
            underlay
                .as_ref()
                .map_or(SceneOutput::Paint, SceneOutput::Underlay),
        )? {
            self.scene_texture_sizes.record(
                node,
                [output.texture.width(), output.texture.height()],
                false,
            );
            if submit_early && !self.custom_encoder.is_none() {
                let _queue = crate::encoding::span(crate::encoding::Phase::SceneSubmit);
                xrack_runtime::update_profile::submit_gpu();
                let stage = crate::render_graph::Stage::Scene;
                self.submit_scene_prefix(stage);
                self.viewport_submitted_early = true;
                self.viewport_gpu_timing.submitted_scene();
            }
            if underlay.as_ref() == Some(&output.texture) {
                self.queue_underlay = None;
                self.scene3d.stats.direct_underlays += 1;
                return Ok(());
            }
            let retain_image = output.revision != 0 && !self.using_capture_canvas();
            let texture = self.viewport_display_texture(output.texture);
            self.composite_native_texture(content, texture, retain_image)?;
            self.scene3d.stats.viewport_texture_composites += 1;
        }
        Ok(())
    }

    pub(crate) fn render_scene_output(
        &mut self,
        node: &Node,
        context: PaintContext<'_>,
        camera: Option<SceneCamera>,
        effect_owner: crate::scene3d::effect_history::Owner<'_>,
        size: crate::scene3d::retained_view::ViewSize,
        pixel_scale: f32,
        (layout, paint_frame): (&LayoutNode, crate::PaintFrame<'_>),
        output_mode: SceneOutput<'_>,
    ) -> Result<Option<crate::scene3d::retained_view::ViewOutput>, String> {
        if !crate::SCENE_3D_ENABLED {
            return Err("3D texture sources require the web-3d feature".into());
        }
        use crate::scene3d::retained_view::{Sampling, ViewInputs, ViewOutput, ViewTexture};
        let _scene = crate::encoding::span(crate::encoding::Phase::Scene);
        let _feature_view = crate::feature_profile::viewport(node.element_id());

        let [width, height] = size.pixels;
        crate::validate_extent(
            width,
            height,
            pixel_scale,
            self.device.limits().max_texture_dimension_2d,
        )?;
        let panels = self.prepare_spatial_snapshots(node, layout, effect_owner, paint_frame)?;
        let recording = self.scene3d.begin_viewport_recording(node);
        let _gpu_scope = recording.as_ref().map(|recording| {
            self.viewport_gpu_timing.enter(
                &self.device,
                effect_owner.path,
                effect_owner.id,
                &recording.samples,
                &recording.commands,
            )
        });
        let _gpu_scope = _gpu_scope.or_else(|| {
            self.viewport_gpu_timing
                .tune_view(&self.device, effect_owner.path, effect_owner.id)
        });
        let history = crate::scene3d::has_effect_history(node);
        let feedback = history || crate::scene3d::has_effect_clock(node);
        let animate_feedback = feedback && node.boolean("scene-effect-animate", false);
        let internal_passes = !node.scene_internal_passes_disabled();
        let original_node = node;
        let prepared_sky = if internal_passes
            && camera.is_some()
            && matches!(
                node.properties.get("environment-sky"),
                Some(xrack_runtime::PropertyRef::SceneSky(_))
            ) {
            let encoder = native_encoder(&mut self.custom_encoder, &self.device);
            let (prepared, needs_redraw) = self.scene3d.prepare_program_sky(
                node,
                (&self.device, &self.queue, encoder),
                effect_owner,
            );
            self.needs_redraw |= needs_redraw;
            prepared
        } else {
            None
        };
        let node = prepared_sky.as_ref().unwrap_or(node);
        let no_reads = BTreeSet::new();
        let mut reflections = if crate::scene3d::has_scene_reflections(node) {
            let encoder = native_encoder(&mut self.custom_encoder, &self.device);
            self.scene3d.capture_reflections(
                node,
                (&self.device, &self.queue, encoder),
                (effect_owner, size.pixels),
                camera,
                context,
                (
                    match &output_mode {
                        SceneOutput::Paint | SceneOutput::Underlay(_) => &no_reads,
                        SceneOutput::Export { reads, .. } => reads,
                    },
                    &panels,
                ),
            )
        } else {
            crate::scene3d::ReflectionFrame::default()
        };
        self.needs_redraw |= reflections.needs_redraw;
        let mut underlay = None;
        let export = match output_mode {
            SceneOutput::Paint => false,
            SceneOutput::Underlay(texture) => {
                underlay = Some(texture);
                false
            }
            SceneOutput::Export {
                color,
                reads,
                captures,
            } => {
                if !reads.is_empty() {
                    let encoder = native_encoder(&mut self.custom_encoder, &self.device);
                    *captures = self.scene3d.prepare_capture_exports(
                        node,
                        (&self.device, &self.queue, encoder),
                        (effect_owner, size.pixels, camera, context),
                        &mut reflections,
                        (reads, &panels),
                    );
                }
                if !color {
                    self.scene3d.finish_viewport_recording(
                        recording,
                        effect_owner,
                        ViewportRenderWork::Offscreen,
                        size.pixels,
                    );
                    return Ok(None);
                }
                true
            }
        };
        let capture_feedback = crate::scene3d::has_capture_feedback(node);
        let animate_captures = capture_feedback
            && node.boolean("scene-effect-animate", false)
            && self.scene3d.animate_view_captures(
                node,
                &self.device,
                (size.pixels, size.logical, camera),
                &mut reflections.captures,
            );
        let cubes = reflections.cubes;
        self.scene3d
            .visit_viewport(effect_owner, node, history, animate_feedback);
        let sampling = camera
            .filter(|_| internal_passes)
            .map_or_else(Sampling::default, |_| Sampling::from_node(node))
            .with_feedback(
                feedback || capture_feedback,
                animate_feedback || animate_captures,
            );
        let owner = (
            effect_owner.path,
            effect_owner.generation,
            effect_owner.scope,
        );
        self.viewport_textures
            .clear_disabled_temporal(owner, sampling);
        let regular_window = paint_frame.prepared_layout.is_some()
            && !export
            && !sampling.is_active()
            && !feedback
            && !capture_feedback
            && prepared_sky.is_none()
            && !self.using_capture_canvas()
            && self
                .scene_extensions
                .cacheable(node.strings("render-extensions"));
        let fps = if regular_window && node.boolean("cache-rendering", true) {
            node.int("render-fps").unwrap_or(0).clamp(0, 1000) as u32
        } else {
            0
        };
        let automatic = regular_window
            && fps == 0
            && (underlay.is_none() || !self.allow_offscreen_alias)
            && self
                .viewport_textures
                .admit_stable(node, effect_owner, size, false);
        let cached = if export
            || sampling.is_active()
            || automatic
            || fps > 0
            || node.boolean("cache-rendering", false)
        {
            self.scene3d.prepare_view_capture_extensions(
                node,
                &self.device,
                (size.pixels, size.logical, camera),
                &mut reflections.captures,
            );
            let main_extensions = node
                .strings("render-extensions")
                .iter()
                .map(String::as_str)
                .filter(|_| internal_passes);
            let capture_extensions = reflections.captures.extension_inputs();
            let extensions =
                self.scene_extensions.selected(main_extensions.chain(
                    capture_extensions.flat_map(|(_, names)| names.iter().map(String::as_str)),
                ));
            let redraws = &self.scene3d.extension_redraws;
            let must_draw = self.scene3d.requests_path_sample(effect_owner)
                || redraws.requested(effect_owner)
                || (redraws.active()
                    && reflections.captures.extension_inputs().any(|(capture, _)| {
                        redraws.requested(crate::scene3d::effect_history::Owner {
                            capture: Some(capture),
                            ..effect_owner
                        })
                    }));
            let automatic_camera = crate::scene3d::retained_view::automatic_camera(node);
            let target = self.viewport_textures.get(
                &self.device,
                node,
                owner,
                size,
                ViewInputs {
                    inline: None,
                    fps,
                    reflections: crate::scene3d::reflection_capture::cube_revisions(&cubes),
                    items: self.scene3d.viewport_item_versions(node, &self.device),
                    extensions,
                    automatic_camera,
                },
                (sampling, must_draw),
            );
            if automatic {
                self.viewport_textures
                    .observe_cache(effect_owner, target.as_ref());
            }
            self.scene3d.stats.viewport_cache_allocations = self.viewport_textures.allocations;
            target
        } else {
            None
        };
        let (output, sample) = match cached {
            Some(ViewTexture::Ready(output)) => {
                if let Some(m) =
                    crate::feature_profile::begin(node.element_id().unwrap_or("viewport"))
                {
                    m.finish("retained", 0, 0);
                }
                if capture_feedback {
                    self.scene3d.keep_view_capture_history(effect_owner, node);
                }
                self.scene3d.stats.viewport_cache_hits =
                    self.scene3d.stats.viewport_cache_hits.saturating_add(1);
                self.scene3d.finish_viewport_recording(
                    recording,
                    effect_owner,
                    ViewportRenderWork::Retained,
                    size.pixels,
                );
                return Ok(Some(output));
            }
            Some(ViewTexture::Reprocess(output, frame)) => {
                let view = output.attachment();
                let encoder = native_encoder(&mut self.custom_encoder, &self.device);
                let updated = self.scene3d.reprocess_display(
                    node,
                    &mut GpuPaintContext {
                        paint: context,
                        device: &self.device,
                        encoder,
                        target: view,
                        size: size.pixels,
                        format: size.format,
                    },
                    &self.queue,
                    &frame,
                );
                if let Some(updated) = updated {
                    self.viewport_textures.keep_display_frame(&output, updated);
                }
                self.scene3d.finish_viewport_recording(
                    recording,
                    effect_owner,
                    ViewportRenderWork::DisplayOnly,
                    size.pixels,
                );
                return Ok(Some(output));
            }
            Some(ViewTexture::Render {
                output,
                sample,
                needs_redraw,
            }) => {
                self.needs_redraw |= needs_redraw;
                (output, sample)
            }
            None if export => return Ok(None),
            // Keep retained outputs and histories immutable. Only an ordinary
            // unshared one-to-one draw may replace the screen clear.
            None if underlay.is_some()
                && !sampling.is_active()
                && panels.is_empty()
                && !node.boolean("cache-rendering", false)
                && !crate::scene3d::has_scene_reflections(node)
                && self.canvas.take_opaque_background(size.pixels) =>
            {
                let Some(target) = underlay else {
                    return Err("missing viewport underlay".into());
                };
                (ViewOutput::transient(target.clone()), None)
            }
            None => {
                let (texture, _) = self.scene3d.transient_textures.acquire_render_view(
                    &self.device,
                    size.pixels,
                    size.format,
                );
                (ViewOutput::transient(texture), None)
            }
        };
        let view = output.attachment();
        let detachable = self.detach_composition();
        let track = (detachable
            || cfg!(not(target_family = "wasm"))
                && (crate::rdg::adaptive() || crate::rdg::capturing())
                && !self.using_capture_canvas())
            && internal_passes
            && !export
            && !feedback
            && size.scissor.is_none()
            && panels.is_empty()
            && self
                .scene_extensions
                .deferred_display(node.strings("render-extensions"))
            && !node.boolean("collision-debug", false)
            && !node.properties.contains_key("__xr-physics-debug-lines");
        // A cache hit returned above. A redraw owns fresh bindings even
        // when the output texture and its display lease survive this frame.
        let late_scene = track && crate::viewport_gpu_timing::deferred::available();
        let defer = (detachable || late_scene)
            && track
            && _gpu_scope.is_none()
            && recording.is_none()
            && output.revision == 0;
        crate::rdg::event(|| {
            serde_json::json!({
                "type":"display_handoff","deferred":defer,"late_scene":late_scene,"tracked":track,
                "timing":_gpu_scope.is_some()||recording.is_some(),"revision":output.revision
            })
        });
        if track {
            self.scene3d.arm_window_display(view, defer);
        }
        let prior_commands = self.custom_encoder.has_packets();
        #[cfg(not(target_family = "wasm"))]
        let placement = if late_scene && self.scene_budget() != crate::rdg::GraphBudget::default() {
            crate::rdg::ViewAllocator::new(
                &self.compute,
                self.scene_budget(),
                self.custom_encoder.previous_heap(),
            )
        } else {
            None
        };
        let encoder = native_encoder(&mut self.custom_encoder, &self.device);
        let scope = crate::viewport_gpu_timing::deferred::Scope::start(
            &self.device,
            encoder,
            late_scene,
            prior_commands,
        );
        #[cfg(not(target_family = "wasm"))]
        if let Some(active) = &scope {
            active.configure(self.scene_queue.enabled(&self.compute), placement);
        }
        let (frame, extension_redraw) = self.scene3d.draw(
            node,
            GpuPaintContext {
                paint: context,
                device: &self.device,
                encoder,
                target: view,
                size: size.pixels,
                format: size.format,
            },
            &self.queue,
            effect_owner,
            camera,
            (&cubes, sample.as_ref(), reflections.captures),
            (
                output.revision != 0 && sampling.retains_display(node),
                size.scissor,
                &panels,
            ),
        );
        if track || scope.is_some() {
            let draw = if track {
                self.scene3d.take_window_display()
            } else {
                None
            };
            self.custom_encoder
                .window_display(&self.device, scope, draw);
        }
        if extension_redraw {
            self.scene3d
                .extension_redraws
                .request(effect_owner, original_node);
        }
        if let Some(frame) = frame {
            self.viewport_textures.keep_display_frame(&output, frame);
        }
        self.scene3d.finish_viewport_recording(
            recording,
            effect_owner,
            ViewportRenderWork::Offscreen,
            size.pixels,
        );
        Ok(Some(output))
    }

    pub(crate) fn viewport_display_texture(&mut self, source: wgpu::Texture) -> wgpu::Texture {
        if source.format() == wgpu::TextureFormat::Rgba8Unorm {
            return source;
        }
        let (output, refresh) = self
            .viewport_textures
            .display_target(&self.device, &source)
            .unwrap_or_else(|| {
                let size = [source.width(), source.height()];
                let (texture, _) = self.scene3d.transient_textures.acquire(&self.device, size);
                (texture, true)
            });
        if refresh {
            let encoder = native_encoder(&mut self.custom_encoder, &self.device);
            let target = output.create_view(&Default::default());
            self.scene3d.resolve_viewport_display(
                &self.device,
                encoder,
                (&source.create_view(&Default::default()), &target),
            );
        }
        output
    }

    fn draw_native(
        &mut self,
        bounds: Rect,
        context: PaintContext<'_>,
        format: wgpu::TextureFormat,
        source: &(impl Fn(GpuPaintContext<'_>) -> Result<(), String> + ?Sized),
    ) -> Result<(), String> {
        let extent = self.native_texture_extent(bounds);
        self.draw_native_at_size(bounds, context, format, extent, true, source)
    }

    fn native_texture_extent(&self, bounds: Rect) -> ([u32; 2], f32) {
        // Follow the effective canvas scale for nested transforms as well as HiDPI.
        let scale = canvas_transform(&self.canvas).max_scale();
        (
            [
                (bounds.width * scale).ceil() as u32,
                (bounds.height * scale).ceil() as u32,
            ],
            scale,
        )
    }

    fn draw_native_at_size(
        &mut self,
        bounds: Rect,
        context: PaintContext<'_>,
        format: wgpu::TextureFormat,
        (size, scale): ([u32; 2], f32),
        clear_reused: bool,
        source: &(impl Fn(GpuPaintContext<'_>) -> Result<(), String> + ?Sized),
    ) -> Result<(), String> {
        let limit = self.device.limits().max_texture_dimension_2d;
        crate::validate_extent(size[0], size[1], scale, limit)?;
        let (texture, reused) =
            self.scene3d
                .transient_textures
                .acquire_render_view(&self.device, size, format);
        self.draw_native_texture(
            bounds,
            context,
            format,
            texture,
            clear_reused && reused,
            source,
        )
    }

    fn draw_native_texture(
        &mut self,
        bounds: Rect,
        context: PaintContext<'_>,
        format: wgpu::TextureFormat,
        texture: wgpu::Texture,
        clear: bool,
        source: &(impl Fn(GpuPaintContext<'_>) -> Result<(), String> + ?Sized),
    ) -> Result<(), String> {
        let size = [texture.width(), texture.height()];
        let target = texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(format),
            ..Default::default()
        });
        let encoder = native_encoder(&mut self.custom_encoder, &self.device);
        // Preserve the same transparent starting surface as a fresh texture.
        if clear {
            let _clear = xrack_painter::renderer::timing::render(
                encoder,
                &wgpu::RenderPassDescriptor {
                    label: Some("XRack clear recycled custom target"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &target,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                },
            );
        }
        source(GpuPaintContext {
            paint: context,
            device: &self.device,
            encoder,
            target: &target,
            size,
            format,
        })?;
        self.composite_native_texture(bounds, texture, false)
    }

    fn composite_native_texture(
        &mut self,
        bounds: Rect,
        texture: wgpu::Texture,
        retain_image: bool,
    ) -> Result<(), String> {
        let info = ImageInfo::new(
            ImageFlags::PREMULTIPLIED,
            texture.width() as usize,
            texture.height() as usize,
            PixelFormat::Rgba8,
        );
        let image = if retain_image {
            self.viewport_textures
                .canvas_image(&mut self.canvas, texture, info)
        } else {
            self.canvas.create_image_from_native_texture(texture, info)
        }
        .map_err(|error| format!("could not import the custom texture: {error}"))?;
        let paint = Paint::image(
            image,
            bounds.x,
            bounds.y,
            bounds.width,
            bounds.height,
            0.0,
            1.0,
        );
        fill_rect(&mut self.canvas, bounds, &paint);
        if !retain_image {
            self.canvas.delete_image(image);
        }
        Ok(())
    }

    fn draw_custom_pass(
        &mut self,
        bounds: Rect,
        context: PaintContext<'_>,
        direct: bool,
        source: &PassSource,
    ) -> Result<(), String> {
        if direct && let Some((target, origin, extent)) = self.inline_surface(bounds, context.scale)
        {
            self.submit_opacity_atlas();
            self.rectangle_batches.upload(&mut self.canvas)?;
            self.submit_canvas(&target);
            let view = target.create_view(&Default::default());
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("XRack inline custom pass"),
                });
            record_gpu_pass(
                GpuPaintContext {
                    paint: context,
                    device: &self.device,
                    encoder: &mut encoder,
                    target: &view,
                    size: extent,
                    format: target.format(),
                },
                Some(origin),
                source,
            )?;
            xrack_runtime::update_profile::submit_gpu();
            crate::render_graph::Submission::one(
                &self.queue,
                crate::render_graph::Stage::Scene,
                Some(encoder.finish()),
            );
            return Ok(());
        }
        self.draw_native(bounds, context, wgpu::TextureFormat::Rgba8Unorm, &|ctx| {
            record_gpu_pass(ctx, None, source)
        })
    }

    fn inline_surface(
        &self,
        bounds: Rect,
        scale: f32,
    ) -> Option<(wgpu::Texture, [u32; 2], [u32; 2])> {
        let target = self.inline_target.as_ref()?;
        let device_rect = bounds.scaled(scale);
        let extent = [device_rect.width as u32, device_rect.height as u32];
        let origin = [device_rect.x as u32, device_rect.y as u32];
        (bounds.x >= 0.0
            && bounds.y >= 0.0
            && extent[0] > 0
            && extent[1] > 0
            && crate::pixel_aligned(bounds, scale)
            && crate::has_device_scale(canvas_transform(&self.canvas), scale)
            && origin[0].saturating_add(extent[0]) <= target.width()
            && origin[1].saturating_add(extent[1]) <= target.height())
        .then(|| (target.clone(), origin, extent))
    }
}

pub(crate) fn native_encoder<'a>(
    encoder: &'a mut crate::frame::composition::SceneEncoder,
    device: &wgpu::Device,
) -> &'a mut wgpu::CommandEncoder {
    encoder.get_or_insert_with(|| {
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("XRack custom draw commands"),
        })
    })
}

fn record_gpu_pass(
    ctx: GpuPaintContext<'_>,
    origin: Option<[u32; 2]>,
    source: &PassSource,
) -> Result<(), String> {
    let inline = origin.is_some();
    let [x, y] = origin.unwrap_or_default();
    let [width, height] = ctx.size;
    let mut pass = xrack_painter::renderer::timing::render(
        ctx.encoder,
        &wgpu::RenderPassDescriptor {
            label: Some("XRack custom GPU pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: ctx.target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: if inline {
                        wgpu::LoadOp::Load
                    } else {
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                    },
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        },
    );
    pass.set_viewport(x as f32, y as f32, width as f32, height as f32, 0.0, 1.0);
    pass.set_scissor_rect(x, y, width, height);
    source(GpuPassContext {
        paint: ctx.paint,
        device: ctx.device,
        pass: &mut pass,
        format: ctx.format,
        size: ctx.size,
        inline,
    })
}

pub(super) fn usable_rect(bounds: Rect) -> bool {
    bounds.width > 0.0
        && bounds.height > 0.0
        && [bounds.x, bounds.y, bounds.width, bounds.height]
            .into_iter()
            .all(f32::is_finite)
}

fn fill_rect(canvas: &mut Canvas<WGPURenderer>, bounds: Rect, paint: &Paint) {
    if usable_rect(bounds) {
        let mut path = Path::new();
        path.rect(bounds.x, bounds.y, bounds.width, bounds.height);
        canvas.fill_path(&path, paint);
    }
}

impl Renderer {
    pub(crate) fn cell_shaping_scale(&self, transform: crate::CanvasTransform) -> Option<f32> {
        if cfg!(any(target_os = "android", target_os = "ios"))
            || !self.display_batching
            || !self.can_cache_on_main_canvas()
            || self.glyph_masks.defer_preparation
            || self.retained_layers.vectors.opacity_passthrough
        {
            return None;
        }
        let [scale, sy] = transform.axis_scales()?;
        (scale == sy && matches!(scale, 1.0 | 2.0 | 4.0) && transform.translation() == [0.0, 0.0])
            .then_some(scale)
    }

    fn draw_shaped_cell(
        &mut self,
        origin: Point,
        text: &str,
        paint: &Paint,
        clip: Rect,
        fonts: &crate::text::CellFonts,
    ) -> Result<bool, String> {
        if text.len() > 128
            || paint.text_align() != xrack_painter::Align::Left
            || paint.text_baseline() != xrack_painter::Baseline::Top
            || paint.letter_spacing() != 0.0
            || !paint.text_decoration().is_none()
        {
            return Ok(false);
        }
        let transform = canvas_transform(&self.canvas);
        let Some(scale) = self.cell_shaping_scale(transform) else {
            return Ok(false);
        };
        if !crate::pixel_aligned(clip, scale) {
            return Ok(false);
        }
        let measurement_scale = crate::cell_glyphs::measurement_scale(scale);
        let settings = crate::cell_glyphs::Settings {
            font_size: paint.font_size().to_bits(),
            measurement_scale: measurement_scale.to_bits(),
            fonts: self.text.registered_font_counts(),
            cell_fonts: Some(*fonts),
        };
        let positions = {
            let mut cache = self.text.cell_glyphs.borrow_mut();
            let Some(run) = cache.portable_run(text, settings, || {
                self.text
                    .shape_cell(text, paint.font_size() * measurement_scale, fonts)
            }) else {
                return Ok(false);
            };
            crate::cell_glyphs::placed_glyphs(
                run.glyphs.iter().copied(),
                run.baseline,
                [origin.x, origin.y],
                measurement_scale,
            )
            .collect::<Vec<_>>()
        };
        self.canvas.save();
        self.canvas
            .intersect_scissor(clip.x, clip.y, clip.width, clip.height);
        // Preserve consecutive font runs and the original cell scissor.
        let result = positions.chunk_by(|a, b| a.0 == b.0).try_for_each(|run| {
            self.canvas.fill_glyph_run(
                run[0].0,
                &[],
                run.iter()
                    .map(|&(_, glyph_id, x, y)| xrack_painter::PositionedGlyph { x, y, glyph_id }),
                paint,
            )
        });
        self.canvas.restore();
        result.map_err(|error| format!("text drawing failed: {error}"))?;
        self.glyph_masks.prime_positioned(
            &mut self.canvas,
            &self.text,
            positions
                .iter()
                .map(|&(font, id, x, y)| (font, id, x, y, true)),
            paint,
            scale,
        );
        Ok(true)
    }
}
