//! Centred XZ height fields. Authoring, sampling, rendering and swept
//! clearance all share one grid. Heights and spacing are in centimetres.
use serde::{Deserialize, Serialize};
use std::io;
use xrack_runtime::{
    MeshAsset3D,
    scene3d::{Mesh3D, MeshAlphaMode, MeshAsset, MeshMaterial, MeshPart, MeshTopology, MeshVertex},
};

pub type Point = [f64; 2];
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    Grass,
    Earth,
    Rock,
    Road,
    Water,
    Bridge,
}

#[derive(Debug, Clone, Copy)]
pub enum Brush<'a> {
    Restore(&'a Terrain),
    Raise(i16),
    Ramp,
    /// Cut and fill a road along the complete stroke. The slope cap is
    /// rise per 100 horizontal units along the centerline.
    GradeRoad {
        max_percent: u16,
    },
    Terrace(u16),
    Noise {
        amplitude: u16,
        seed: u32,
    },
    Flatten(i16),
    Smooth,
    Paint(Surface),
    /// Signed opacity delta in the selected non-destructive paint layer.
    Layer {
        index: usize,
        amount: i16,
    },
}

/// Editing a semantic tile also changes ground navigation and foliage admission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileBrush {
    Stroke,
    Rectangle,
    Flood,
}

/// Optional side-view collision layer. Automatic tiles inherit passability
/// from the semantic surface. Explicit tiles never modify terrain artwork,
/// elevation, foliage, 3D physics or top-down navigation.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum PlatformTile {
    #[default]
    Auto,
    Empty,
    Solid,
    OneWay,
    RiseRight,
    RiseLeft,
    Ladder,
}
impl PlatformTile {
    pub const ALL: [Self; 7] = [
        Self::Auto,
        Self::Empty,
        Self::Solid,
        Self::OneWay,
        Self::RiseRight,
        Self::RiseLeft,
        Self::Ladder,
    ];
    pub fn resolve(self, surface: Surface) -> Self {
        match self {
            Self::Auto if surface.passable() => Self::Empty,
            Self::Auto => Self::Solid,
            other => other,
        }
    }
}
impl Surface {
    pub fn passable(self) -> bool {
        !matches!(self, Self::Rock | Self::Water)
    }
}

impl TileBrush {
    /// Rasterize in terrain coordinates once. Revisited stroke cells appear
    /// once. Flood uses the caller's equality for semantic or artwork cells.
    pub(crate) fn indices(
        self,
        [w, h]: [usize; 2],
        path: &[[usize; 2]],
        same: impl Fn(usize, usize) -> bool,
    ) -> io::Result<Vec<usize>> {
        if !(1..=256).contains(&path.len()) || path.iter().any(|&[x, y]| x >= w || y >= h) {
            return Err(invalid("Tile gesture outside terrain"));
        }
        let first = path[0];
        let last = path[path.len() - 1];
        let start = first[0] + first[1] * w;
        let mut cells = vec![];
        match self {
            Self::Stroke => {
                let mut seen = vec![false; w * h];
                seen[start] = true;
                cells.push(start);
                for segment in path.windows(2) {
                    let [a, b] = [segment[0], segment[1]];
                    let n = a[0].abs_diff(b[0]).max(a[1].abs_diff(b[1]));
                    for k in 1..=n {
                        let at = |i: usize| {
                            (((n - k) as u64 * a[i] as u64 + k as u64 * b[i] as u64 + n as u64 / 2)
                                / n as u64) as usize
                        };
                        let cell = at(0) + w * at(1);
                        if !seen[cell] {
                            seen[cell] = true;
                            cells.push(cell);
                        }
                    }
                }
            }
            Self::Rectangle => {
                for y in first[1].min(last[1])..=first[1].max(last[1]) {
                    cells
                        .extend((first[0].min(last[0])..=first[0].max(last[0])).map(|x| x + y * w));
                }
            }
            Self::Flood => {
                let mut seen = vec![false; w * h];
                let mut stack = vec![start];
                seen[start] = true;
                while let Some(i) = stack.pop() {
                    cells.push(i);
                    let mut visit = |j: usize| {
                        if !seen[j] {
                            seen[j] = true;
                            if same(j, start) {
                                stack.push(j);
                            }
                        }
                    };
                    if i % w != 0 {
                        visit(i - 1);
                    }
                    if i % w + 1 < w {
                        visit(i + 1);
                    }
                    if i >= w {
                        visit(i - w);
                    }
                    if i + w < w * h {
                        visit(i + w);
                    }
                }
            }
        }
        Ok(cells)
    }
}

impl Terrain {
    pub fn platform_tiles(&self) -> impl ExactSizeIterator<Item = PlatformTile> + '_ {
        self.0
            .surfaces
            .iter()
            .enumerate()
            .map(|(i, _)| self.0.platform.get(i).copied().unwrap_or_default())
    }
    pub fn platform_cells(&self) -> impl ExactSizeIterator<Item = PlatformTile> + '_ {
        self.platform_tiles()
            .zip(&self.0.surfaces)
            .map(|(t, &s)| t.resolve(s))
    }
    pub fn has_platform_tiles(&self) -> bool {
        !self.0.platform.is_empty()
    }
    pub fn paint_platform(
        &mut self,
        path: &[[usize; 2]],
        tile: PlatformTile,
        brush: TileBrush,
    ) -> io::Result<usize> {
        let indices = brush.indices(self.size(), path, |i, j| {
            let at = |n: usize| {
                self.0
                    .platform
                    .get(n)
                    .copied()
                    .unwrap_or_default()
                    .resolve(self.0.surfaces[n])
            };
            at(i) == at(j)
        })?;
        if self.0.platform.is_empty() {
            if tile == PlatformTile::Auto {
                return Ok(0);
            }
            self.0
                .platform
                .resize(self.0.surfaces.len(), PlatformTile::Auto);
        }
        let mut count = 0;
        for index in indices {
            if self.0.platform[index] != tile {
                self.0.platform[index] = tile;
                count += 1;
            }
        }
        if tile == PlatformTile::Auto && self.0.platform.iter().all(|v| *v == PlatformTile::Auto) {
            self.0.platform.clear();
        }
        Ok(count)
    }
    /// Replace base cells only, keeping elevation and non-destructive
    /// appearance layers intact. Validate the whole gesture before writing.
    pub fn paint_tiles(
        &mut self,
        path: &[[usize; 2]],
        material: Surface,
        brush: TileBrush,
    ) -> io::Result<usize> {
        let indices = brush.indices(self.size(), path, |i, j| {
            self.0.surfaces[i] == self.0.surfaces[j]
        })?;
        let mut changed = 0;
        for i in indices {
            if self.0.surfaces[i] != material {
                self.0.surfaces[i] = material;
                changed += 1;
            }
        }
        Ok(changed)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Samples {
    size: [usize; 2],
    spacing: u16,
    heights: Vec<i16>,
    surfaces: Vec<Surface>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    platform: Vec<PlatformTile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    paint: Vec<PaintLayer>,
}

/// The base surface remains the navigation and placement material. The
/// overlay masks affect appearance, including both near and distant patches.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PaintLayer {
    pub material: Surface,
    pub opacity: u8,
    pub visible: bool,
    pub locked: bool,
    mask: Vec<u8>,
}
impl PaintLayer {
    pub fn painted_cells(&self) -> usize {
        self.mask.iter().filter(|&&v| v > 0).count()
    }
}
fn invalid(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s)
}
fn cells([w, h]: [usize; 2], spacing: u16) -> io::Result<usize> {
    let count = w.checked_mul(h).unwrap_or(0);
    if spacing == 0 || !(1..=131_072).contains(&count) {
        return Err(invalid("invalid terrain dimensions"));
    }
    Ok(count)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(try_from = "Samples")]
