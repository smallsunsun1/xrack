//! Send only immutable Canvas paint data to the worker. Its renderer, Nodes,
//! layout and font context are all created on the worker thread.
use super::canvas::CanvasViewportClip;
use crate::{PaintFrame, RenderDevice, Renderer, text::CanvasFonts, theme::Palette};
use std::sync::mpsc;
use xrack_layout::{Interaction, Rect, Size};
use xrack_runtime::{
    Brush, CanvasPaintData, Color, Image, ImageAsset, ImageFit, ImageRendering, ItemKind,
    LayoutDirection, Length, Node, ProjectedCanvasDash, TextureData2D, Transform2D, Value,
};

macro_rules! paint_properties {
    ($($name:ident($ty:ty)),+ $(,)?) => {
        enum PaintProperty { $($name($ty)),+ }

        impl PaintProperty {
            fn freeze(value: &Value) -> Option<Self> {
                Some(match value {
                    $(Value::$name(value) => Self::$name(value.clone()),)+
                    Value::IntModel(model) => Self::IntList(model.snapshot()),
                    Value::StringModel(model) => Self::StringList(model.snapshot()),
                    Value::ImageAsset(asset) => Self::Image(match asset.frame(0) {
                        ImageAsset::Embedded(image) => image,
                        ImageAsset::Loaded(image) => Image::Loaded(image),
                        ImageAsset::Animated(_) => return None,
                    }),
                    _ => return None,
                })
            }

            fn thaw(self) -> Value {
                match self { $(Self::$name(value) => Value::$name(value)),+ }
            }
        }
    };
}

paint_properties! {
    Bool(bool), Int(i64), Float(f64), Length(Length), String(String),
    IntList(Vec<i64>), StringList(Vec<String>), Color(Color), Brush(Brush),
    Image(Image), ImageFit(ImageFit), ImageRendering(ImageRendering),
    TextureData2D(TextureData2D), Transform2D(Transform2D), CanvasPaint(Box<CanvasPaintData>),
    CanvasDashPattern(Box<[f32]>), ProjectedCanvasDash(Box<ProjectedCanvasDash>),
}

pub(super) struct PaintNode {
    kind: ItemKind,
    properties: Vec<(&'static str, PaintProperty)>,
    children: Vec<PaintNode>,
}

impl PaintNode {
    pub(super) fn freeze(node: &Node, children: impl IntoIterator<Item = Self>) -> Option<Self> {
        let properties = node
            .properties
            .iter()
            .filter(|(name, _)| {
                !matches!(
                    **name,
                    "__canvas-threaded" | "__canvas-tile-width" | "__canvas-tile-height"
                )
            })
            .map(|(&name, value)| Some((name, PaintProperty::freeze(value)?)))
            .collect::<Option<_>>()?;
        Some(Self {
            kind: node.kind,
            properties,
            children: children.into_iter().collect(),
        })
    }

    pub(super) fn subtree(node: &Node) -> Option<Self> {
        Self::freeze(
            node,
            node.children
                .iter()
                .map(Self::subtree)
                .collect::<Option<Vec<_>>>()?,
        )
    }

    fn thaw(self) -> Node {
        let mut node = Node::new(self.kind, None);
        node.properties.extend(
            self.properties
                .into_iter()
                .map(|(name, value)| (name, value.thaw())),
        );
        node.children = self.children.into_iter().map(Self::thaw).collect();
        node
    }
}

pub(super) struct Work {
    pub(super) id: u64,
    pub(super) content: PaintNode,
    pub(super) area: Rect,
    pub(super) viewport: Option<CanvasViewportClip>,
    pub(super) origin: [f32; 2],
    pub(super) scale: f32,
    pub(super) direction: Option<LayoutDirection>,
    pub(super) theme: Palette,
    pub(super) fonts: CanvasFonts,
}

impl Work {
    #[cfg(not(target_arch = "wasm32"))]
    fn render(self, renderer: &mut Renderer) -> Result<wgpu::Texture, String> {
        let mut window = Node::new(ItemKind::Window, None);
        window.properties.insert("background", Color(0).into());
        if let Some(direction) = self.direction {
            window
                .properties
                .insert("layout-direction", direction.into());
        }
        self.fonts.apply(renderer, &mut window);
        let mut content = self.content.thaw();
        let local = [
            f64::from(self.origin[0]) - f64::from(self.area.x),
            f64::from(self.origin[1]) - f64::from(self.area.y),
        ];
        let [x, y] = local.map(|value| f64::from(value as f32));
        content.properties.insert("x", Length(x).into());
        content.properties.insert("y", Length(y).into());
        // Keep the device-pixel phase when layout narrows a large tile origin.
        let [dx, dy] = [local[0] - x, local[1] - y];
        if dx != 0.0 || dy != 0.0 {
            let transform = match content.properties.get("transform") {
                Some(Value::Transform2D(transform)) => *transform,
                _ => Transform2D::IDENTITY,
            };
            let phase = Transform2D::translation(Length(dx), Length(dy));
            content
                .properties
                .insert("transform", transform.then(phase).into());
        }
        window.children.push(content);
        let input = Interaction::default();
        renderer.text.set_window(&window);
        let layout = renderer.layout_with_input(
            &window,
            Size::new(self.area.width, self.area.height),
            &input,
        );
        let texture = renderer.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("XRack threaded Canvas"),
            size: wgpu::Extent3d {
                width: (self.area.width * self.scale).round() as u32,
                height: (self.area.height * self.scale).round() as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let origin = [
            (self.area.x * self.scale).round(),
            (self.area.y * self.scale).round(),
        ];
        let previous_viewport =
            std::mem::replace(&mut renderer.canvas_surface_viewport, self.viewport);
        let result = renderer.with_canvas_pixel_offset(origin, |renderer| {
            renderer.paint_frame(
                &window,
                &layout,
                &texture,
                PaintFrame {
                    input: &input,
                    scale: self.scale,
                    theme: self.theme.with_window(Color(0)),
                    transitions: None,
                    indicator_phase: None,
                    cleared_background: None,
                    damage: None,
                    prepared_layout: None,
                },
            )
        });
        renderer.canvas_surface_viewport = previous_viewport;
        result?;
        // The same device queue will sample the texture in a later UI frame.
        // Its submission is already ordered after this worker's painting.
        Ok(texture)
    }
}

pub(super) struct Finished {
    pub(super) id: u64,
    pub(super) texture: Result<wgpu::Texture, String>,
}

pub(super) struct Worker {
    pub(super) submit: mpsc::SyncSender<Work>,
    pub(super) finished: mpsc::Receiver<Finished>,
}

impl Worker {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn start(device: RenderDevice, depth: usize) -> Option<Self> {
        let (submit, jobs) = mpsc::sync_channel::<Work>(depth);
        let (complete, finished) = mpsc::sync_channel(depth);
        std::thread::Builder::new()
            .name("xrack-canvas".into())
            .spawn(move || {
                let mut renderer = Renderer::with_device(device);
                while let Ok(work) = jobs.recv() {
                    let id = work.id;
                    let texture = match &mut renderer {
                        Ok(renderer) => work.render(renderer),
                        Err(error) => Err(error.clone()),
                    };
                    if complete.send(Finished { id, texture }).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self { submit, finished })
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn start(_: RenderDevice, _: usize) -> Option<Self> {
        None
    }
}
