//! Light lists are built per visible cell. All emitter and occluder indices
//! are local to this view. A baked map stores linear irradiance, not albedo.
use super::*;
pub type Radiance = [f32; 3];
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum LampShape {
    Point,
    Spot {
        direction: Point,
        inner: f32,
        outer: f32,
    },
    /// Vertices relative to the lamp centre in the XY plane.
    Freeform(Contour),
    /// A projected colour cookie, rotated in radians.
    Sprite {
        image: usize,
        angle: f32,
    },
    Sun {
        direction: Radiance,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LightBlend {
    Add,
    Max,
    Screen,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Lamp {
    pub position: Point,
    pub elevation: f32,
    pub radius: f32,
    pub color: Radiance,
    pub intensity: f32,
    pub mask: u32,
    pub shape: LampShape,
    pub softness: f32,
    pub shadows: bool,
    pub blend: LightBlend,
}
impl Lamp {
    pub fn point(at: Point, radius: f32, color: Radiance) -> Self {
        Self {
            position: at,
            elevation: radius * 0.35,
            radius,
            color,
            intensity: 1.,
            mask: u32::MAX,
            shape: LampShape::Point,
            softness: 0.,
            shadows: true,
            blend: LightBlend::Add,
        }
    }
    pub fn validate(&self) -> Result<()> {
        require(
            valid(self.position)
                && finite_color(self.color)
                && self.elevation.is_finite()
                && self.elevation >= 0.
                && self.intensity.is_finite()
                && self.intensity >= 0.
                && self.intensity < 1e6
                && (0.0001..=1e7).contains(&self.radius)
                && self.softness.is_finite()
                && self.softness >= 0.
                && self.softness <= self.radius,
            "Invalid 2D lamp",
        )?;
        match &self.shape {
            LampShape::Spot {
                direction,
                inner,
                outer,
            } => require(
                valid(*direction)
                    && len(*direction) > 1e-7
                    && *inner >= 0.
                    && *inner < *outer
                    && *outer <= std::f32::consts::PI,
                "Invalid spot cone",
            )?,
            LampShape::Sprite { angle, .. } => {
                require(angle.is_finite(), "Invalid projector rotation")?
            }
            LampShape::Freeform(c) => {
                c.validate()?;
                require(
                    c.vertices.iter().all(|&p| len(p) <= self.radius),
                    "Freeform shape exceeds lamp radius",
                )?
            }
            LampShape::Sun { direction } => require(
                direction.iter().all(|x| x.is_finite()) && direction[2] > 0.,
                "Invalid sun",
            )?,
            LampShape::Point => {}
        }
        Ok(())
    }
}
fn finite_color(c: Radiance) -> bool {
    c.into_iter().all(|v| (0.0..=65504.).contains(&v))
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Occluder {
    pub a: Point,
    pub b: Point,
    pub mask: u32,
    pub opacity: f32,
}
impl Occluder {
    pub fn line(a: Point, b: Point) -> Self {
        Self {
            a,
            b,
            mask: u32::MAX,
            opacity: 1.,
        }
    }
    pub fn distance(self, at: Point) -> f32 {
        let d = sub(self.b, self.a);
        let t = (dot(sub(at, self.a), d) / dot(d, d).max(1e-10)).clamp(0., 1.);
        len(sub(at, lerp(self.a, self.b, t)))
    }
    pub fn cuts(self, a: Point, b: Point) -> bool {
        let x = sub(b, a);
        let y = sub(self.b, self.a);
        let v = sub(self.a, a);
        let d = cross(x, y);
        if d.abs() < 1e-6 {
            return false;
        }
        let t = cross(v, y) / d;
        let u = cross(v, x) / d;
        t > 0.0001 && t < 0.9999 && (0.0..1.0).contains(&u)
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Lighting {
    pub ambient: Radiance,
    pub lights: Vec<Lamp>,
    pub edges: Vec<Occluder>,
}
#[derive(Clone, Debug)]
pub struct Bins {
    pub origin: Point,
    pub pitch: Point,
    pub size: [u32; 2],
    pub offsets: Vec<u32>,
    pub lights: Vec<u32>,
}
impl Bins {
    pub fn at(&self, p: Point) -> &[u32] {
        let axis = |i: usize| {
            (((p[i] - self.origin[i]) / self.pitch[i]).floor() as u32).min(self.size[i] - 1)
        };
        let index = (axis(1) * self.size[0] + axis(0)) as usize;
        &self.lights[self.offsets[index] as usize..self.offsets[index + 1] as usize]
    }
}
impl Lighting {
    pub fn validate(&self, textures: &[Image]) -> Result<()> {
        require(
            finite_color(self.ambient) && self.lights.len() <= 16384 && self.edges.len() <= 262144,
            "Invalid illumination or scene budget",
        )?;
        for l in &self.lights {
            l.validate()?;
            if let LampShape::Sprite { image, .. } = l.shape {
                require(image < textures.len(), "Missing light cookie")?;
            }
        }
        require(
            self.edges.iter().all(|e| {
                valid(e.a)
                    && valid(e.b)
                    && len(sub(e.a, e.b)) > 1e-6
                    && (0.0..=1.0).contains(&e.opacity)
            }),
            "Invalid occluder",
        )
    }
    pub fn add_outline(&mut self, shape: &Contour, mask: u32, opacity: f32) -> Result<()> {
        shape.validate()?;
        require(
            (0.0..=1.).contains(&opacity) && self.edges.len() + shape.vertices.len() <= 262144,
            "Invalid shadow strength or edge count",
        )?;
        self.edges.extend(shape.edges().map(|(a, b)| Occluder {
            a,
            b,
            mask,
            opacity,
        }));
        Ok(())
    }
    pub fn bins(&self, bounds: [Point; 2], size: [u32; 2]) -> Result<Bins> {
        let [lo, hi] = bounds;
        let [w, h] = size;
        require(
            bounds.iter().copied().all(valid)
                && lo[0] < hi[0]
                && lo[1] < hi[1]
                && w > 0
                && h > 0
                && w.max(h) <= 512,
            "Invalid light-grid window",
        )?;
        let mut cells = vec![vec![]; (w * h) as usize];
        let pitch = [(hi[0] - lo[0]) / w as f32, (hi[1] - lo[1]) / h as f32];
        let mut entries = 0;
        for (i, l) in self.lights.iter().enumerate() {
            if l.mask == 0 || l.intensity <= 0. {
                continue;
            }
            let range = |k: usize| {
                if matches!(l.shape, LampShape::Sun { .. }) {
                    return 0..size[k];
                }
                let start =
                    (((l.position[k] - l.radius - lo[k]) / pitch[k]).floor() as u32).min(size[k]);
                let end =
                    (((l.position[k] + l.radius - lo[k]) / pitch[k]).ceil() as u32).min(size[k]);
                start..end
            };
            for y in range(1) {
                for x in range(0) {
                    entries += 1;
                    require(entries <= 4194304, "Light index budget exceeded")?;
                    cells[(y * w + x) as usize].push(i as u32);
                }
            }
        }
        let mut lights = vec![];
        let mut offsets = vec![0];
        for list in cells {
            lights.extend(list);
            offsets.push(lights.len() as u32);
        }
        Ok(Bins {
            origin: lo,
            pitch,
            size,
            lights,
            offsets,
        })
    }
    pub fn visibility(&self, a: Point, b: Point, mask: u32) -> f32 {
        let mut v = 1.;
        for &edge in &self.edges {
            if (edge.mask & mask) != 0 && edge.cuts(a, b) {
                v *= 1. - edge.opacity;
                if v <= 0. {
                    return 0.;
                }
            }
        }
        v
    }
    pub fn irradiance(
        &self,
        bins: &Bins,
        textures: &[Image],
        at: Point,
        normal: Radiance,
        mask: u32,
    ) -> Radiance {
        let mut result = self.ambient;
        for &i in bins.at(at) {
            let Some(l) = self.lights.get(i as usize) else {
                continue;
            };
            if l.mask & mask == 0 {
                continue;
            }
            let mut tint = l.color;
            let mut to = l.position;
            let mut incident = sub(to, at);
            let mut direction = [incident[0], incident[1], l.elevation];
            let mut weight = (1. - dot(incident, incident) / (l.radius * l.radius))
                .max(0.)
                .powi(2);
            match &l.shape {
                LampShape::Sun { direction: dir } => {
                    direction = *dir;
                    incident = mul(norm([dir[0], dir[1]]), l.radius);
                    to = add(at, incident);
                    weight = 1.;
                }
                LampShape::Spot {
                    direction: axis,
                    inner,
                    outer,
                } => {
                    let d = -dot(norm(incident), norm(*axis));
                    let q =
                        ((d - outer.cos()) / (inner.cos() - outer.cos()).max(1e-6)).clamp(0., 1.);
                    weight *= q * q * (3. - 2. * q);
                }
                LampShape::Freeform(path) => {
                    if !path.contains(mul(incident, -1.)) {
                        continue;
                    }
                }
                LampShape::Sprite { image, angle } => {
                    let Some(tex) = textures.get(*image) else {
                        continue;
                    };
                    let local = Transform::trs([0.; 2], -*angle, [1.; 2])
                        .vector(mul(incident, -0.5 / l.radius));
                    let pixel = order::sample(tex, add([0.5; 2], local), false);
                    for k in 0..3 {
                        tint[k] *= pixel[k] as f32 / 255.;
                    }
                    weight *= pixel[3] as f32 / 255.;
                }
                LampShape::Point => {}
            }
            weight *= crate::vfx::dot(crate::vfx::unit(direction), normal).max(0.);
            if weight <= 0. {
                continue;
            }
            if l.shadows {
                let side = mul(perp(norm(incident)), l.softness);
                let samples = if l.softness > 0. { 5 } else { 1 };
                weight *= (0..samples)
                    .map(|j| {
                        self.visibility(
                            at,
                            add(to, mul(side, (j as f32 - 2.) * 0.5)),
                            mask & l.mask,
                        )
                    })
                    .sum::<f32>()
                    / samples as f32;
            }
            for k in 0..3 {
                let v = weight * l.intensity * tint[k];
                result[k] = match l.blend {
                    LightBlend::Add => result[k] + v,
                    LightBlend::Max => result[k].max(v),
                    LightBlend::Screen => 1. - (1. - result[k].min(1.)) * (1. - v.min(1.)),
                };
            }
        }
        result
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Receiver {
    pub albedo: Radiance,
    pub normal: Radiance,
    pub emission: Radiance,
    pub mask: u32,
    pub solid: bool,
}
impl Default for Receiver {
    fn default() -> Self {
        Self {
            albedo: [0.7; 3],
            normal: [0., 0., 1.],
            emission: [0.; 3],
            mask: u32::MAX,
            solid: false,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LightMap {
    pub size: [u32; 2],
    pub bounds: [Point; 2],
    pub direct: Vec<Radiance>,
    pub indirect: Vec<Radiance>,
    pub distance: Vec<f32>,
    pub ao: Vec<f32>,
}
impl Lighting {
    /// Diffuse radiosity on a grid. Each iteration transports only energy
    /// from the previous bounce. Blockers affect light transport and AO.
    pub fn bake(
        &self,
        bounds: [Point; 2],
        size: [u32; 2],
        textures: &[Image],
        bounces: u32,
        receiver: impl Fn(Point) -> Receiver,
    ) -> Result<LightMap> {
        self.validate(textures)?;
        let [w, h] = size;
        require(
            w > 0 && h > 0 && w.max(h) <= 1024 && bounces <= 48,
            "Invalid irradiance resolution or bounce count",
        )?;
        let n = (w * h) as usize;
        let bins = self.bins(bounds, [w.div_ceil(8), h.div_ceil(8)])?;
        let mut output = LightMap {
            size,
            bounds,
            direct: Vec::with_capacity(n),
            indirect: vec![[0.; 3]; n],
            distance: Vec::with_capacity(n),
            ao: Vec::with_capacity(n),
        };
        let step = [
            (bounds[1][0] - bounds[0][0]) / w as f32,
            (bounds[1][1] - bounds[0][1]) / h as f32,
        ];
        let center = |x: u32, y: u32| {
            add(
                bounds[0],
                [(x as f32 + 0.5) * step[0], (y as f32 + 0.5) * step[1]],
            )
        };
        let mut data = Vec::with_capacity(n);
        let mut incoming = Vec::with_capacity(n);
        let mut links = vec![[0.; 4]; n];
        require(
            (n as u64) * (self.edges.len() as u64 + 1) <= 256_000_000,
            "Split the light bake into smaller regions",
        )?;
        for y in 0..h {
            for x in 0..w {
                let p = center(x, y);
                let r = receiver(p);
                require(
                    finite_color(r.albedo)
                        && finite_color(r.emission)
                        && r.normal.iter().all(|v| v.is_finite()),
                    "Nonfinite light bake receiver",
                )?;
                data.push(r);
                let mut d = len(sub(bounds[1], bounds[0]));
                for &edge in &self.edges {
                    if (edge.mask & r.mask) != 0 {
                        d = d.min(edge.distance(p))
                    }
                }
                output.distance.push(if r.solid { -d } else { d });
                let light = self.irradiance(&bins, textures, p, r.normal, r.mask);
                output.direct.push(light);
                incoming.push(std::array::from_fn::<_, 3, _>(|k| {
                    light[k] * r.albedo[k].min(1.) + r.emission[k]
                }));
                let i = (y * w + x) as usize;
                let mut visible = 0.;
                for (j, (dx, dy)) in [(-1, 0), (1, 0), (0, -1), (0, 1)].into_iter().enumerate() {
                    let (a, b) = (x as i32 + dx, y as i32 + dy);
                    if a < 0 || b < 0 || a >= w as i32 || b >= h as i32 {
                        visible += 1.;
                        continue;
                    }
                    let transmission = self.visibility(p, center(a as u32, b as u32), r.mask);
                    links[i][j] = transmission;
                    visible += transmission;
                }
                output.ao.push(
                    (0.5 + visible * 0.125) * (0.7 + 0.3 * (d / step[0].max(step[1])).min(1.)),
                );
            }
        }
        let mut next = vec![[0.; 3]; n];
        for _ in 0..bounces {
            for i in 0..n {
                let mut flux = [0.; 3];
                let dst = data[i];
                for (j, delta) in [-1, 1, -(w as isize), w as isize].into_iter().enumerate() {
                    if links[i][j] == 0. {
                        continue;
                    }
                    let source = (i as isize + delta) as usize;
                    if dst.mask & data[source].mask == 0 {
                        continue;
                    }
                    for (k, f) in flux.iter_mut().enumerate() {
                        *f += incoming[source][k] * links[i][j] * 0.2;
                    }
                }
                for k in 0..3 {
                    output.indirect[i][k] += flux[k];
                    next[i][k] = if dst.solid {
                        0.
                    } else {
                        flux[k] * dst.albedo[k].min(1.)
                    };
                }
            }
            std::mem::swap(&mut incoming, &mut next);
        }
        Ok(output)
    }
}
impl LightMap {
    pub fn image(&self, include_direct: bool) -> Result<Image> {
        let mut im = Image::blank(self.size)?;
        let n = im.rgba.len() / 4;
        require(
            self.direct.len() == n
                && self.indirect.len() == n
                && self.ao.len() == n
                && self.distance.len() == n,
            "Invalid light map",
        )?;
        for (i, v) in im.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            for (k, channel) in v[..3].iter_mut().enumerate() {
                let l = self.indirect[i][k]
                    + if include_direct {
                        self.direct[i][k]
                    } else {
                        0.
                    };
                *channel = ((l / (1. + l)) * 255.).round() as u8;
            }
            v[3] = (255. * self.ao[i]).round() as u8;
        }
        Ok(im)
    }
}

/// Persistent world-space lights. Geometry supplies the blockers separately.
/// A projected lamp indexes a page in the world's own tile atlas.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct LightRig {
    pub ambient: Radiance,
    pub lamps: Vec<Lamp>,
}
impl Default for LightRig {
    fn default() -> Self {
        Self {
            ambient: [1.; 3],
            lamps: Vec::new(),
        }
    }
}
impl LightRig {
    pub fn validate(&self, pages: usize) -> Result<()> {
        require(
            finite_color(self.ambient) && self.lamps.len() <= 16384,
            "Invalid light rig",
        )?;
        for lamp in &self.lamps {
            lamp.validate()?;
            if let LampShape::Sprite { image, .. } = lamp.shape {
                require(image < pages, "Light refers to an unknown atlas page")?;
            }
        }
        Ok(())
    }
    /// Replace direct lights, keeping the current collision edges. A game
    /// may append moving actor lights before rendering this frame.
    pub fn apply(&self, lighting: &mut Lighting, first: u32, pages: usize) -> Result<()> {
        self.validate(pages)?;
        let base = first as usize;
        require(
            base.checked_add(pages).is_some(),
            "Light page index overflow",
        )?;
        lighting.ambient = self.ambient;
        lighting.lights.clone_from(&self.lamps);
        for lamp in &mut lighting.lights {
            if let LampShape::Sprite { image, .. } = &mut lamp.shape {
                *image += base;
            }
        }
        Ok(())
    }
}