pub struct Terrain(Samples);
impl TryFrom<Samples> for Terrain {
    type Error = io::Error;
    fn try_from(mut samples: Samples) -> io::Result<Self> {
        let [w, h] = samples.size;
        if cells(samples.size, samples.spacing)? != samples.surfaces.len()
            || (w + 1) * (h + 1) != samples.heights.len()
            || (!samples.platform.is_empty() && samples.platform.len() != samples.surfaces.len())
            || samples.paint.len() > 8
            || samples
                .paint
                .iter()
                .any(|layer| layer.mask.len() != samples.surfaces.len())
        {
            return Err(invalid("incorrect terrain sample count"));
        }
        if samples.platform.iter().all(|v| *v == PlatformTile::Auto) {
            samples.platform.clear();
        }
        Ok(Self(samples))
    }
}

fn distance([x, z]: Point, a: Point, b: Point) -> f64 {
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let t = (((x - a[0]) * dx + (z - a[1]) * dz) / (dx * dx + dz * dz).max(f64::MIN_POSITIVE))
        .clamp(0., 1.);
    (x - a[0] - dx * t).hypot(z - a[1] - dz * t)
}

impl Terrain {
    /// Keep non-overlapping brush strokes from both authors. Ask once for
    /// conflicting cells in each channel instead of once for every texel.
    pub(crate) fn reconcile(
        self,
        mut local: Self,
        remote: Self,
        choose: &mut impl FnMut(crate::map::EditConflict) -> io::Result<crate::map::EditChoice>,
    ) -> io::Result<Self> {
        use crate::map::{EditChoice, EditConflict, reconcile};
        for side in [&local, &remote] {
            if self.0.size != side.0.size
                || self.0.spacing != side.0.spacing
                || self.0.paint.iter().map(|l| l.material).ne(side
                    .0
                    .paint
                    .iter()
                    .map(|l| l.material))
            {
                return Err(invalid(
                    "Cannot merge terrain with different dimensions or layer structures",
                ));
            }
        }
        fn merge<T: Copy + PartialEq + std::fmt::Debug>(
            name: &str,
            width: usize,
            base: &[T],
            left: &mut [T],
            right: &[T],
            choose: &mut impl FnMut(EditConflict) -> io::Result<EditChoice>,
        ) -> io::Result<()> {
            let mut conflicts = vec![];
            for i in 0..base.len() {
                if left[i] == base[i] {
                    left[i] = right[i];
                } else if right[i] != base[i] && left[i] != right[i] {
                    conflicts.push(i);
                }
            }
            if conflicts.is_empty() {
                return Ok(());
            }
            let preview = |v: &[T]| {
                conflicts
                    .iter()
                    .take(12)
                    .map(|&i| format!("({}, {})  {:?}", i % width, i / width, v[i]))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            let row = EditConflict {
                actor: 0,
                path: format!("Terrain {name} · {} overlapping samples", conflicts.len()),
                base: preview(base),
                local: preview(left),
                remote: preview(right),
            };
            if choose(row)? == EditChoice::Remote {
                for i in conflicts {
                    left[i] = right[i];
                }
            }
            Ok(())
        }
        let w = self.0.size[0];
        merge(
            "Height",
            w + 1,
            &self.0.heights,
            &mut local.0.heights,
            &remote.0.heights,
            choose,
        )?;
        merge(
            "Surface",
            w,
            &self.0.surfaces,
            &mut local.0.surfaces,
            &remote.0.surfaces,
            choose,
        )?;
        if self.has_platform_tiles() || local.has_platform_tiles() || remote.has_platform_tiles() {
            let mut tiles = local.platform_tiles().collect::<Vec<_>>();
            merge(
                "Platform collision",
                w,
                &self.platform_tiles().collect::<Vec<_>>(),
                &mut tiles,
                &remote.platform_tiles().collect::<Vec<_>>(),
                choose,
            )?;
            if tiles.iter().all(|v| *v == PlatformTile::Auto) {
                tiles.clear();
            }
            local.0.platform = tiles;
        }
        for (i, (a, (b, c))) in self
            .0
            .paint
            .iter()
            .zip(local.0.paint.iter_mut().zip(&remote.0.paint))
            .enumerate()
        {
            let key = format!("Paint layer {}", i + 1);
            merge(&key, w, &a.mask, &mut b.mask, &c.mask, choose)?;
            b.opacity = reconcile(
                &format!("{key} opacity"),
                &a.opacity,
                &b.opacity,
                &c.opacity,
                choose,
            )?;
            b.visible = reconcile(
                &format!("{key} visibility"),
                &a.visible,
                &b.visible,
                &c.visible,
                choose,
            )?;
            b.locked = reconcile(
                &format!("{key} lock"),
                &a.locked,
                &b.locked,
                &c.locked,
                choose,
            )?;
        }
        Ok(local)
    }
    pub fn sample(
        size: [usize; 2],
        spacing_cm: u16,
        mut height: impl FnMut(Point) -> i16,
        mut material: impl FnMut(Point) -> Surface,
    ) -> io::Result<Self> {
        let [w, h] = size;
        let count = cells(size, spacing_cm)?;
        let mut terrain = Self(Samples {
            size,
            spacing: spacing_cm,
            heights: Vec::with_capacity((w + 1) * (h + 1)),
            surfaces: Vec::with_capacity(count),
            platform: Vec::new(),
            paint: Vec::new(),
        });
        for row in 0..=h {
            for col in 0..=w {
                let p = terrain.world(col as f64, row as f64);
                terrain.0.heights.push(height(p));
                if row < h && col < w {
                    let center = terrain.world(col as f64 + 0.5, row as f64 + 0.5);
                    terrain.0.surfaces.push(material(center));
                }
            }
        }
        Ok(terrain)
    }
    pub fn layers(&self) -> &[PaintLayer] {
        &self.0.paint
    }
    pub fn new_layer(&mut self, material: Surface) -> io::Result<usize> {
        if self.0.paint.len() >= 8 {
            return Err(invalid("Up to eight paint layers"));
        }
        let i = self.0.paint.len();
        self.0.paint.push(PaintLayer {
            material,
            opacity: 255,
            visible: true,
            locked: false,
            mask: vec![0; self.0.surfaces.len()],
        });
        Ok(i)
    }
    pub fn layer_mut(&mut self, i: usize) -> io::Result<&mut PaintLayer> {
        self.0
            .paint
            .get_mut(i)
            .ok_or_else(|| invalid("Select a surface layer"))
    }
    pub fn reorder_layer(&mut self, i: usize, j: usize) -> io::Result<()> {
        if i >= self.layers().len() || j >= self.layers().len() {
            return Err(invalid("Reached the layer boundary"));
        }
        if self.layers()[i].locked || self.layers()[j].locked {
            return Err(invalid("Unlock the layer first"));
        }
        self.0.paint.swap(i, j);
        Ok(())
    }
    pub fn remove_layer(&mut self, i: usize) -> io::Result<()> {
        if self.layer_mut(i)?.locked {
            return Err(invalid("Unlock the layer first"));
        }
        self.0.paint.remove(i);
        Ok(())
    }
    pub fn paint_color(
        &self,
        index: usize,
        color: impl Fn(Surface) -> [f32; 3],
    ) -> Option<[f32; 3]> {
        let mut rgb = color(*self.0.surfaces.get(index)?);
        for layer in self.layers().iter().filter(|l| l.visible) {
            let alpha = f32::from(*layer.mask.get(index)?) * f32::from(layer.opacity) / 65025.;
            let other = color(layer.material);
            for i in 0..3 {
                rgb[i] += (other[i] - rgb[i]) * alpha;
            }
        }
        Some(rgb)
    }
    pub fn size(&self) -> [usize; 2] {
        self.0.size
    }
    pub fn spacing(&self) -> f64 {
        f64::from(self.0.spacing) / 100.
    }
    /// Independent of streamed visual LODs. Preserve every authored vertex
    /// and the same signed centimeter elevation used by the render mesh.
    pub fn collision_shape(&self, span: [f64; 2]) -> io::Result<xrack_runtime::PhysicsShape3D> {
        let samples = self
            .heights()
            .iter()
            .map(|&v| f32::from(v) * 0.01)
            .collect::<Vec<_>>();
        xrack_runtime::PhysicsShape3D::height_grid(
            self.size().map(|s| s + 1),
            &samples,
            span[0],
            span[1],
        )
        .ok_or_else(|| invalid("invalid terrain collision surface"))
    }
    pub fn heights(&self) -> &[i16] {
        &self.0.heights
    }
    pub fn surfaces(&self) -> &[Surface] {
        &self.0.surfaces
    }
    pub fn symmetric(&self) -> bool {
        self.heights().iter().eq(self.heights().iter().rev())
            && self.surfaces().iter().eq(self.surfaces().iter().rev())
    }
    pub fn max_rise(&self) -> u16 {
        let pitch = self.size()[0] + 1;
        let mut peak = 0;
        for (i, &v) in self.heights().iter().enumerate() {
            if i % pitch != 0 {
                peak = peak.max(v.abs_diff(self.heights()[i - 1]));
            }
            if i >= pitch {
                peak = peak.max(v.abs_diff(self.heights()[i - pitch]));
            }
        }
        peak
    }
    fn world(&self, x: f64, z: f64) -> Point {
        [
            (x - self.size()[0] as f64 * 0.5) * self.spacing(),
            (z - self.size()[1] as f64 * 0.5) * self.spacing(),
        ]
    }
    fn sample_coords(&self, [x, z]: Point) -> Point {
        [
            x / self.spacing() + self.size()[0] as f64 * 0.5,
            z / self.spacing() + self.size()[1] as f64 * 0.5,
        ]
    }
    fn vertex(&self, x: usize, z: usize) -> f64 {
        f64::from(self.heights()[z * (self.size()[0] + 1) + x]) / 100.
    }
    fn cell(&self, p: Point) -> [usize; 2] {
        let [x, z] = self.sample_coords(p);
        [
            (x as usize).min(self.size()[0] - 1),
            (z as usize).min(self.size()[1] - 1),
        ]
    }
    pub fn surface(&self, p: Point) -> Surface {
        let [x, z] = self.cell(p);
        self.surfaces()[z * self.size()[0] + x]
    }
    /// Evaluate the actual triangle at p, including the diagonal used by mesh().
    pub fn elevation(&self, p: Point) -> f64 {
        let [x, z] = self.cell(p);
        let [u, v] = self.sample_coords(p);
        let (u, v) = ((u - x as f64).clamp(0., 1.), (v - z as f64).clamp(0., 1.));
        let b = self.vertex(x + 1, z);
        let c = self.vertex(x, z + 1);
        if u + v <= 1. {
            self.vertex(x, z) * (1. - u - v) + u * b + v * c
        } else {
            self.vertex(x + 1, z + 1) * (u + v - 1.) + (1. - v) * b + (1. - u) * c
        }
    }

    /// First intersection with the rendered height field, in segment order.
    /// Between crossings of x, z and x+z grid lines the height difference
    /// is affine. This also handles cliffs where iterative height probes
    /// oscillate between two triangles. The surface has no infinite skirt.
    pub fn intersect_segment(&self, from: [f64; 3], to: [f64; 3]) -> Option<[f64; 3]> {
        if from.iter().chain(to.iter()).any(|v| !v.is_finite()) {
            return None;
        }
        let [x, z] = self.sample_coords([from[0], from[2]]);
        let [u, v] = self.sample_coords([to[0], to[2]]);
        let [w, h] = self.size();
        let mut times = vec![0., 1.];
        for (a, b, n) in [(x, u, w), (z, v, h), (x + z, u + v, w + h)] {
            if a == b {
                continue;
            }
            let first = a.min(b).ceil().clamp(0., n as f64) as usize;
            let last = a.max(b).floor().clamp(0., n as f64) as usize;
            for plane in first..=last {
                let t = (plane as f64 - a) / (b - a);
                if (0.0..1.0).contains(&t) {
                    times.push(t);
                }
            }
        }
        times.sort_unstable_by(f64::total_cmp);
        let point =
            |t: f64| -> [f64; 3] { std::array::from_fn(|i| from[i] + t * (to[i] - from[i])) };
        let mut previous = None;
        for t in times {
            let p = point(t);
            let [gx, gz] = self.sample_coords([p[0], p[2]]);
            if gx < -1e-8 || gz < -1e-8 || gx > w as f64 + 1e-8 || gz > h as f64 + 1e-8 {
                previous = None;
                continue;
            }
            let gap = p[1] - self.elevation([p[0], p[2]]);
            if gap.abs() < 1e-9 {
                return Some(p);
            }
            if let Some((last, d)) = previous
                && (d < 0.) != (gap < 0.)
            {
                return Some(point(last + (t - last) * d / (d - gap)));
            }
            previous = Some((t, gap));
        }
        None
    }

    /// One stroke samples each affected point once. The optional rotational
    /// copy shares the same falloff, including where the two halves overlap.
    pub fn stroke(
        &mut self,
        a: Point,
        b: Point,
        radius: f64,
        brush: Brush<'_>,
        mirror: bool,
    ) -> io::Result<()> {
        self.stroke_path(&[a, b], radius, brush, mirror, 0.)
    }

    /// Sample the union of the brush discs once. Hardness is the radius of
    /// the full-strength core, expressed as a fraction of the total radius.
    pub fn stroke_path(
        &mut self,
        path: &[Point],
        radius: f64,
        brush: Brush<'_>,
        mirror: bool,
        hardness: f64,
    ) -> io::Result<()> {
        if !(2..=256).contains(&path.len())
            || !path
                .iter()
                .flatten()
                .all(|v| v.is_finite() && v.abs() <= 1e10)
            || !radius.is_finite()
            || radius <= 0.
            || !(0.0..=1.).contains(&hardness)
            || matches!(brush, Brush::Terrace(0))
        {
            return Err(invalid("invalid terrain stroke"));
        }
        let mut total = 0.;
        let segments = path
            .windows(2)
            .map(|s| {
                let [x, z] = s[0];
                let (dx, dz) = (s[1][0] - x, s[1][1] - z);
                let len = dx.hypot(dz);
                let start = total;
                total += len;
                (
                    x,
                    z,
                    dx,
                    dz,
                    start,
                    len,
                    1. / (dx * dx + dz * dz).max(f64::MIN_POSITIVE),
                )
            })
            .collect::<Vec<_>>();
        let (start_height, end_height) = if matches!(brush, Brush::Ramp | Brush::GradeRoad { .. }) {
            if total <= 1e-8 {
                return Err(invalid("A ramp requires distinct endpoints"));
            }
            (
                self.elevation(path[0]) * 100.,
                self.elevation(path[path.len() - 1]) * 100.,
            )
        } else {
            (0., 0.)
        };
        let hardness = if let Brush::GradeRoad { max_percent } = brush {
            if !(1..=100).contains(&max_percent)
                || (start_height - end_height).abs() > total * f64::from(max_percent) + 1e-6
            {
                return Err(invalid("Road slope exceeds the selected grade"));
            }
            if path.iter().any(|p| {
                self.extent()
                    .into_iter()
                    .zip(p)
                    .any(|(span, axis)| 2. * axis.abs() > span + 1e-6)
            }) {
                return Err(invalid("Road path outside the terrain"));
            }
            hardness.clamp(0.5, 0.95)
        } else {
            hardness
        };
        let nearest = |p: Point| {
            let mut best = radius * radius;
            let mut along = 0.;
            for sign in [1., -1.].into_iter().take(if mirror { 2 } else { 1 }) {
                for &(x, z, dx, dz, start, len, inv) in &segments {
                    let (a, b) = (sign * p[0] - x, sign * p[1] - z);
                    let t = ((a * dx + b * dz) * inv).clamp(0., 1.);
                    let d = (a - t * dx).powi(2) + (b - t * dz).powi(2);
                    if d < best {
                        best = d;
                        along = start + len * t;
                    }
                }
            }
            let weight = if best >= radius * radius {
                0.
            } else if hardness >= 1. {
                1.
            } else {
                ((1. - best.sqrt() / radius) / (1. - hardness)).clamp(0., 1.)
            };
            (weight, along)
        };
        let [w, h] = self.size();
        if let Brush::Restore(base) = brush {
            if self.size() != base.size() || self.0.spacing != base.0.spacing {
                return Err(invalid("different terrain size"));
            }
            for z in 0..h {
                for x in 0..w {
                    if nearest(self.world(x as f64 + 0.5, z as f64 + 0.5)).0 > 0. {
                        self.0.surfaces[z * w + x] = base.0.surfaces[z * w + x];
                    }
                }
            }
        }
        if let Brush::Layer { index, amount } = brush {
            if self.layer_mut(index)?.locked || amount.unsigned_abs() > 255 {
                return Err(invalid("Paint layer locked or invalid strength"));
            }
            for z in 0..h {
                for x in 0..w {
                    let t = nearest(self.world(x as f64 + 0.5, z as f64 + 0.5)).0;
                    let value = &mut self.0.paint[index].mask[z * w + x];
                    *value = (f64::from(*value) + t * t * (3. - 2. * t) * f64::from(amount))
                        .round()
                        .clamp(0., 255.) as u8;
                }
            }
            return Ok(());
        }
        if let Brush::Paint(surface) = brush {
            for z in 0..h {
                for x in 0..w {
                    if nearest(self.world(x as f64 + 0.5, z as f64 + 0.5)).0 > 0. {
                        self.0.surfaces[z * w + x] = surface;
                    }
                }
            }
            return Ok(());
        }
        if matches!(brush, Brush::GradeRoad { .. }) {
            // Only the level core receives the road material. The shoulder
            // blends into existing heights without overwriting its surface.
            for z in 0..h {
                for x in 0..w {
                    if nearest(self.world(x as f64 + 0.5, z as f64 + 0.5)).0 >= 1. {
                        self.0.surfaces[z * w + x] = Surface::Road;
                    }
                }
            }
        }
        let source = self.0.heights.clone();
        for z in 0..=h {
            for x in 0..=w {
                let (t, along) = nearest(self.world(x as f64, z as f64));
                if t <= 0. {
                    continue;
                }
                let weight = t * t * (3. - 2. * t);
                let i = z * (w + 1) + x;
                let old = f64::from(source[i]);
                let target = match brush {
                    Brush::Restore(base) => f64::from(base.heights()[i]),
                    Brush::Raise(delta) => old + f64::from(delta),
                    Brush::Flatten(level) => f64::from(level),
                    Brush::Ramp | Brush::GradeRoad { .. } => {
                        start_height + (end_height - start_height) * along / total
                    }
                    Brush::Terrace(step) => (old / f64::from(step)).round() * f64::from(step),
                    Brush::Noise { amplitude, seed } => {
                        let index = if mirror {
                            i.min(source.len() - 1 - i)
                        } else {
                            i
                        };
                        let mut v = (index as u32 ^ seed).wrapping_mul(0x9e3779b9);
                        v = (v ^ (v >> 16)).wrapping_mul(0x7feb352d);
                        old + f64::from(amplitude)
                            * (f64::from(v ^ (v >> 15)) / f64::from(u32::MAX) * 2. - 1.)
                    }
                    Brush::Smooth => {
                        let mut total = 0i32;
                        let mut count = 0;
                        for row in z.saturating_sub(1)..=(z + 1).min(h) {
                            for col in x.saturating_sub(1)..=(x + 1).min(w) {
                                total += i32::from(source[row * (w + 1) + col]);
                                count += 1;
                            }
                        }
                        f64::from(total) / f64::from(count)
                    }
                    Brush::Paint(_) | Brush::Layer { .. } => unreachable!(),
                };
                self.0.heights[i] = (old + (target - old) * weight).round() as i16;
            }
        }
        Ok(())
    }

    /// Disc sweep against cells. Test the segment against two extended
    /// rectangles and the four corner discs to prevent diagonal leakage.
    pub fn clear(
        &self,
        a: Point,
        b: Point,
        radius: f64,
        blocked: impl Fn(Surface) -> bool,
    ) -> bool {
        self.clear_grid(a, b, radius, [self.spacing(); 2], blocked)
    }
    pub(crate) fn clear_grid(
        &self,
        a: Point,
        b: Point,
        radius: f64,
        pitch: Point,
        blocked: impl Fn(Surface) -> bool,
    ) -> bool {
        if !radius.is_finite()
            || radius < 0.
            || !a.into_iter().chain(b).all(f64::is_finite)
            || !pitch.into_iter().all(|n| n.is_finite() && n > 0.)
        {
            return false;
        }
        let [half_x, half_z] = pitch.map(|p| p * 0.5);
        for (_, c, surface) in self.sweep_cells(a, b, radius, pitch) {
            if !blocked(surface) {
                continue;
            }
            let hit = |bounds: Point| {
                let (mut lo, mut hi) = (0f64, 1f64);
                for i in 0..2 {
                    let d = b[i] - a[i];
                    let p = c[i] - a[i];
                    if d.abs() < 1e-12 {
                        if p.abs() > bounds[i] {
                            return false;
                        }
                    } else {
                        let u = (p - bounds[i]) / d;
                        let v = (p + bounds[i]) / d;
                        lo = lo.max(u.min(v));
                        hi = hi.min(u.max(v));
                    }
                }
                lo <= hi
            };
            if hit([half_x + radius, half_z]) || hit([half_x, half_z + radius]) {
                return false;
            }
            for dx in [-half_x, half_x] {
                for dz in [-half_z, half_z] {
                    if distance([c[0] + dx, c[1] + dz], a, b) <= radius {
                        return false;
                    }
                }
            }
        }
        true
    }

    pub(crate) fn sweep_cells(
        &self,
        a: Point,
        b: Point,
        radius: f64,
        pitch: Point,
    ) -> impl Iterator<Item = ([usize; 2], Point, Surface)> + '_ {
        let size = self.size();
        let cell = |p: Point| -> [usize; 2] {
            std::array::from_fn(|i| {
                ((p[i] / pitch[i] + size[i] as f64 * 0.5) as usize).min(size[i] - 1)
            })
        };
        let [lx, lz] = cell([a[0].min(b[0]) - radius, a[1].min(b[1]) - radius]);
        let [hx, hz] = cell([a[0].max(b[0]) + radius, a[1].max(b[1]) + radius]);
        (lz..=hz).flat_map(move |z| {
            (lx..=hx).map(move |x| {
                let center = [
                    (x as f64 + 0.5 - size[0] as f64 * 0.5) * pitch[0],
                    (z as f64 + 0.5 - size[1] as f64 * 0.5) * pitch[1],
                ];
                ([x, z], center, self.surfaces()[z * size[0] + x])
            })
        })
    }

