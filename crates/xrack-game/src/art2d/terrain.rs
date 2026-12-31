//! Authored spline terrain sharing tile assets, static edge queries and
//! lighting. UV seams are split at every repeat before applying atlas rotation.
use super::*;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Strip {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decorations: Vec<Decoration>,
    pub layer: i32,
    pub path: Path,
    pub border: u32,
    pub fill: Option<u32>,
    pub tolerance: f32,
    pub repeat: f32,
    pub solid: bool,
    pub occludes: bool,
}
impl Strip {
    pub fn validate(&self, palette: &BTreeMap<u32, TileInfo>) -> Result<()> {
        require(
            palette.contains_key(&self.border)
                && self
                    .fill
                    .is_none_or(|id| self.path.closed && palette.contains_key(&id)),
            "Choose a border and an optional closed-path fill from the tile palette",
        )?;
        let stroke = self.path.stroke(self.tolerance, self.repeat)?;
        self.details(&stroke, palette)?;
        require(
            stroke.length / self.repeat < 32768.,
            "Too many terrain UV repeats",
        )?;
        if self.solid || self.occludes {
            for path in &stroke.boundaries {
                path.validate()?;
            }
        }
        if self.fill.is_some() {
            self.path.fill(self.tolerance)?;
        }
        Ok(())
    }
    pub fn contours(&self) -> Result<Vec<Contour>> {
        let stroke = self.path.stroke(self.tolerance, self.repeat)?;
        if self.fill.is_some() && self.path.closed {
            // A filled perimeter has one boundary. Select by area, independent
            // of the direction in which the path was sketched.
            let outer = stroke
                .boundaries
                .into_iter()
                .max_by(|a, b| a.signed_area().abs().total_cmp(&b.signed_area().abs()));
            return Ok(outer.into_iter().collect());
        }
        Ok(stroke.boundaries)
    }
    pub fn visible(&self, bounds: [Point; 2], offset: Point) -> bool {
        let mut lo = [f32::INFINITY; 2];
        let mut hi = [f32::NEG_INFINITY; 2];
        for key in &self.path.keys {
            for p in [key.at, add(key.at, key.incoming), add(key.at, key.outgoing)] {
                for axis in 0..2 {
                    lo[axis] = lo[axis].min(p[axis] + offset[axis] - 2. * key.width);
                    hi[axis] = hi[axis].max(p[axis] + offset[axis] + 2. * key.width);
                }
            }
        }
        (0..2).all(|axis| hi[axis] >= bounds[0][axis] && lo[axis] <= bounds[1][axis])
    }
    /// The first element identifies the palette tile, including decoration variants.
    pub fn tile_meshes(
        &self,
        atlas: &Atlas,
        tiles: &BTreeMap<u32, TileInfo>,
        time_ms: u64,
    ) -> Result<Vec<(u32, Mesh)>> {
        let frame = |id: u32| -> Result<(&Frame, [u32; 2])> {
            let key = tiles
                .get(&id)
                .ok_or("Unknown terrain tile")?
                .sample(time_ms);
            let f = atlas
                .frames
                .get(key)
                .ok_or("Terrain sprite missing from atlas")?;
            Ok((
                f,
                atlas
                    .pages
                    .get(f.page as usize)
                    .ok_or("Invalid terrain page")?
                    .pixels
                    .size(),
            ))
        };
        let mut out = Vec::new();
        if let Some(id) = self.fill {
            let mut mesh = self.path.fill(self.tolerance)?;
            let (f, size) = frame(id)?;
            for p in &mut mesh.uv {
                *p = uv(f, size, *p);
            }
            out.push((id, mesh));
        }
        let (f, size) = frame(self.border)?;
        out.push((
            self.border,
            self.path
                .stroke(self.tolerance, self.repeat)?
                .packed(f, size)?,
        ));
        for (id, placement) in
            self.details(&self.path.stroke(self.tolerance, self.repeat)?, tiles)?
        {
            let (f, size) = frame(id)?;
            let mut mesh = f.mesh(size);
            for point in &mut mesh.points {
                *point = placement.map(*point);
            }
            out.push((id, mesh));
        }
        Ok(out)
    }
}
fn uv(frame: &Frame, page: [u32; 2], value: Point) -> Point {
    let [w, h] = frame.source_size();
    let local =
        std::array::from_fn(|i| frame.trim[i] as f32 + 0.5 + value[i] * ([w, h][i] - 1) as f32);
    frame.uv(local, page)
}
impl Stroke {
    pub fn packed(&self, frame: &Frame, page: [u32; 2]) -> Result<Mesh> {
        self.mesh.validate()?;
        require(
            !page.contains(&0)
                && !frame.source_size().contains(&0)
                && self.mesh.points.len().is_multiple_of(2),
            "Invalid stroke or sprite",
        )?;
        let mut result = Mesh::default();
        for i in (2..self.mesh.points.len()).step_by(2) {
            let start = self.mesh.uv[i - 2][0];
            let end = self.mesh.uv[i][0];
            require(
                end >= start && start >= 0. && end <= 32768.,
                "Invalid strip coordinates or too many repeats",
            )?;
            let mut at = start;
            while at < end {
                require(
                    result.points.len() <= 262140,
                    "Strip exceeds the vertex budget",
                )?;
                let interval = at.floor();
                let next = end.min(interval + 1.);
                let base = result.points.len() as u32;
                for u in [at, next] {
                    let weight = (u - start) / (end - start);
                    for lane in 0..2 {
                        let a = self.mesh.points[i - 2 + lane];
                        let b = self.mesh.points[i + lane];
                        result.points.push(lerp(a, b, weight));
                        result.uv.push(uv(frame, page, [u - interval, lane as f32]));
                    }
                }
                result
                    .indices
                    .extend([base, base + 1, base + 2, base + 2, base + 1, base + 3]);
                at = next;
            }
        }
        result.validate()?;
        Ok(result)
    }
}

