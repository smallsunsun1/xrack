//! A sorted mesh stream for canvas layers and planar artwork in a 3D scene.
mod book;
mod indirect;
mod mix;
use super::{Projection, Surface, Usage, data, w};
use crate::game::art2d::*;
use crate::renderer::{self, SceneExtensionRender, SceneRenderExtension};
pub use book::{Actor, Appearance, Mounted};
pub use indirect::Indirect;
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    rc::Rc,
    sync::Arc,
};

#[derive(Clone)]
pub struct Skinning {
    pub rig: Arc<Skin>,
    pub pose: Pose,
    pub shapes: BTreeMap<String, f32>,
}
#[derive(Clone)]
pub struct Artwork {
    pub draws: Vec<Draw>,
    /// Each clock may draw in several planes. A player belongs here once.
    pub effects: Vec<super::Player>,
    /// A shared cap for dynamic particle lamps, separate from authored lighting.
    pub effect_light_limit: usize,
    pub textures: Vec<Image>,
    pub skins: BTreeMap<u64, Skinning>,
    pub sort: SortAxis,
    pub lighting: Lighting,
    pub baked: Option<LightMap>,
    /// 0 selects static lighting. Positive values mix in the live field.
    pub live_weight: f32,
    /// A static bake takes precedence while attached.
    pub indirect: Option<Indirect>,
    /// Lights are binned in world XY, independently of camera zoom.
    pub bounds: [Point; 2],
    pub bins: [u32; 2],
}
impl Artwork {
    pub fn new(size: Point) -> Self {
        Self {
            draws: vec![],
            effects: Vec::new(),
            effect_light_limit: 128,
            textures: vec![],
            skins: BTreeMap::new(),
            sort: SortAxis::Document,
            lighting: Lighting {
                ambient: [1.; 3],
                ..Default::default()
            },
            baked: None,
            live_weight: 0.,
            indirect: None,
            bounds: [[0.; 2], size],
            bins: [16, 16],
        }
    }
    pub fn view(&self) -> View<'_> {
        View {
            items: &self.draws,
            textures: &self.textures,
            sort: self.sort,
        }
    }
    fn resolved(&self) -> Result<Vec<Draw>> {
        let mut items = self.draws.clone();
        for d in &mut items {
            if let Some(b) = self.skins.get(&d.id) {
                d.mesh.points = b.rig.deform(&b.pose, &b.shapes)?.positions;
            }
        }
        Ok(items)
    }
    pub fn pick(&self, p: Point) -> Result<Option<u64>> {
        if self.skins.is_empty() {
            return self.view().pick(p);
        }
        View {
            items: &self.resolved()?,
            textures: &self.textures,
            sort: self.sort,
        }
        .pick(p)
    }

    pub fn lighting_for_pose(&self) -> Result<std::borrow::Cow<'_, Lighting>> {
        if !self.draws.iter().any(|v| v.material.cast != 0) {
            return Ok(std::borrow::Cow::Borrowed(&self.lighting));
        }
        let mut lighting = self.lighting.clone();
        if self.skins.is_empty() {
            lighting.edges.extend(self.view().shadow_edges()?);
        } else {
            lighting.edges.extend(
                View {
                    items: &self.resolved()?,
                    textures: &self.textures,
                    sort: self.sort,
                }
                .shadow_edges()?,
            );
        }
        lighting.validate(&self.textures)?;
        Ok(std::borrow::Cow::Owned(lighting))
    }
    pub fn frame_lighting(&self) -> Result<std::borrow::Cow<'_, Lighting>> {
        let mut lighting = self.lighting_for_pose()?;
        let mut available = self.effect_light_limit.min(128);
        for player in &self.effects {
            let lamps = player.planar_lights(available)?;
            if lamps.is_empty() {
                continue;
            }
            available -= lamps.len();
            lighting.to_mut().lights.extend(lamps);
            if available == 0 {
                break;
            }
        }
        Ok(lighting)
    }
    pub fn bake(&mut self, size: [u32; 2], bounces: u32) -> Result<()> {
        let items = self.resolved()?;
        let view = View {
            items: &items,
            textures: &self.textures,
            sort: self.sort,
        };
        let map = view.bake_from(
            self.lighting_for_pose()?.as_ref(),
            self.bounds,
            size,
            bounces,
            &self.draws,
        )?;
        self.baked = Some(map);
        Ok(())
    }
    pub fn install_atlas(&mut self, atlas: &Atlas) -> u32 {
        let first = self.textures.len() as u32;
        self.textures
            .extend(atlas.pages.iter().map(|p| p.pixels.clone()));
        first
    }
    pub fn sprite(
        &mut self,
        id: u64,
        atlas: &Atlas,
        first: u32,
        key: &str,
        transform: Transform,
    ) -> Result<&mut Draw> {
        let frame = atlas.frames.get(key).ok_or("Unknown sprite")?;
        let mut d = Draw::new(id, atlas.mesh(key).ok_or("Atlas page not installed")?);
        d.material.sheet = Some(first.checked_add(frame.page).ok_or("Atlas ID overflow")?);
        d.transform = transform;
        d.key.at = transform.offset;
        self.draws.push(d);
        self.draws
            .last_mut()
            .ok_or_else(|| "Cannot create sprite".into())
    }
    pub fn add_tiles(
        &mut self,
        time_ms: u64,
        map: &WorldMap,
        layer: &MapLayer,
        library: &Mounted,
        base: u64,
    ) -> Result<usize> {
        if !layer.visible {
            return Ok(0);
        }
        let delta = layer.translation(std::array::from_fn(|i| {
            (self.bounds[0][i] + self.bounds[1][i]) * 0.5
        }));
        let window = map.coverage(self.bounds.map(|p| [p[0] - delta[0], p[1] - delta[1]]))?;
        let atlas = &library.atlas;
        let mut next = Vec::new();
        let mut missing = None;
        map.visit(layer.key, window, |cell, t, physical| {
            let info = match map.appearance(layer.key, cell, t, time_ms) {
                Ok(v) => v,
                Err(e) => {
                    missing = Some(e);
                    return;
                }
            };
            let key = info.sample(time_ms);
            let Some(f) = atlas.frames.get(key) else {
                missing = Some(info.frame.clone());
                return;
            };
            let Some(mut mesh) = atlas.mesh(key) else {
                missing = Some(info.frame.clone());
                return;
            };
            for p in &mut mesh.points {
                let local = std::array::from_fn(|i| (p[i] + f.pivot[i]) / f.size[i] as f32 - 0.5);
                *p = t.offset(local, info.extent.unwrap_or(map.layout.size));
            }
            let mut d = Draw::new(base.saturating_add(next.len() as u64), mesh);
            let center = map.layout.center(cell);
            let shift = physical.displacement(time_ms);
            d.transform.offset =
                std::array::from_fn(|i| center[i] + info.offset[i] + delta[i] + shift[i]);
            d.material = match library.tile_surface(key, layer) {
                Ok(m) => m,
                Err(e) => {
                    missing = Some(e);
                    return;
                }
            };
            d.silhouette = f.shadow_uv(atlas.pages[f.page as usize].pixels.size());
            d.key.at = d.transform.offset;
            d.key.plane = layer.order;
            next.push(d);
        })?;
        if let Some(name) = missing {
            return Err(format!("Unknown tile sprite '{name}'"));
        }
        let count = next.len();
        next.sort_by(|a, b| {
            a.key.at[1]
                .total_cmp(&b.key.at[1])
                .then(a.key.at[0].total_cmp(&b.key.at[0]))
        });
        self.draws.extend(next);
        Ok(count)
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Plane {
    pub origin: [f32; 3],
    pub x: [f32; 3],
    pub y: [f32; 3],
    pub normal: [f32; 3],
}
impl Default for Plane {
    fn default() -> Self {
        Self {
            origin: [0.; 3],
            x: [1., 0., 0.],
            y: [0., 1., 0.],
            normal: [0., 0., 1.],
        }
    }
}
impl Plane {
    fn effects(self, mut projection: Projection) -> Projection {
        for row in &mut projection.clip {
            let src = *row;
            let dot = |v: [f32; 3]| src[0] * v[0] + src[1] * v[1] + src[2] * v[2];
            *row = [
                dot(self.x),
                dot(self.y),
                dot(self.normal),
                dot(self.origin) + src[3],
            ];
        }
        projection
    }
    pub fn canvas(camera: Camera) -> Result<Self> {
        let t = camera.matrix()?;
        Ok(Self {
            origin: [t.offset[0], t.offset[1], 0.],
            x: [t.x[0], t.x[1], 0.],
            y: [t.y[0], t.y[1], 0.],
            ..Default::default()
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Key {
    gather: bool,
    format: w::TextureFormat,
    depth: u32,
    blend: Blend,
    clip: u8,
    mask: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BindingKey {
    key: Key,
    textures: [Option<u32>; 5],
}
struct Batch {
    order: (i32, i32),
    binding: BindingKey,
    first: u32,
    end: u32,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct ArtStats {
    pub draws: u32,
    pub batches: u32,
    pub triangles: u32,
    pub bone_matrices: u32,
    pub light_indices: u32,
    pub probes: u32,
    pub effect_passes: u32,
    pub effect_lights: u32,
}
pub struct ArtRenderer {
    stack: Option<mix::Stack>,
    transport: Option<indirect::Transport>,
    device: w::Device,
    pipelines: HashMap<Key, w::RenderPipeline>,
    images: Vec<(Image, w::TextureView)>,
    empty: w::TextureView,
    stencil: Option<([u32; 2], w::TextureView)>,
}
type Prepared = (
    w::RenderPipeline,
    w::BindGroup,
    u32,
    std::ops::Range<u32>,
    bool,
);
struct Geometry {
    vertices: Vec<u32>,
    indices: Vec<u32>,
    bones: Vec<u32>,
    items: Vec<u32>,
    batches: Vec<Batch>,
    masks: HashMap<u32, u32>,
}
fn matrix(t: Transform, extra: [f32; 2]) -> [u32; 8] {
    [
        t.x[0],
        t.y[0],
        t.offset[0],
        extra[0],
        t.x[1],
        t.y[1],
        t.offset[1],
        extra[1],
    ]
    .map(f32::to_bits)
}
fn geometry(art: &Artwork, surface: &Surface<'_>) -> Result<Geometry> {
    art.view().validate()?;
    let mut g = Geometry {
        vertices: vec![],
        indices: vec![],
        bones: vec![],
        items: vec![],
        batches: vec![],
        masks: HashMap::new(),
    };
    let mut anchors = HashMap::new();
    for d in &art.draws {
        if d.key.group != 0 {
            anchors
                .entry(d.key.group)
                .or_insert((d.key.plane, d.key.order));
        }
    }
    let masks = &mut g.masks;
    for (item_id, index) in order(&art.draws, art.sort)?.into_iter().enumerate() {
        let d = &art.draws[index];
        let order = anchors
            .get(&d.key.group)
            .copied()
            .unwrap_or((d.key.plane, d.key.order));
        let m = d.material;
        let (clip, id) = match d.clip {
            Clip::None => (0, 0),
            Clip::Write(x) => (1, x),
            Clip::Inside(x) => (2, x),
            Clip::Outside(x) => (3, x),
        };
        let mask = if clip != 0 {
            let slot = masks.len();
            let mask = *masks
                .entry(id)
                .or_insert_with(|| 1_u32.checked_shl(slot as u32).unwrap_or(0));
            if mask == 0 || mask > 255 {
                return Err("More than eight independent sprite masks in one pass".into());
            }
            mask
        } else {
            0
        };
        let textures = [m.sheet, m.normals, m.mask, m.surface, m.glow];
        let key = Key {
            gather: false,
            format: surface.format,
            depth: surface.depth.map_or(0, |z| z.sample_count),
            mask,
            clip,
            blend: m.blend,
        };
        let binding = BindingKey { key, textures };
        let flags = u32::from(m.sheet.is_some())
            | (u32::from(m.normals.is_some()) << 1)
            | (u32::from(m.mask.is_some()) << 2)
            | (u32::from(m.repeat) << 3)
            | (u32::from(m.surface.is_some()) << 4)
            | (u32::from(m.glow.is_some()) << 5)
            | (u32::from(m.region.is_some()) << 6)
            | (u32::from(m.smooth) << 7);
        let first = u32::try_from(g.indices.len()).map_err(|_| "Too many indices")?;
        let start = u32::try_from(g.vertices.len() / 16).map_err(|_| "Too many vertices")?;
        let mut skin_at = 0;
        let mut positions = &d.mesh.points;
        let morphed;
        let mut weights = None;
        if let Some(bound) = art.skins.get(&d.id) {
            let skin = &bound.rig;
            skin.validate()?;
            if skin.mesh.points.len() != d.mesh.points.len()
                || skin.joints.len() != bound.pose.skin.len()
                || !bound.pose.skin.iter().all(|t| t.valid())
            {
                return Err("Invalid artwork skin binding".into());
            }
            skin_at = (g.bones.len() / 8 + 1) as u32;
            for &t in &bound.pose.skin {
                g.bones.extend(matrix(t, [0.; 2]));
            }
            morphed = skin.morph(&bound.shapes)?;
            positions = &morphed;
            weights = Some(&skin.weights);
        }
        if positions.len() + g.vertices.len() / 16 > 2_097_152
            || g.indices.len() + d.mesh.indices.len() > 12_582_912
        {
            return Err("Visible artwork exceeds the draw budget".into());
        }
        for (i, (&[x, y], &[u, v])) in positions.iter().zip(&d.mesh.uv).enumerate() {
            let w = weights.map_or_else(Influences::default, |v| v[i]);
            g.vertices.extend([x, y, u, v].map(f32::to_bits));
            g.vertices.extend(w.joints.map(u32::from));
            g.vertices.extend(w.weight.map(f32::to_bits));
            let [bx, by] = d.mesh.points[i];
            g.vertices
                .extend([item_id as u32, skin_at, bx.to_bits(), by.to_bits()]);
        }
        g.indices.extend(d.mesh.indices.iter().map(|i| start + i));
        g.items
            .extend(matrix(d.transform, [d.elevation, m.roughness]));
        g.items.extend(m.tint.map(f32::to_bits));
        g.items.extend(m.emission.map(f32::to_bits));
        g.items.push(m.metalness.to_bits());
        g.items.extend([m.lights, flags, m.cutoff.to_bits(), 0]);
        g.items
            .extend(m.region.unwrap_or([0., 0., 1., 1.]).map(f32::to_bits));
        g.items
            .extend([m.relief[0], m.relief[1], m.dissolve, m.rim].map(f32::to_bits));
        let v = m.water;
        g.items.extend(
            [
                v.level,
                v.phase,
                v.amplitude,
                v.wavelength,
                v.transmit,
                v.reflect,
                0.,
                0.,
            ]
            .map(f32::to_bits),
        );
        let end = g.indices.len() as u32;
        if let Some(batch) = g.batches.last_mut().filter(|b| {
            b.binding == binding
                && !m.blend.backdrop()
                && (art.effects.is_empty() || b.order == order)
        }) {
            batch.end = end;
        } else {
            g.batches.push(Batch {
                order,
                binding,
                first,
                end,
            });
        }
    }
    Ok(g)
}

fn lights(
    art: &Artwork,
    lighting: &Lighting,
    view: &mut Vec<u32>,
    stats: &mut ArtStats,
) -> Result<Vec<u32>> {
    lighting.validate(&art.textures)?;
    let bins = lighting.bins(art.bounds, art.bins)?;
    let mut table = vec![0; 20 * lighting.lights.len()];
    let indices = table.len() as u32;
    table.extend(&bins.lights);
    stats.light_indices = bins.lights.len() as u32;
    let offsets = table.len() as u32;
    table.extend(&bins.offsets);
    let mut cookies = HashMap::new();
    for (i, light) in lighting.lights.iter().enumerate() {
        let p = i * 20;
        let [x, y] = light.position;
        table[p..p + 4].copy_from_slice(&[x, y, light.radius, light.elevation].map(f32::to_bits));
        table[p + 4..p + 7].copy_from_slice(&light.color.map(f32::to_bits));
        table[p + 7] = light.intensity.to_bits();
        table[p + 9] = light.mask;
        table[p + 10] = light.blend as u32;
        table[p + 11] = light.softness.to_bits();
        match &light.shape {
            LampShape::Point => {}
            LampShape::Spot {
                direction: [x, y],
                inner,
                outer,
            } => {
                table[p + 8] = 1;
                table[p + 12..p + 16]
                    .copy_from_slice(&[*x, *y, inner.cos(), outer.cos()].map(f32::to_bits));
            }
            LampShape::Freeform(shape) => {
                table[p + 8] = 2;
                table[p + 18] = table.len() as u32;
                table[p + 19] = shape.vertices.len() as u32;
                table.extend(shape.vertices.iter().flatten().map(|v| v.to_bits()));
            }
            LampShape::Sprite { image, angle } => {
                table[p + 8] = 3;
                table[p + 12] = angle.cos().to_bits();
                table[p + 13] = angle.sin().to_bits();
                let im = &art.textures[*image];
                let at = *cookies.entry(*image).or_insert_with(|| {
                    let at = table.len() as u32;
                    table.extend(
                        im.pixels()
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .copied()
                            .map(u32::from_le_bytes),
                    );
                    at
                });
                let [w, h] = im.size();
                table[p + 18] = at;
                table[p + 19] = w | (h << 16);
            }
            LampShape::Sun { direction } => {
                table[p + 8] = 4;
                table[p + 12..p + 15].copy_from_slice(&direction.map(f32::to_bits));
            }
        }
        table[p + 16] = table.len() as u32;
        if light.shadows {
            for &edge in &lighting.edges {
                if light.mask & edge.mask == 0
                    || (!matches!(light.shape, LampShape::Sun { .. })
                        && edge.distance(light.position) > light.radius + light.softness)
                {
                    continue;
                }
                if table.len() > 32_000_000 {
                    return Err("Visible light and shadow table is too large".into());
                }
                table.extend(edge.a.map(f32::to_bits));
                table.extend(edge.b.map(f32::to_bits));
                table.extend([edge.mask, edge.opacity.to_bits()]);
                table[p + 17] += 1;
            }
        }
    }
    view.extend(bins.origin.map(f32::to_bits));
    view.extend(bins.pitch.map(f32::to_bits));
    view.extend(lighting.ambient.map(f32::to_bits));
    if !(0.0..=1.).contains(&art.live_weight) {
        return Err("Live irradiance weight outside 0..1".into());
    }
    let mix = if art.baked.is_some() && art.indirect.is_some() {
        art.live_weight
    } else {
        0.
    };
    view.push(mix.to_bits());
    let mut bake = [0; 4];
    let mut shape = [offsets, 0, 0, 0];
    if let Some(map) = art.baked.as_ref().filter(|_| mix == 0.) {
        let [[x, y], [r, b]] = map.bounds;
        let [w, h] = map.size;
        map.validate()?;
        bake = [x, y, r - x, b - y].map(f32::to_bits);
        shape = [offsets, table.len() as u32, w, h];
        for (&rgb, &ao) in map.indirect.iter().zip(&map.ao) {
            table.extend(rgb.map(f32::to_bits));
            table.push(ao.to_bits());
        }
    } else if let Some(gi) = art.indirect {
        gi.validate(lighting.edges.len())?;
        let [w, h] = gi.size;
        let [[l, t], [r, b]] = art.bounds;
        bake = [l, t, r - l, b - t].map(f32::to_bits);
        shape = [offsets, table.len() as u32, w, h];
        stats.probes = w * h;
        for _ in 0..w * h {
            table.extend([0, 0, 0, 1f32.to_bits()]);
        }

        if let Some(map) = art.baked.as_ref() {
            map.validate()?;
            for y in 0..h {
                for x in 0..w {
                    let p = [
                        l + (x as f32 + 0.5) * (r - l) / w as f32,
                        t + (y as f32 + 0.5) * (b - t) / h as f32,
                    ];
                    table.extend(
                        map.bilinear(p)
                            .unwrap_or([0., 0., 0., -1.])
                            .map(f32::to_bits),
                    );
                }
            }
        }
    }
    view.extend(bake);
    view.extend([bins.size[0], bins.size[1], 0, indices]);
    view.extend(shape);
    Ok(table)
}

impl ArtRenderer {
    pub fn new(device: &w::Device) -> Self {
        let empty = device
            .create_texture(&w::TextureDescriptor {
                label: Some("No sprite texture"),
                size: w::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: w::TextureDimension::D2,
                format: w::TextureFormat::Rgba8Unorm,
                usage: w::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        Self {
            device: device.clone(),
            empty,
            pipelines: HashMap::new(),
            images: vec![],
            stencil: None,
            transport: None,
            stack: None,
        }
    }
    fn pipeline(&mut self, k: Key) -> w::RenderPipeline {
        self.pipelines
            .entry(k)
            .or_insert_with(|| {
                let mut source = mix::patch(include_str!("../art.wgsl"), k.blend);
                if k.depth > 0 {
                    let ty = if k.depth > 1 {
                        "texture_depth_multisampled_2d"
                    } else {
                        "texture_depth_2d"
                    };
                    let code = format!(
                        r#"
                    var visible=false;
                    let xy=clamp(vec2i(v.pos.xy),vec2i(0),vec2i(textureDimensions(opaque))-1);
                    for(var i=0i;i<{};i++){{
                        let z=textureLoad(opaque,xy,i);
                        visible=visible||select(v.pos.z<=z,v.pos.z>=z,cam.surface.z>0.);
                    }}
                    if !visible{{discard;}}"#,
                        k.depth
                    );
                    source = source
                        .replace(
                            "// DEPTH_DECLARATION",
                            &format!("@group(0) @binding(8) var opaque:{ty};"),
                        )
                        .replace("// DEPTH_TEST", &code);
                }
                let module = self.device.create_shader_module(w::ShaderModuleDescriptor {
                    label: Some("2D art and lighting"),
                    source: w::ShaderSource::Wgsl(source.into()),
                });
                let face = w::StencilFaceState {
                    compare: match k.clip {
                        2 => w::CompareFunction::Equal,
                        3 => w::CompareFunction::NotEqual,
                        _ => w::CompareFunction::Always,
                    },
                    fail_op: w::StencilOperation::Keep,
                    depth_fail_op: w::StencilOperation::Keep,
                    pass_op: if k.clip == 1 {
                        w::StencilOperation::Replace
                    } else {
                        w::StencilOperation::Keep
                    },
                };
                let mut blend = w::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
                if k.blend == Blend::Add {
                    blend.color.dst_factor = w::BlendFactor::One;
                }
                let write_mask = if k.clip == 1 {
                    w::ColorWrites::empty()
                } else {
                    w::ColorWrites::ALL
                };
                let mut targets = vec![Some(w::ColorTargetState {
                    format: k.format,
                    blend: Some(blend),
                    write_mask,
                })];
                if k.gather {
                    targets.push(Some(w::ColorTargetState {
                        format: w::TextureFormat::Rgba16Float,
                        blend: Some(blend),
                        write_mask,
                    }));
                    targets.push(Some(w::ColorTargetState {
                        format: w::TextureFormat::R32Uint,
                        blend: None,
                        write_mask,
                    }));
                }
                self.device
                    .create_render_pipeline(&w::RenderPipelineDescriptor {
                        label: Some("Sorted 2D layers"),
                        layout: None,
                        vertex: w::VertexState {
                            module: &module,
                            entry_point: Some("vertex_main"),
                            buffers: &[],
                            compilation_options: Default::default(),
                        },
                        primitive: Default::default(),
                        depth_stencil: Some(w::DepthStencilState {
                            format: w::TextureFormat::Stencil8,
                            depth_write_enabled: Some(false),
                            depth_compare: Some(w::CompareFunction::Always),
                            stencil: w::StencilState {
                                front: face,
                                back: face,
                                read_mask: k.mask,
                                write_mask: if k.clip == 1 { k.mask } else { 0 },
                            },
                            bias: Default::default(),
                        }),
                        multisample: Default::default(),
                        fragment: Some(w::FragmentState {
                            module: &module,
                            entry_point: Some(if k.gather { "gather" } else { "fragment_main" }),
                            targets: &targets,
                            compilation_options: Default::default(),
                        }),
                        multiview_mask: None,
                        cache: None,
                    })
            })
            .clone()
    }
    fn bindings(
        &mut self,
        geo: &Geometry,
        frame: &w::Buffer,
        buffers: &[w::Buffer; 4],
        depth: Option<crate::renderer::SceneExtensionDepth<'_>>,
        snapshots: &[w::TextureView],
        gather: bool,
    ) -> Vec<Prepared> {
        let mut batches = Vec::new();
        for batch in &geo.batches {
            let mut key = batch.binding.key;
            if !snapshots.is_empty() {
                key.format = w::TextureFormat::Rgba16Float;
            }
            if gather {
                key.depth = 0;
                key.format = w::TextureFormat::Rgba16Float;
                key.gather = true;
            }
            let pipeline = self.pipeline(key);
            let mut entries = vec![w::BindGroupEntry {
                binding: 0,
                resource: frame.as_entire_binding(),
            }];
            for (i, b) in buffers.iter().enumerate() {
                entries.push(w::BindGroupEntry {
                    binding: i as u32 + 1,
                    resource: b.as_entire_binding(),
                })
            }
            for (i, id) in batch.binding.textures.iter().enumerate() {
                let tex = id.map_or(&self.empty, |id| &self.images[id as usize].1);
                entries.push(w::BindGroupEntry {
                    binding: [5, 6, 7, 11, 12][i],
                    resource: w::BindingResource::TextureView(tex),
                });
            }
            if let Some(d) = depth {
                entries.push(w::BindGroupEntry {
                    binding: 8,
                    resource: w::BindingResource::TextureView(d.view),
                });
            }
            if key.blend.backdrop() {
                for (i, image) in snapshots.iter().enumerate() {
                    entries.push(w::BindGroupEntry {
                        binding: 9 + i as u32,
                        resource: w::BindingResource::TextureView(image),
                    });
                }
            }
            let group = self.device.create_bind_group(&w::BindGroupDescriptor {
                label: Some("2D material"),
                entries: &entries,
                layout: &pipeline.get_bind_group_layout(0),
            });
            batches.push((
                pipeline,
                group,
                key.mask,
                batch.first..batch.end,
                key.blend.backdrop(),
            ));
        }
        batches
    }
    pub fn draw(
        &mut self,
        queue: &w::Queue,
        encoder: &mut w::CommandEncoder,
        art: &Artwork,
        surface: Surface<'_>,
        projection: Projection,
        plane: Plane,
    ) -> Result<ArtStats> {
        if surface.size.contains(&0)
            || surface.target.texture().sample_count() != 1
            || !projection.clip.iter().flatten().all(|v| v.is_finite())
            || ![plane.origin, plane.x, plane.y, plane.normal]
                .into_iter()
                .flatten()
                .all(|x| x.is_finite())
        {
            return Err("Invalid art viewport".into());
        }
        let mut geo = geometry(art, &surface)?;
        let [width, height] = surface.size;
        let mut stats = ArtStats {
            draws: art.draws.len() as u32,
            batches: geo.batches.len() as u32,
            triangles: (geo.indices.len() / 3) as u32,
            bone_matrices: (geo.bones.len() / 8) as u32,
            light_indices: 0,
            probes: 0,
            effect_passes: 0,
            effect_lights: 0,
        };
        let mut header = projection
            .clip
            .into_iter()
            .flatten()
            .map(f32::to_bits)
            .collect::<Vec<_>>();
        header.extend(
            [
                width as f32,
                height as f32,
                if projection.reverse_depth { 1. } else { 0. },
                0.,
            ]
            .map(f32::to_bits),
        );
        let lighting = art.frame_lighting()?;
        stats.effect_lights = lighting
            .lights
            .len()
            .saturating_sub(art.lighting.lights.len()) as u32;
        let table = lights(art, lighting.as_ref(), &mut header, &mut stats)?;
        for v in [plane.origin, plane.x, plane.y, plane.normal] {
            header.extend(v.map(f32::to_bits));
            header.push(0);
        }
        self.images.truncate(art.textures.len());
        for (i, im) in art.textures.iter().enumerate() {
            if self.images.get(i).is_some_and(|(before, _)| before == im) {
                continue;
            }
            if im.size().into_iter().max().unwrap_or_default()
                > self.device.limits().max_texture_dimension_2d
            {
                return Err("Artwork image too large".into());
            }
            use w::util::DeviceExt;
            let tex = self
                .device
                .create_texture_with_data(
                    queue,
                    &w::TextureDescriptor {
                        label: Some("2D material map"),
                        size: w::Extent3d {
                            width: im.size()[0],
                            height: im.size()[1],
                            depth_or_array_layers: 1,
                        },
                        dimension: w::TextureDimension::D2,
                        format: w::TextureFormat::Rgba8Unorm,
                        mip_level_count: 1,
                        sample_count: 1,
                        usage: w::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    },
                    w::util::TextureDataOrder::LayerMajor,
                    im.pixels(),
                )
                .create_view(&Default::default());
            if i == self.images.len() {
                self.images.push((im.clone(), tex))
            } else {
                self.images[i] = (im.clone(), tex)
            }
        }
        if geo.vertices.is_empty() {
            geo.vertices.resize(16, 0);
            geo.indices.push(0);
            geo.items.resize(36, 0);
        }
        if geo.bones.is_empty() {
            geo.bones.resize(8, 0);
        }
        let arrays = [&geo.vertices, &geo.items, &geo.bones, &table];
        if arrays
            .iter()
            .any(|v| v.len() as u64 * 4 > self.device.limits().max_storage_buffer_binding_size)
        {
            return Err("Split the 2D view into smaller sections".into());
        }
        let buffers = arrays.map(|a| {
            data(
                &self.device,
                "2D art stream",
                a,
                Usage::STORAGE | Usage::COPY_DST,
            )
        });
        let frame = data(&self.device, "2D camera", &header, Usage::UNIFORM);
        let indices = data(&self.device, "2D triangles", &geo.indices, Usage::INDEX);
        if let Some(config) = art
            .indirect
            .filter(|_| art.baked.is_none() || art.live_weight > 0.)
        {
            let grid = indirect::ProbeGrid {
                config,
                bounds: art.bounds,
                edges: &lighting.edges,
            };
            self.illuminate(encoder, grid, &header, &geo, &buffers, &indices)?;
        }
        let mixed = geo.batches.iter().any(|v| v.binding.key.blend.backdrop());
        if mixed
            && self
                .stack
                .as_ref()
                .is_none_or(|s| s.size != surface.size || s.format != surface.format)
        {
            self.stack = Some(mix::Stack::new(&self.device, surface.size, surface.format));
        }
        let snapshots: Vec<_> = self
            .stack
            .as_ref()
            .filter(|_| mixed)
            .map(|s| vec![s.view.clone()])
            .unwrap_or_default();
        let batches = self.bindings(&geo, &frame, &buffers, surface.depth, &snapshots, false);
        if self
            .stencil
            .as_ref()
            .is_none_or(|(size, _)| *size != surface.size)
        {
            self.stencil = Some((
                surface.size,
                self.device
                    .create_texture(&w::TextureDescriptor {
                        label: Some("Sprite masks"),
                        size: w::Extent3d {
                            width,
                            height,
                            depth_or_array_layers: 1,
                        },
                        dimension: w::TextureDimension::D2,
                        format: w::TextureFormat::Stencil8,
                        mip_level_count: 1,
                        sample_count: 1,
                        usage: w::TextureUsages::RENDER_ATTACHMENT,
                        view_formats: &[],
                    })
                    .create_view(&Default::default()),
            ));
        }
        let stack = self.stack.as_ref().filter(|_| mixed);
        let canvas = stack.map_or(surface.target, |s| &s.canvas);
        let layers = mix::Layers {
            colors: vec![canvas],
            stencil: &self.stencil.as_ref().ok_or("Missing sprite stencil")?.1,
            snapshots: &snapshots,
            clear: surface.clear || mixed,
            rect: surface.scissor,
        };
        let mut passes = Vec::new();
        for (i, player) in art.effects.iter().enumerate() {
            if art.effects[..i].iter().any(|p| p.shares_clock(player)) {
                return Err("Attach a player only once per art view".into());
            }
            for slot in player.groups()? {
                passes.push((slot, player));
            }
        }
        passes.sort_by_key(|(slot, _)| (slot.plane, slot.order));
        stats.effect_passes = passes.len() as u32;
        let mut start = 0;
        let mut first = true;
        let projection = plane.effects(projection);
        for (slot, player) in passes {
            let end = geo
                .batches
                .partition_point(|b| b.order <= (slot.plane, slot.order));
            if first || end > start {
                layers.segment(encoder, &indices, &batches[start..end], first, false);
                first = false;
                start = end;
            }
            let stencil = match slot.clip {
                Clip::Inside(id) | Clip::Outside(id) => {
                    let bit = 1u32.checked_shl(geo.masks.len() as u32).unwrap_or_default();
                    let mask = *geo.masks.entry(id).or_insert(bit);
                    if mask == 0 || mask > 255 {
                        return Err("More than eight independent planar masks".into());
                    }
                    Some((layers.stencil, mask, matches!(slot.clip, Clip::Outside(_))))
                }
                Clip::Write(_) => return Err("An effect cannot write the art stencil".into()),
                Clip::None => None,
            };
            player.planar(
                &self.device,
                queue,
                encoder,
                Surface {
                    target: canvas,
                    format: if mixed {
                        w::TextureFormat::Rgba16Float
                    } else {
                        surface.format
                    },
                    depth: surface.depth,
                    size: surface.size,
                    scissor: surface.scissor,
                    clear: false,
                },
                projection,
                super::draw::Placement {
                    layer: slot,
                    stencil,
                },
            )?;
        }
        if first || start < batches.len() {
            layers.segment(encoder, &indices, &batches[start..], first, true);
        }
        if let Some(stack) = stack {
            stack.resolve(encoder, &surface);
        }
        Ok(stats)
    }
}

pub struct Stage {
    pub art: Artwork,
    pub camera: Camera,
    pub plane: Plane,
    pub stats: ArtStats,
    gpu: Option<ArtRenderer>,
}
impl Stage {
    pub fn new(art: Artwork, camera: Camera) -> Self {
        Self {
            art,
            camera,
            plane: Plane::default(),
            stats: Default::default(),
            gpu: None,
        }
    }
    fn paint(
        &mut self,
        device: &w::Device,
        queue: &w::Queue,
        encoder: &mut w::CommandEncoder,
        surface: Surface<'_>,
        projection: Projection,
        plane: Plane,
    ) -> Result<()> {
        if self.gpu.as_ref().is_some_and(|g| g.device != *device) {
            self.gpu = None
        }
        let g = self.gpu.get_or_insert_with(|| ArtRenderer::new(device));
        self.stats = g.draw(queue, encoder, &self.art, surface, projection, plane)?;
        Ok(())
    }

    /// Detach the backing GPU before switching to a new renderer instance.
    pub fn release_device(&mut self) {
        self.gpu = None;
        for player in &self.art.effects {
            player.release_device();
        }
    }
    pub fn register(name: &str, stage: Rc<RefCell<Self>>) -> Result<super::Binding> {
        let scene = renderer::register_scene_extension(name, StageWorld(stage.clone()))?;
        let paint = super::display::register(name, move |ctx, queue| {
            let mut stage = stage
                .try_borrow_mut()
                .map_err(|_| "Reentrant sprite layer")?;
            let plane = Plane::canvas(stage.camera)?;
            let [w, h] = stage.camera.view;
            stage.paint(
                ctx.device,
                queue,
                ctx.encoder,
                Surface {
                    target: ctx.target,
                    format: ctx.format,
                    size: ctx.size,
                    depth: None,
                    scissor: None,
                    clear: true,
                },
                Projection::canvas(w, h),
                plane,
            )
        })?;
        Ok(super::Binding {
            _paint: paint,
            scene,
        })
    }
}
struct StageWorld(Rc<RefCell<Stage>>);
impl SceneRenderExtension for StageWorld {
    fn needs_depth(&self) -> bool {
        true
    }
    fn render(&self, ctx: SceneExtensionRender<'_>) -> Result<()> {
        let mut stage = self
            .0
            .try_borrow_mut()
            .map_err(|_| "Reentrant artwork plane")?;
        let plane = stage.plane;
        stage.paint(
            ctx.device,
            ctx.queue,
            ctx.encoder,
            Surface {
                target: ctx.color,
                size: ctx.frame.size,
                format: ctx.color_format,
                depth: ctx.depth,
                scissor: Some(ctx.frame.scissor),
                clear: false,
            },
            Projection::world(ctx.frame.camera),
            plane,
        )
    }
}