    /// Build an immutable vertex-coloured mesh once when publishing a level.
    pub fn mesh(&self, paint: impl FnMut(Point, Surface) -> [f32; 3]) -> io::Result<MeshAsset3D> {
        self.build_mesh(self.full_patch(), paint, None)
    }

    /// Align a top-down RGBA8 material map with the same XZ sample domain.
    pub fn textured_mesh(&self, size: [u32; 2], rgba: Vec<u8>) -> io::Result<MeshAsset3D> {
        self.textured_patch(self.full_patch(), size, rgba)
    }
    fn full_patch(&self) -> [usize; 4] {
        let [w, h] = self.size();
        [0, 0, w, h]
    }
    /// Build a piece in the original height field's coordinates. Edge normals
    /// use neighbors on both sides, even when the adjacent tile is unloaded.
    pub fn textured_patch(
        &self,
        patch: [usize; 4],
        size: [u32; 2],
        rgba: Vec<u8>,
    ) -> io::Result<MeshAsset3D> {
        self.build_mesh(patch, |_, _| [1.; 3], Some(Self::texture(size, rgba)?))
    }
    fn texture(size: [u32; 2], rgba: Vec<u8>) -> io::Result<xrack_runtime::scene3d::MeshTexture> {
        use xrack_runtime::scene3d::{
            MeshImage, MeshTexture, TextureFilter, TextureSampling, TextureTransform, TextureWrap,
        };
        let image = MeshImage::new(size, rgba).ok_or_else(|| invalid("invalid terrain texture"))?;
        let texture = MeshTexture {
            image: std::sync::Arc::new(image),
            sampling: TextureSampling {
                wrap: [TextureWrap::Clamp; 2],
                min_filter: TextureFilter::Linear,
                mag_filter: TextureFilter::Linear,
                mip_filter: Some(TextureFilter::Linear),
                max_anisotropy: 4,
            },
            uv_slot: 0,
            transform: TextureTransform::IDENTITY,
        };
        Ok(texture)
    }