impl WorldIndex {
    /// Dynamic tile seams and authored strips in the active layer.
    pub fn boundary(
        &self,
        map: &WorldMap,
        layer: &MapLayer,
        bounds: [Point; 2],
        shadows: bool,
    ) -> Result<Boundary> {
        self.boundary_at(map, layer, bounds, shadows, 0)
    }
    pub fn boundary_at(
        &self,
        map: &WorldMap,
        layer: &MapLayer,
        bounds: [Point; 2],
        shadows: bool,
        ms: u64,
    ) -> Result<Boundary> {
        let camera = mul(add(bounds[0], bounds[1]), 0.5);
        self.layer_boundary(
            map,
            layer,
            layer.translation(camera),
            &[bounds],
            shadows,
            ms,
        )
    }

    /// Construct only the collision geometry in the active simulation
    /// areas. Do not connect distant actors with an enclosing rectangle.
    pub(crate) fn collision_areas(
        &self,
        map: &WorldMap,
        camera: Point,
        areas: &[[Point; 2]],
        ms: u64,
    ) -> Result<Boundary> {
        let mut walls = Vec::new();
        if !areas.is_empty() {
            for layer in self.layers.iter().filter(|layer| layer.visible) {
                let field =
                    self.layer_boundary(map, layer, layer.translation(camera), areas, false, ms)?;
                walls.extend(field.edges().iter().map(|e| (e.a, e.b)));
            }
        }
        Boundary::new(walls)
    }

    fn layer_boundary(
        &self,
        map: &WorldMap,
        layer: &MapLayer,
        delta: Point,
        areas: &[[Point; 2]],
        shadows: bool,
        ms: u64,
    ) -> Result<Boundary> {
        let windows = areas
            .iter()
            .map(|r| map.coverage(r.map(|v| sub(v, delta))))
            .collect::<Result<Vec<_>>>()?;
        let mut segments = map.segments_over(layer.key, &windows, shadows, ms)?;
        for path in self.strips.iter().filter(|p| {
            p.layer == layer.key && areas.iter().any(|bounds| p.visible(*bounds, delta))
        }) {
            if if shadows { path.occludes } else { path.solid } {
                for contour in path.contours()? {
                    segments.extend(contour.edges());
                }
            }
        }
        let field = if shadows { "occludes" } else { "solid" };
        for m in self
            .landmarks
            .iter()
            .filter(|o| o.layer == layer.key && o.visible)
        {
            let default = match m.shape {
                ObjectShape::Tile(t) => self
                    .palette
                    .get(&t.id)
                    .is_some_and(|v| if shadows { v.occludes } else { v.solid }),
                _ => false,
            };
            if m.properties
                .get(field)
                .and_then(|v| v.as_bool())
                .unwrap_or(default)
            {
                segments.extend(m.segments([0.; 2], &self.palette));
            }
        }
        Boundary::new(
            segments
                .into_iter()
                .map(|(a, b)| (add(a, delta), add(b, delta))),
        )
    }
}

