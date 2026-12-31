//! Ordering groups remain contiguous even when their limbs use different
//! textures. Use the same permutation for compositing and front-to-back picks.
use super::*;
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq)]
pub enum SortAxis {
    #[default]
    Document,
    Y,
    Axis(Point),
}
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct SortKey {
    pub plane: i32,
    pub order: i32,
    pub at: Point,
    /// 0 gives the item its own group. The first member sets group position.
    pub group: u64,
    pub part: i32,
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum Blend {
    #[default]
    Alpha,
    Add,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    Subtract,
    Difference,
    LinearDodge,
    Water,
}
#[derive(
    Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub enum Clip {
    #[default]
    None,
    Write(u32),
    Inside(u32),
    Outside(u32),
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct WaterSurface {
    /// Reflection axis in art coordinates and camera-independent phase.
    pub level: f32,
    pub phase: f32,
    pub amplitude: f32,
    pub wavelength: f32,
    pub transmit: f32,
    pub reflect: f32,
}
impl Default for WaterSurface {
    fn default() -> Self {
        Self {
            level: 0.,
            phase: 0.,
            amplitude: 2.5,
            wavelength: 36.,
            transmit: 0.38,
            reflect: 0.29,
        }
    }
}
impl WaterSurface {
    fn valid(self) -> bool {
        self.level.is_finite()
            && self.phase.is_finite()
            && (0.0..=200.).contains(&self.amplitude)
            && (0.001..=1e5).contains(&self.wavelength)
            && (0.0..=1.).contains(&self.transmit)
            && (0.0..=1.).contains(&self.reflect)
            && self.reflect + self.transmit <= 1.
    }
}
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShadowSource {
    #[default]
    Mesh,
    Alpha,
    Outline,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Material {
    /// Integrate over the projected pixel footprint when downsampling.
    pub smooth: bool,
    pub water: WaterSurface,
    /// Packed occlusion, roughness, metalness and height (linear channels).
    pub surface: Option<u32>,
    /// Emissive color in the same texture rectangle as the albedo.
    pub glow: Option<u32>,
    /// Displacement in source texels from black to white.
    pub relief: Point,
    /// Normalized crop, excluding atlas padding.
    pub region: Option<[f32; 4]>,
    pub cast: u32,
    pub shadow: ShadowSource,
    /// Fraction removed and the width of the luminous rim in noise space.
    pub dissolve: f32,
    pub rim: f32,
    pub shadow_opacity: f32,

    pub tint: [f32; 4],
    pub emission: [f32; 3],
    pub roughness: f32,
    pub metalness: f32,
    pub lights: u32,
    pub sheet: Option<u32>,
    pub normals: Option<u32>,
    pub mask: Option<u32>,
    pub blend: Blend,
    pub cutoff: f32,
    pub repeat: bool,
}

impl Material {
    fn coverage(self, uv: Point) -> Option<f32> {
        if self.dissolve <= 0. {
            return Some(0.);
        }
        let r = self.region.unwrap_or([0., 0., 1., 1.]);
        let coord = |i: usize| {
            (((uv[i] - r[i]) / (r[i + 2] - r[i]).max(1e-6)).clamp(0., 1.) * 63.99) as u32
        };
        let mut n = coord(0)
            .wrapping_mul(1664525)
            .wrapping_add(coord(1).wrapping_mul(1013904223));
        n = (n ^ (n >> 16)).wrapping_mul(2246822519);
        let d = ((n ^ (n >> 13)) & 65535) as f32 / 65536. - self.dissolve;
        (d >= 0.).then(|| {
            if self.rim > 0. {
                (1. - d / self.rim).max(0.)
            } else {
                0.
            }
        })
    }
    pub fn tap_count(self, size: [u32; 2], dx: Point, dy: Point) -> u32 {
        if !self.smooth {
            return 1;
        }
        let stretch = |v: Point| len(std::array::from_fn(|i| v[i] * size[i] as f32));
        let w = stretch(dx).max(stretch(dy));
        if w <= 1.16 {
            1
        } else if w <= 2.3 {
            2
        } else if w <= 4.5 {
            3
        } else {
            5
        }
    }
}
impl Default for Material {
    fn default() -> Self {
        Self {
            tint: [1.; 4],
            emission: [0.; 3],
            roughness: 0.7,
            water: Default::default(),
            surface: None,
            glow: None,
            relief: [0.; 2],
            region: None,
            cast: 0,
            shadow: Default::default(),
            dissolve: 0.,
            rim: 0.,
            shadow_opacity: 1.,
            metalness: 0.,
            lights: u32::MAX,
            sheet: None,
            smooth: false,
            normals: None,
            mask: None,
            blend: Blend::Alpha,
            cutoff: 0.,
            repeat: false,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Draw {
    pub id: u64,
    pub key: SortKey,
    pub mesh: Mesh,
    pub transform: Transform,
    pub material: Material,
    pub clip: Clip,
    pub elevation: f32,
    /// Outline in the same texture coordinates as the mesh. It follows
    /// packed rotations, deformation and mirrored instances.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub silhouette: Vec<Contour>,
}
impl Draw {
    pub fn new(id: u64, mesh: Mesh) -> Self {
        Self {
            id,
            key: Default::default(),
            mesh,
            transform: Transform::default(),
            material: Material::default(),
            clip: Clip::None,
            elevation: 0.,
            silhouette: Vec::new(),
        }
    }
    pub fn validate(&self) -> Result<()> {
        self.mesh.validate()?;
        let m = self.material;
        require(
            self.transform.valid()
                && valid(self.key.at)
                && self.elevation.is_finite()
                && m.tint
                    .into_iter()
                    .chain(m.emission)
                    .all(|x| (0.0..=65504.).contains(&x))
                && m.water.valid()
                && valid(m.relief)
                && m.region.is_none_or(|r| {
                    r.iter().all(|t| (0.0..=1.).contains(t)) && r[0] <= r[2] && r[1] <= r[3]
                })
                && [
                    m.cutoff,
                    m.metalness,
                    m.roughness,
                    m.shadow_opacity,
                    m.dissolve,
                    m.rim,
                ]
                .iter()
                .all(|x| (0.0..=1.).contains(x)),
            "Invalid artwork transform or material",
        )
    }
}
pub fn order(draws: &[Draw], axis: SortAxis) -> Result<Vec<usize>> {
    let direction = match axis {
        SortAxis::Document => [0., 0.],
        SortAxis::Y => [0., 1.],
        SortAxis::Axis(v) => v,
    };
    require(valid(direction), "Invalid transparency sort axis")?;
    let mut anchor = BTreeMap::new();
    let mut sorted = Vec::with_capacity(draws.len());
    for (i, d) in draws.iter().enumerate() {
        let k = d.key;
        require(valid(k.at), "Invalid sort coordinates")?;
        let key = (k.plane, k.order, dot(k.at, direction), i);
        let key = if k.group != 0 {
            *anchor.entry(k.group).or_insert(key)
        } else {
            key
        };
        sorted.push((key, k.part, i));
    }
    sorted.sort_by(|(a, part, i), (b, other, j)| {
        a.0.cmp(&b.0)
            .then(a.1.cmp(&b.1))
            .then_with(|| a.2.total_cmp(&b.2))
            .then(a.3.cmp(&b.3))
            .then(part.cmp(other))
            .then(i.cmp(j))
    });
    Ok(sorted.into_iter().map(|(_, _, i)| i).collect())
}

#[derive(Clone, Copy, Debug)]
pub struct Focus {
    pub at: Point,
    pub radius: f32,
    pub weight: f32,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Camera {
    pub center: Point,
    pub zoom: f32,
    pub view: Point,
    pub angle: f32,
    pub limits: Option<[Point; 2]>,
    pub pixel_scale: Option<f32>,
}
impl Camera {
    pub fn new(view: Point) -> Self {
        Self {
            center: mul(view, 0.5),
            zoom: 1.,
            view,
            angle: 0.,
            limits: None,
            pixel_scale: None,
        }
    }
    fn clamp(&mut self) -> Result<()> {
        require(
            valid(self.center)
                && self.zoom.is_finite()
                && self.zoom > 0.
                && self.angle.is_finite()
                && valid(self.view)
                && self.view.iter().all(|&x| x > 0.)
                && self.pixel_scale.is_none_or(|v| v.is_finite() && v > 0.),
            "Invalid 2D camera",
        )?;
        if let Some(scale) = self.pixel_scale {
            self.zoom = (self.zoom * scale).floor().max(1.) / scale;
            self.center = self
                .center
                .map(|v| (v * self.zoom * scale).round() / (self.zoom * scale));
        }
        if let Some([lo, hi]) = self.limits {
            require(
                valid(lo) && valid(hi) && lo[0] < hi[0] && lo[1] < hi[1],
                "Invalid camera region",
            )?;
            let (s, c) = self.angle.sin_cos();
            for i in 0..2 {
                let r = (c.abs() * self.view[i] + s.abs() * self.view[1 - i]) / (2. * self.zoom);
                self.center[i] = if 2. * r >= hi[i] - lo[i] {
                    (lo[i] + hi[i]) * 0.5
                } else {
                    self.center[i].clamp(lo[i] + r, hi[i] - r)
                };
            }
        }
        Ok(())
    }
    pub fn matrix(mut self) -> Result<Transform> {
        self.clamp()?;
        let mut m = Transform::trs([0.; 2], -self.angle, [self.zoom; 2]);
        m.offset = sub(mul(self.view, 0.5), m.vector(self.center));
        Ok(m)
    }
    pub fn blend(&mut self, to: Camera, weight: f32) -> Result<()> {
        require(
            (0.0..=1.).contains(&weight) && to.zoom > 0. && self.zoom > 0.,
            "Invalid camera blend",
        )?;
        let mut v = *self;
        let d = to.angle - self.angle;
        v.angle += d.sin().atan2(d.cos()) * weight;
        v.center = lerp(self.center, to.center, weight);
        v.zoom = self.zoom * (to.zoom / self.zoom).powf(weight);
        v.clamp()?;
        *self = v;
        Ok(())
    }
    pub fn follow(
        &mut self,
        targets: &[Focus],
        padding: f32,
        max_zoom: f32,
        half_life: f32,
        seconds: f32,
    ) -> Result<()> {
        require(
            !targets.is_empty()
                && padding >= 0.
                && 2. * padding < self.view[0].min(self.view[1])
                && max_zoom.is_finite()
                && max_zoom > 0.
                && half_life >= 0.
                && half_life.is_finite()
                && seconds.is_finite()
                && seconds >= 0.,
            "Invalid camera framing",
        )?;
        let mut weight = 0.;
        let mut center = [0.; 2];
        for target in targets {
            require(
                valid(target.at)
                    && target.radius.is_finite()
                    && target.radius >= 0.
                    && target.weight.is_finite()
                    && target.weight >= 0.,
                "Invalid focus target",
            )?;
            center = add(center, mul(target.at, target.weight));
            weight += target.weight;
        }
        require(weight > 0., "All camera targets have zero weight")?;
        center = mul(center, 1. / weight);
        let mut zoom = max_zoom;
        let t = Transform::trs([0.; 2], -self.angle, [1.; 2]);
        for target in targets.iter().filter(|t| t.weight > 0.) {
            let local = t.vector(sub(target.at, center));
            for (i, delta) in local.iter().enumerate() {
                zoom = zoom
                    .min((self.view[i] * 0.5 - padding) / (delta.abs() + target.radius).max(1e-6));
            }
        }
        let amount = if half_life == 0. {
            1.
        } else {
            1. - (-seconds / half_life).exp2()
        };
        self.blend(
            Camera {
                center,
                zoom,
                ..*self
            },
            amount,
        )
    }
}
pub struct View<'a> {
    pub items: &'a [Draw],
    pub textures: &'a [Image],
    pub sort: SortAxis,
}
pub(super) fn sample(image: &Image, uv: Point, repeat: bool) -> Color {
    image.get(std::array::from_fn(|i| {
        let n = image.size()[i];
        let t = if repeat {
            uv[i].rem_euclid(1.)
        } else {
            uv[i].clamp(0., 1.)
        };
        ((t * n as f32) as u32).min(n - 1)
    }))
}
impl Blend {
    pub fn backdrop(self) -> bool {
        !matches!(self, Self::Alpha | Self::Add)
    }
    /// Layer blend modes use the document's display-referred intensities;
    /// the return value and both premultiplied inputs stay in linear space.
    pub fn channel(self, source: f32, alpha: f32, dest: f32, coverage: f32) -> f32 {
        if self == Self::Add {
            return source * alpha + dest;
        }
        if self == Self::Alpha || coverage <= 0. {
            return source * alpha + dest * (1. - alpha);
        }
        let srgb = |v: f32| {
            if v < 0.0031308 {
                12.92 * v
            } else {
                1.055 * v.powf(1. / 2.4) - 0.055
            }
        };
        let a = srgb(source.clamp(0., 1.));
        let b = srgb((dest / coverage).clamp(0., 1.));
        let y = match self {
            Self::Multiply => a * b,
            Self::Screen => a + b - a * b,
            Self::Overlay => {
                if b < 0.5 {
                    2. * a * b
                } else {
                    1. - 2. * (1. - a) * (1. - b)
                }
            }
            Self::Darken => a.min(b),
            Self::Lighten => a.max(b),
            Self::Subtract => (b - a).max(0.),
            Self::Difference => (a - b).abs(),
            Self::LinearDodge => (a + b).min(1.),
            _ => a,
        };
        let mix = if y <= 0.04045 {
            y / 12.92
        } else {
            ((y + 0.055) / 1.055).powf(2.4)
        };
        dest * (1. - alpha) + alpha * ((1. - coverage) * source + coverage * mix)
    }
}

pub(super) fn fragment(
    draw: &Draw,
    point: Point,
    textures: &[Image],
) -> Option<(Point, f32, [u32; 3])> {
    let m = draw.transform.inverse()?;
    let p = m.map(point);
    for &face in draw.mesh.indices.as_chunks::<3>().0 {
        if let Some(hit) = triangle(draw, face, p, m, textures, false) {
            return Some(hit);
        }
    }
    None
}

/// Evaluate a single posed triangle. Shadow rasterization traverses its
/// pixel bounds instead of searching the entire rig for each texel.
pub(super) fn triangle(
    draw: &Draw,
    [i, j, k]: [u32; 3],
    p: Point,
    m: Transform,
    textures: &[Image],
    shadow: bool,
) -> Option<(Point, f32, [u32; 3])> {
    let [a, b, c] = [i, j, k].map(|q| draw.mesh.points[q as usize]);
    let den = cross(sub(b, a), sub(c, a));
    if den.abs() < 1e-9 {
        return None;
    }
    let u = cross(sub(p, a), sub(c, a)) / den;
    let v = cross(sub(b, a), sub(p, a)) / den;
    if u >= -1e-6 && v >= -1e-6 && u + v <= 1.000001 {
        let [s, t, r] = [i, j, k].map(|q| draw.mesh.uv[q as usize]);
        let mut uv = add(s, add(mul(sub(t, s), u), mul(sub(r, s), v)));
        let mat = draw.material;
        if shadow {
            match mat.shadow {
                ShadowSource::Mesh => return Some((uv, mat.tint[3], [i, j, k])),
                ShadowSource::Outline => {
                    return intersections(&draw.silhouette, uv).then_some((
                        uv,
                        mat.tint[3],
                        [i, j, k],
                    ));
                }
                ShadowSource::Alpha => {}
            }
        }
        if let Some(id) = mat.surface {
            let tex = textures.get(id as usize)?;
            let depth = sample(tex, uv, mat.repeat)[3] as f32 / 255. - 0.5;
            let bounds = mat.region.unwrap_or([0., 0., 1., 1.]);
            for i in 0..2 {
                let w = uv[i] + depth * mat.relief[i] / tex.size()[i] as f32;
                uv[i] = if mat.repeat && mat.region.is_none() {
                    w.rem_euclid(1.)
                } else {
                    w.clamp(bounds[i], bounds[i + 2])
                };
            }
        }
        mat.coverage(uv)?;
        let mut alpha = draw.material.tint[3];
        for id in [draw.material.sheet, draw.material.mask]
            .into_iter()
            .flatten()
        {
            let tex = textures.get(id as usize)?;
            if !mat.smooth {
                alpha *= sample(tex, uv, draw.material.repeat)[3] as f32 / 255.;
            } else {
                let ds = |axis: Point| {
                    let t0 = m.vector(axis);
                    let u = cross(t0, sub(c, a)) / den;
                    let v = cross(sub(b, a), t0) / den;
                    add(mul(sub(t, s), u), mul(sub(r, s), v))
                };
                let du = ds([1., 0.]);
                let dv = ds([0., 1.]);
                let n = mat.tap_count(tex.size(), du, dv);
                let mut total = 0.;
                for y in 0..n {
                    for x in 0..n {
                        let t = |i| (i as f32 + 0.5) / n as f32 - 0.5;
                        let q = add(uv, add(mul(du, t(x)), mul(dv, t(y))));
                        let bounded = mat.region.map_or(q, |limit| {
                            std::array::from_fn(|i| q[i].clamp(limit[i], limit[i + 2]))
                        });
                        total += sample(tex, bounded, mat.repeat)[3] as f32 / 255.;
                    }
                }
                alpha *= total / (n * n) as f32;
            }
        }
        return (alpha > draw.material.cutoff).then_some((uv, alpha, [i, j, k]));
    }
    None
}
impl View<'_> {
    pub fn validate(&self) -> Result<()> {
        for item in self.items {
            item.validate()?;
            for tex in [
                item.material.sheet,
                item.material.normals,
                item.material.surface,
                item.material.glow,
                item.material.mask,
            ]
            .into_iter()
            .flatten()
            {
                require(
                    (tex as usize) < self.textures.len(),
                    "Missing material image",
                )?;
            }
        }
        Ok(())
    }
    pub fn pick(&self, world: Point) -> Result<Option<u64>> {
        self.validate()?;
        let mut masks = BTreeMap::new();
        let mut selected = None;
        for i in order(self.items, self.sort)? {
            let d = &self.items[i];
            let visible = fragment(d, world, self.textures).is_some();
            match d.clip {
                Clip::Write(mask) => {
                    if visible {
                        masks.insert(mask, true);
                    }
                }
                Clip::Inside(mask) if !masks.get(&mask).copied().unwrap_or(false) => {}
                Clip::Outside(mask) if masks.get(&mask).copied().unwrap_or(false) => {}
                _ => {
                    if visible {
                        selected = Some(d.id)
                    }
                }
            }
        }
        Ok(selected)
    }
}

// Inverse-transpose of the local deformation. The geometric mean scale
// in Z keeps a rigid rotation or uniform zoom independent of sprite size.
fn lit_normal(draw: &Draw, bind: &Draw, face: [u32; 3], map: [f32; 4]) -> Radiance {
    let basis = |d: &Draw| {
        let [a, b, c] = face.map(|i| d.mesh.points[i as usize]);
        Transform {
            x: sub(b, a),
            y: sub(c, a),
            offset: [0.; 2],
        }
    };
    let t = basis(bind)
        .inverse()
        .map_or(draw.transform, |q| q.then(basis(draw)).then(draw.transform));
    let [x, y, z] = std::array::from_fn(|i| 2. * map[i] - 1.);
    let det = cross(t.x, t.y);
    crate::vfx::unit([
        (t.y[1] * x - t.x[1] * y) * det.signum(),
        (t.x[0] * y - t.y[0] * x) * det.signum(),
        z * det.abs().sqrt(),
    ])
}

/// Sample the same sorted, clipped surface as picking. A transparent texel
/// contributes no reflected energy. Inputs are in the mesh's UV convention.
impl View<'_> {
    pub fn bake(
        &self,
        lights: &Lighting,
        bounds: [Point; 2],
        size: [u32; 2],
        bounces: u32,
    ) -> Result<LightMap> {
        self.bake_from(lights, bounds, size, bounces, self.items)
    }

    /// Use a corresponding bind mesh for each posed item. Normals are in
    /// source sprite coordinates, independent of packed atlas rotation.
    pub fn bake_from(
        &self,
        lights: &Lighting,
        bounds: [Point; 2],
        size: [u32; 2],
        bounces: u32,
        bind: &[Draw],
    ) -> Result<LightMap> {
        self.validate()?;
        require(
            bind.len() == self.items.len()
                && bind.iter().zip(self.items).all(|(a, b)| {
                    a.id == b.id
                        && a.mesh.points.len() == b.mesh.points.len()
                        && a.mesh.indices == b.mesh.indices
                }),
            "Inconsistent light bake bind meshes",
        )?;
        let sorted = order(self.items, self.sort)?;
        let boxes: Vec<_> = self
            .items
            .iter()
            .map(|d| {
                let mut lo = [f32::INFINITY; 2];
                let mut hi = [f32::NEG_INFINITY; 2];
                for &p in &d.mesh.points {
                    let q = d.transform.map(p);
                    for i in 0..2 {
                        lo[i] = lo[i].min(q[i]);
                        hi[i] = hi[i].max(q[i]);
                    }
                }
                [lo, hi]
            })
            .collect();
        lights.bake(bounds, size, self.textures, bounces, |point| {
            let mut masks = std::collections::BTreeSet::new();
            let mut surface = Receiver {
                albedo: [0.; 3],
                ..Default::default()
            };
            let mut coverage = 0.;
            for &id in &sorted {
                let [lo, hi] = boxes[id];
                if (0..2).any(|i| point[i] < lo[i] || point[i] > hi[i]) {
                    continue;
                }
                let draw = &self.items[id];
                let Some((uv, alpha, face)) = fragment(draw, point, self.textures) else {
                    continue;
                };
                match draw.clip {
                    Clip::Write(n) => {
                        masks.insert(n);
                        continue;
                    }
                    Clip::Inside(n) if !masks.contains(&n) => continue,
                    Clip::Outside(n) if masks.contains(&n) => continue,
                    _ => {}
                }
                let m = draw.material;
                let pixel = |i: u32| {
                    sample(&self.textures[i as usize], uv, m.repeat).map(|v| v as f32 / 255.)
                };
                let rgba = m.sheet.map_or([1.; 4], pixel);
                let ao = m.surface.map_or(1., |k| pixel(k)[0]);
                let emissive = m.glow.map_or([1.; 4], pixel);

                let a = alpha.clamp(0., 1.);
                for (i, albedo) in surface.albedo.iter_mut().enumerate() {
                    let s = rgba[i];
                    let linear = if s <= 0.04045 {
                        s / 12.92
                    } else {
                        ((s + 0.055) / 1.055).powf(2.4)
                    };
                    let col = m.tint[i] * linear * ao;
                    let e = emissive[i];
                    let energy = if e <= 0.04045 {
                        e / 12.92
                    } else {
                        ((e + 0.055) / 1.055).powf(2.4)
                    } * emissive[3]
                        * m.emission[i];
                    *albedo = m.blend.channel(col, a, *albedo, coverage);
                    surface.emission[i] = m.blend.channel(
                        energy + m.coverage(uv).unwrap_or_default() * m.tint[i],
                        a,
                        surface.emission[i],
                        coverage,
                    );
                }
                coverage += a * (1. - coverage);
                surface.mask = m.lights;
                surface.normal = if let Some(k) = m.normals {
                    lit_normal(draw, &bind[id], face, pixel(k))
                } else {
                    [0., 0., 1.]
                };
            }
            surface.solid = lights
                .edges
                .iter()
                .filter(|s| s.mask & surface.mask != 0 && s.opacity >= 0.5)
                .fold(false, |inside, s| {
                    let [x, y] = s.a;
                    let [u, v] = s.b;
                    inside
                        ^ ((y > point[1]) != (v > point[1])
                            && point[0] < x + (point[1] - y) * (u - x) / (v - y))
                });
            surface
        })
    }
}