    /// Decimate patch interiors while keeping every boundary vertex. Tile
    /// boundaries match the full mesh even with a finer neighbor.
    pub fn distant_patch(&self, rect: [usize; 4], rgba: Vec<u8>) -> io::Result<MeshAsset3D> {
        self.lod_patch(rect, 4, rgba)
    }
    /// Decimate only interior vertices. All levels retain the same edge
    /// samples so adjoining pages can change detail independently.
    pub fn lod_patch(
        &self,
        [x0, z0, x1, z1]: [usize; 4],
        stride: usize,
        rgba: Vec<u8>,
    ) -> io::Result<MeshAsset3D> {
        let [w, h] = self.size();
        if x0 >= x1 || z0 >= z1 || x1 > w || z1 > h {
            return Err(invalid("invalid terrain bounds"));
        }
        let texture = Self::texture([((x1 - x0) * 2) as u32, ((z1 - z0) * 2) as u32], rgba)?;
        let vertex = |x: f64, z: f64| {
            let p = self.world(x, z);
            let delta = self.spacing();
            let dx = self.elevation([p[0] - delta, p[1]]) - self.elevation([p[0] + delta, p[1]]);
            let dz = self.elevation([p[0], p[1] - delta]) - self.elevation([p[0], p[1] + delta]);
            let length = dx.hypot(dz).hypot(2. * delta);
            MeshVertex {
                position: [p[0] as f32, self.elevation(p) as f32, p[1] as f32],
                normal: [dx, 2. * delta, dz].map(|v| (v / length) as f32),
                uv: [
                    (x - x0 as f64) as f32 / (x1 - x0) as f32,
                    (z - z0 as f64) as f32 / (z1 - z0) as f32,
                ],
                uv1: [0.; 2],
                color: [1.; 4],
            }
        };
        let mut vertices = Vec::new();
        if !matches!(stride, 2 | 4 | 8) {
            return Err(invalid("unsupported terrain LOD stride"));
        }
        for z in (z0..z1).step_by(stride) {
            for x in (x0..x1).step_by(stride) {
                let u = (x + stride).min(x1);
                let v = (z + stride).min(z1);
                let mid = vertex((x + u) as f64 / 2., (z + v) as f64 / 2.);
                let mut edge = |a: [usize; 2], b: [usize; 2], outer: bool| {
                    let n = if outer {
                        a[0].abs_diff(b[0]) + a[1].abs_diff(b[1])
                    } else {
                        1
                    };
                    let sample = |i: usize| {
                        vertex(
                            ((n - i) * a[0] + i * b[0]) as f64 / n as f64,
                            ((n - i) * a[1] + i * b[1]) as f64 / n as f64,
                        )
                    };
                    for i in 0..n {
                        vertices.extend([mid, sample(i), sample(i + 1)]);
                    }
                };
                edge([x, z], [x, v], x == x0);
                edge([x, v], [u, v], v == z1);
                edge([u, v], [u, z], u == x1);
                edge([u, z], [x, z], z == z0);
            }
        }
        surface_mesh(vertices, Some(texture))
    }
    fn build_mesh(
        &self,
        [x0, z0, x1, z1]: [usize; 4],
        paint: impl FnMut(Point, Surface) -> [f32; 3],
        texture: Option<xrack_runtime::scene3d::MeshTexture>,
    ) -> io::Result<MeshAsset3D> {
        surface_mesh(self.patch_vertices([x0, z0, x1, z1], paint)?, texture)
    }
    /// A rigid GPU batch uses a uniform material with per-instance tint.
    /// Preserve the exact tessellation and normals used by painted terrain.
    pub fn rigid_mesh(&self) -> io::Result<Mesh3D> {
        let vertices = self.patch_vertices(self.full_patch(), |_, _| [1.; 3])?;
        surface_geometry(vertices, None, false)
    }