/// A regular band follows arc length. A corner band triggers at bends
/// exceeding a turn angle in radians, including the seam of a closed loop.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Decoration {
    pub tile: u32,
    pub spacing: f32,
    pub offset: f32,
    pub scale: f32,
    pub corner: Option<f32>,
    pub jitter: f32,
    pub seed: u32,
}
impl Decoration {
    pub fn along(tile: u32, spacing: f32) -> Self {
        Self {
            tile,
            spacing,
            offset: 0.,
            scale: 1.,
            corner: None,
            jitter: 0.,
            seed: 1,
        }
    }
}
impl Strip {
    /// Sample by normalized arc length. Velocity and position share the
    /// same flattened path that produces the rendered strip.
    pub fn sample_path(&self, u: f32) -> Result<(Point, Point)> {
        require((0.0..=1.).contains(&u), "Path progress must be normalized")?;
        let points = self.path.flatten(self.tolerance)?;
        let length: f32 = points.windows(2).map(|p| len(sub(p[1].0, p[0].0))).sum();
        let mut remaining = u * length;
        let mut last = None;
        for pair in points.windows(2) {
            let dir = sub(pair[1].0, pair[0].0);
            let distance = len(dir);
            if distance < 1e-6 {
                continue;
            }
            let axis = mul(dir, 1. / distance);
            if remaining <= distance {
                return Ok((add(pair[0].0, mul(axis, remaining)), axis));
            }
            remaining -= distance;
            last = Some((pair[1].0, axis));
        }
        last.ok_or_else(|| "Empty motion path".into())
    }
    pub fn details(
        &self,
        stroke: &Stroke,
        tiles: &BTreeMap<u32, TileInfo>,
    ) -> Result<Vec<(u32, Transform)>> {
        if self.decorations.is_empty() {
            return Ok(vec![]);
        }
        require(
            self.decorations.len() <= 32,
            "Too many spline decoration rules",
        )?;
        let spine = self.path.flatten(self.tolerance)?;
        let mut all = vec![];
        for d in &self.decorations {
            require(
                tiles.contains_key(&d.tile)
                    && (0.01..=1e6).contains(&d.spacing)
                    && (0.0..=0.48).contains(&d.jitter)
                    && (0.001..=256.).contains(&d.scale)
                    && d.offset.abs() <= 1e6
                    && d.corner
                        .is_none_or(|v| (0.0..=std::f32::consts::PI).contains(&v)),
                "Invalid path decoration",
            )?;
            let mut place = |p: Point, t: Point| -> Result<()> {
                require(all.len() < 8192, "Too many decorations on one path")?;
                let u = norm(t);
                let at = add(p, mul([-u[1], u[0]], d.offset));
                all.push((d.tile, Transform::trs(at, t[1].atan2(t[0]), [d.scale; 2])));
                Ok(())
            };
            if let Some(min) = d.corner {
                let n = spine.len() - usize::from(self.path.closed);
                for i in 0..n {
                    if !self.path.closed && (i == 0 || i + 1 == n) {
                        continue;
                    }
                    let p = spine[i].0;
                    let a = norm(sub(p, spine[(i + n - 1) % n].0));
                    let b = norm(sub(spine[(i + 1) % n].0, p));
                    if cross(a, b).atan2(dot(a, b)).abs() >= min {
                        place(p, add(a, b))?;
                    }
                }
            } else {
                require(
                    stroke.length / d.spacing <= 8192.,
                    "Decoration spacing too small",
                )?;
                let mut at = 0.;
                let mut k = 0usize;
                let mut seed = d.seed;
                for n in 0..(stroke.length / d.spacing).ceil() as usize {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let sample = (n as f32 + 0.5 + ((seed >> 8) as f32 / 8388608. - 1.) * d.jitter)
                        * d.spacing;
                    if sample >= stroke.length {
                        break;
                    }
                    while k + 1 < spine.len() {
                        let a = spine[k].0;
                        let b = spine[k + 1].0;
                        let span = len(sub(b, a));
                        if span > 0. && at + span >= sample {
                            place(lerp(a, b, (sample - at) / span), sub(b, a))?;
                            break;
                        }
                        k += 1;
                        at += span;
                    }
                }
            }
        }
        Ok(all)
    }
}