    /// Compare all heights on the edge shared with a neighboring equal-resolution tile.
    pub fn joins(&self, other: &Self, direction: [i32; 2]) -> bool {
        let [w, h] = self.size();
        if other.size() != self.size() || other.0.spacing != self.0.spacing {
            return false;
        }
        match direction {
            [1, 0] => (0..=h).all(|z| self.vertex(w, z) == other.vertex(0, z)),
            [0, 1] => (0..=w).all(|x| self.vertex(x, h) == other.vertex(x, 0)),
            [-1, 0] => other.joins(self, [1, 0]),
            [0, -1] => other.joins(self, [0, 1]),
            _ => false,
        }
    }
    pub fn extent(&self) -> [f64; 2] {
        self.size().map(|n| n as f64 * self.spacing())
    }

    fn patch_vertices(
        &self,
        [x0, z0, x1, z1]: [usize; 4],
        mut paint: impl FnMut(Point, Surface) -> [f32; 3],
    ) -> io::Result<Vec<MeshVertex>> {
        let [w, h] = self.size();
        if x0 >= x1 || z0 >= z1 || x1 > w || z1 > h {
            return Err(invalid("invalid terrain tile bounds"));
        }
        let mut vertices = Vec::with_capacity((x1 - x0) * (z1 - z0) * 6);
        for z in z0..z1 {
            for x in x0..x1 {
                let mat = self.surfaces()[x + z * w];
                let corners = [(x, z), (x + 1, z), (x, z + 1), (x + 1, z + 1)].map(|(i, j)| {
                    let p = self.world(i as f64, j as f64);
                    let [r, g, b] = paint(p, mat);
                    let s = self.spacing() as f32;
                    let dx = (self.vertex(i.saturating_sub(1), j) - self.vertex((i + 1).min(w), j))
                        as f32;
                    let dz = (self.vertex(i, j.saturating_sub(1)) - self.vertex(i, (j + 1).min(h)))
                        as f32;
                    let length = dx.hypot(2. * s).hypot(dz);
                    MeshVertex {
                        position: [p[0] as f32, self.vertex(i, j) as f32, p[1] as f32],
                        normal: [dx / length, 2. * s / length, dz / length],
                        uv: [
                            (i - x0) as f32 / (x1 - x0) as f32,
                            (j - z0) as f32 / (z1 - z0) as f32,
                        ],
                        uv1: [0.; 2],
                        color: [r, g, b, 1.],
                    }
                });
                vertices.extend([0, 2, 1, 1, 2, 3].map(|i| corners[i]));
            }
        }
        Ok(vertices)
    }
}
pub(crate) fn surface_mesh(
    vertices: Vec<MeshVertex>,
    texture: Option<xrack_runtime::scene3d::MeshTexture>,
) -> io::Result<MeshAsset3D> {
    Ok(MeshAsset3D::new(MeshAsset::Static(surface_geometry(
        vertices, texture, true,
    )?)))
}
pub(crate) fn surface_material(
    texture: Option<xrack_runtime::scene3d::MeshTexture>,
    vertex_colors: bool,
) -> MeshMaterial {
    MeshMaterial {
        point_size: 1.,
        line_width: 1.,
        opacity: 1.,
        opacity_texture: None,
        invert_opacity_map_value: false,
        shader: None,
        channels: Default::default(),
        vertex_colors,
        vertex_masks: Default::default(),
        cull_mode: Default::default(),
        depth_draw_mode: Default::default(),
        blend_mode: Default::default(),
        base_color: [1.; 4],
        alpha_mode: MeshAlphaMode::Opaque,
        base_texture: texture,
        base_item: None,
        pbr: None,
    }
}
fn surface_geometry(
    vertices: Vec<MeshVertex>,
    texture: Option<xrack_runtime::scene3d::MeshTexture>,
    vertex_colors: bool,
) -> io::Result<Mesh3D> {
    let part = MeshPart {
        lighting: Default::default(),
        topology: MeshTopology::Triangles,
        vertices: 0..vertices.len(),
        material: 0,
        volume_inverse: None,
    };
    let material = surface_material(texture, vertex_colors);
    Mesh3D::imported(vertices, Vec::new(), vec![part], vec![material]).map_err(invalid)
}

#[test]
fn segment_intersects_nearest_terrain_triangle_and_respects_edges() -> io::Result<()> {
    let t = Terrain::sample(
        [4, 2],
        100,
        |[x, _]| if x == 0. { 200 } else { 0 },
        |_| Surface::Grass,
    )?;
    for side in [-1., 1.] {
        let hit = t
            .intersect_segment([3. * side, 1., 0.], [-3. * side, 1., 0.])
            .unwrap();
        assert!((hit[0] - 0.5 * side).abs() < 1e-9);
    }
    assert!(t.intersect_segment([2.1, 4., 0.], [2.1, -1., 0.]).is_none());
    let slope = Terrain::sample(
        [1, 1],
        100,
        |[x, z]| if x > 0. && z > 0. { 200 } else { 0 },
        |_| Surface::Grass,
    )?;
    let hit = slope
        .intersect_segment([0.25, 3., 0.25], [0.25, -1., 0.25])
        .unwrap();
    assert!((hit[1] - 1.).abs() < 1e-9);
    Ok(())
}

#[test]
fn polyline_visits_overlap_once_and_follows_bends_and_ramps() -> io::Result<()> {
    let mut t = Terrain::sample([12, 12], 100, |_| 0, |_| Surface::Grass)?;
    let p = [[-4., -4.], [-4., 4.], [4., 4.]];
    t.stroke_path(&p, 1.25, Brush::Raise(100), false, 1.)?;
    assert_eq!(t.elevation(p[1]), 1.);
    assert_eq!(t.elevation([0., 0.]), 0.);
    t.stroke_path(&[p[0], p[0]], 0.5, Brush::Raise(100), false, 0.)?;
    t.stroke_path(&p, 1., Brush::Ramp, false, 0.)?;
    assert_eq!(t.elevation(p[1]), 1.5);
    t.stroke_path(&p, 1., Brush::Terrace(100), false, 0.)?;
    assert_eq!(t.elevation(p[1]), 2.);
    let before = t.clone();
    assert!(
        t.stroke_path(&p, 1., Brush::Raise(1), false, f64::NAN)
            .is_err()
    );
    assert_eq!(t, before);
    let mut noise = Terrain::sample([12, 12], 100, |_| 0, |_| Surface::Grass)?;
    noise.stroke_path(
        &p,
        2.,
        Brush::Noise {
            amplitude: 75,
            seed: 37,
        },
        true,
        0.2,
    )?;
    assert!(noise.symmetric());
    Ok(())
}

#[test]
fn terrain_masks_composite_erase_and_preserve_base_surface() -> io::Result<()> {
    let mut t = Terrain::sample([4, 4], 100, |_| 0, |_| Surface::Grass)?;
    let colors = |s| match s {
        Surface::Earth => [1., 0., 0.],
        Surface::Rock => [0., 0., 1.],
        _ => [0., 1., 0.],
    };
    let path = [[0.5, 0.5]; 2];
    for material in [Surface::Earth, Surface::Rock] {
        let index = t.new_layer(material)?;
        t.stroke_path(&path, 0.9, Brush::Layer { index, amount: 255 }, false, 1.)?;
    }
    assert_eq!(t.paint_color(10, colors), Some([0., 0., 1.]));
    assert_eq!(t.surface(path[0]), Surface::Grass);
    t.layer_mut(1)?.opacity = 128;
    assert!((t.paint_color(10, colors).unwrap()[0] - 0.498).abs() < 0.01);
    t.reorder_layer(0, 1)?;
    assert_eq!(t.paint_color(10, colors), Some([1., 0., 0.]));
    t.layer_mut(1)?.locked = true;
    let before = t.clone();
    assert!(
        t.stroke_path(
            &path,
            0.9,
            Brush::Layer {
                index: 1,
                amount: -255
            },
            false,
            1.
        )
        .is_err()
    );
    assert_eq!(t, before);
    t.layer_mut(1)?.locked = false;
    t.stroke_path(
        &path,
        0.9,
        Brush::Layer {
            index: 1,
            amount: -255,
        },
        false,
        1.,
    )?;
    assert_eq!(t.layers()[1].painted_cells(), 0);
    assert_eq!(t, serde_json::from_slice(&serde_json::to_vec(&t)?)?);
    Ok(())
}

#[test]
fn editing_terrain_from_two_seats_preserves_independent_changes() -> io::Result<()> {
    use crate::{
        authoring::{DetailBudget, StreamQuality},
        map::{EditChoice, WorldMap},
    };
    let mut base = WorldMap::new([8, 8], [32, 32])?;
    let mut t = Terrain::sample([8, 8], 100, |_| 0, |_| Surface::Grass)?;
    t.new_layer(Surface::Road)?;
    base.scene.terrain = Some(t);
    let mut local = base.clone();
    let mut remote = base.clone();
    local.scene.stream_quality = StreamQuality::High;
    remote.scene.detail_budget = DetailBudget::Small;
    let a = local.scene.terrain.as_mut().unwrap();
    a.0.heights[0] = 42;
    a.0.paint[0].mask[3] = 77;
    let b = remote.scene.terrain.as_mut().unwrap();
    b.0.heights[1] = 99;
    b.0.paint[0].mask[10] = 9;
    b.0.surfaces[1] = Surface::Road;
    let registry = xrack_ecs::Registry::default();
    let both = base.merge_edits(&local, &remote, &registry)?;
    let merged = both.scene.terrain.as_ref().unwrap();
    assert_eq!(both.scene.stream_quality, StreamQuality::High);
    assert_eq!(both.scene.detail_budget, DetailBudget::Small);
    assert_eq!(&merged.0.heights[..2], &[42, 99]);
    assert_eq!(merged.0.paint[0].mask[3], 77);
    assert_eq!(merged.0.paint[0].mask[10], 9);
    assert_eq!(merged.0.surfaces[1], Surface::Road);
    remote.scene.terrain.as_mut().unwrap().0.heights[0] = 65;
    assert!(base.merge_edits(&local, &remote, &registry).is_err());
    let chosen = base.merge_resolving(&local, &remote, &registry, |row| {
        assert!(row.path.contains("Height"));
        Ok(EditChoice::Remote)
    })?;
    assert_eq!(
        &chosen.scene.terrain.as_ref().unwrap().0.heights[..2],
        &[65, 99]
    );
    Ok(())
}

/// Store a checked height grid alongside partition data for both GPU and physics consumers.
#[cfg(not(target_arch = "wasm32"))]
impl Terrain {
    pub fn publish(
        &self,
        cache: &crate::content::Cache,
        edit: &mut crate::content::Edit,
        asset: u32,
    ) -> io::Result<()> {
        let blob = cache.store(&serde_json::to_vec(self)?)?;
        edit.bind(asset, Some(blob))
    }
    pub fn load(snapshot: &crate::content::Snapshot, asset: u32) -> io::Result<Self> {
        let blob = snapshot
            .asset(asset)
            .ok_or_else(|| invalid("Missing terrain asset"))?;
        serde_json::from_slice(&snapshot.cache().read(blob)?).map_err(io::Error::other)
    }
}

#[test]
fn rigid_terrain_checks_every_border_sample_and_preserves_triangles() -> io::Result<()> {
    let tile = |base: f64| {
        Terrain::sample(
            [8, 8],
            100,
            |[x, z]| ((base + x) * 100. + z * 20.) as i16,
            |_| Surface::Grass,
        )
    };
    let first = tile(0.)?;
    let right = tile(8.)?;
    assert!(first.joins(&right, [1, 0]));
    assert!(right.joins(&first, [-1, 0]));
    assert!(!first.joins(&tile(9.)?, [1, 0]));
    assert!(!first.joins(&right, [0, 0]));
    assert_eq!(first.extent(), [8., 8.]);
    let mesh = first.rigid_mesh()?;
    assert_eq!(mesh.vertices().len(), 8 * 8 * 6);
    for v in mesh.vertices() {
        let [x, y, z] = v.position.map(f64::from);
        assert!((first.elevation([x, z]) - y).abs() < 1e-5);
    }
    first.collision_shape(first.extent())?;
    Ok(())
}

#[test]
fn road_grade_uses_arc_length_and_rejects_steep_or_outside_strokes_atomically() -> io::Result<()> {
    let mut terrain = Terrain::sample(
        [20, 20],
        100,
        |[x, z]| {
            if z >= 4. {
                120
            } else if x == 0. {
                350
            } else {
                0
            }
        },
        |_| Surface::Grass,
    )?;
    let path = [[-4., -4.], [4., -4.], [4., 4.]];
    let before = terrain.clone();
    assert!(
        terrain
            .stroke_path(&path, 2., Brush::GradeRoad { max_percent: 5 }, false, 0.5)
            .is_err()
    );
    assert_eq!(terrain, before);
    assert!(
        terrain
            .stroke_path(
                &[[-11., 0.], [1., 0.]],
                2.,
                Brush::GradeRoad { max_percent: 100 },
                false,
                0.5
            )
            .is_err()
    );
    assert_eq!(terrain, before);
    terrain.stroke_path(&path, 2., Brush::GradeRoad { max_percent: 10 }, false, 0.5)?;
    assert!((terrain.elevation([0., -4.]) - 0.3).abs() < 1e-6);
    assert!((terrain.elevation([4., -4.]) - 0.6).abs() < 1e-6);
    assert_eq!(terrain.surface([1., -4.]), Surface::Road);
    assert_eq!(terrain.surface([0., 0.]), Surface::Grass);
    assert_eq!(terrain.elevation([0., 0.]), 3.5);
    Ok(())
}

#[test]
fn tile_gestures_preserve_masks_and_validate_before_writing() -> io::Result<()> {
    let mut t = Terrain::sample([7, 4], 40, |_| 21, |_| Surface::Grass)?;
    t.new_layer(Surface::Earth)?;
    let original = t.clone();
    assert!(
        t.paint_tiles(&[[0, 0], [6, 2], [7, 3]], Surface::Rock, TileBrush::Stroke)
            .is_err()
    );
    assert_eq!(t, original);
    assert_eq!(
        t.paint_tiles(&[[3, 0], [3, 3]], Surface::Water, TileBrush::Stroke)?,
        4
    );
    assert_eq!(
        t.paint_tiles(&[[0, 0]], Surface::Rock, TileBrush::Flood)?,
        12
    );
    assert_eq!(
        t.paint_tiles(&[[3, 2], [2, 1]], Surface::Bridge, TileBrush::Rectangle)?,
        4
    );
    assert!(t.surfaces()[10].passable() && !t.surfaces()[3].passable());
    assert_eq!(t.surfaces()[6], Surface::Grass);
    assert_eq!(t.layers(), original.layers());
    assert_eq!(t.heights(), original.heights());
    Ok(())
}
