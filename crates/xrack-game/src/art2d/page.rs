//! Baked 2D light pages, evaluated only inside their authored world bounds.
use super::*;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(PartialEq)]
pub struct LightSection {
    pub file: String,
    pub bounds: [Point; 2],
    pub source: u64,
}
fn area_ok([a, b]: [Point; 2]) -> bool {
    valid(a) && valid(b) && a[0] < b[0] && a[1] < b[1]
}
fn overlap(a: [Point; 2], b: [Point; 2]) -> bool {
    (0..2).all(|k| a[0][k] < b[1][k] && b[0][k] < a[1][k])
}
impl LightSection {
    pub fn validate(&self) -> Result<()> {
        require(
            area_ok(self.bounds)
                && self
                    .file
                    .strip_suffix(".xrlight")
                    .is_some_and(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit())),
            "Invalid light section",
        )
    }
}
impl WorldIndex {
    /// Include the local tiles and all possible shadow casters between
    /// receivers and influencing lights, including emitters outside the view.
    pub fn section_key(&self, bounds: [Point; 2]) -> Result<u64> {
        require(area_ok(bounds), "Empty light section")?;
        let center = mul(add(bounds[0], bounds[1]), 0.5);
        let mut local = self.clone();
        local.irradiance.clear();
        local.light_map = None;
        local.lights.lamps.retain(|l| {
            let r = l.radius + l.softness;
            matches!(l.shape, LampShape::Sun { .. })
                || overlap([sub(l.position, [r; 2]), add(l.position, [r; 2])], bounds)
        });
        let reach = local
            .lights
            .lamps
            .iter()
            .map(|l| l.radius + l.softness)
            .fold(0., f32::max);
        let expanded = [sub(bounds[0], [reach; 2]), add(bounds[1], [reach; 2])];
        let mut cells = BTreeMap::new();
        for l in &self.layers {
            let d = l.translation(center);
            let [lo, hi] = self.layout.window(expanded.map(|p| sub(p, d)))?;
            cells.insert(l.key, (lo, hi, d));
        }
        local.chunks.retain(|(r, _)| {
            cells.get(&r.layer).is_some_and(|(lo, hi, _)| {
                let p = r.cell(0);
                (0..2).all(|k| p[k] < hi[k] && p[k] + CHUNK > lo[k])
            })
        });
        local.strips.retain(|s| {
            cells
                .get(&s.layer)
                .is_some_and(|v| s.visible(expanded, v.2))
        });
        local.landmarks.retain(|m| {
            let Some((_, _, offset)) = cells.get(&m.layer) else {
                return false;
            };
            if !m.visible {
                return false;
            }
            let mut extent = [[f32::INFINITY; 2], [f32::NEG_INFINITY; 2]];
            for p in m.vertices(*offset, &self.palette) {
                for (i, v) in p.into_iter().enumerate() {
                    extent[0][i] = extent[0][i].min(v);
                    extent[1][i] = extent[1][i].max(v);
                }
            }
            overlap(extent, expanded)
        });
        let mut id = local.light_key()?;
        for v in bounds.into_iter().flatten() {
            id = (id ^ u64::from(v.to_bits())).wrapping_mul(0x100000001b3);
        }
        Ok(id)
    }
    pub fn validate_page(&self, section: &LightSection, bytes: &[u8]) -> Result<LightMap> {
        section.validate()?;
        require(
            section.source == self.section_key(section.bounds)?
                && crate::asset_id::matches(&section.file, bytes),
            "Stale or damaged irradiance region",
        )?;
        let page = LightMap::decode(bytes, section.source)?;
        require(
            page.bounds == section.bounds,
            "Light section outside expected area",
        )?;
        Ok(page)
    }
    pub fn retain_current_pages(&mut self) -> Result<()> {
        let mut pending = Vec::new();
        for page in &self.irradiance {
            if self.section_key(page.bounds)? == page.source {
                pending.push(page.clone());
            }
        }
        self.irradiance = pending;
        Ok(())
    }
    pub fn page(&self, map: &LightMap) -> Result<(LightSection, Vec<u8>)> {
        let source = self.section_key(map.bounds)?;
        let bytes = map.encode(source)?;
        Ok((
            LightSection {
                file: format!("{}.xrlight", crate::asset_id::digest(&bytes)),
                bounds: map.bounds,
                source,
            },
            bytes,
        ))
    }
    /// Only overlapping pages are requested. A later local bake wins in
    /// overlaps and a full-level bake can supply uncovered cells.
    pub fn visible_light(
        &self,
        bounds: [Point; 2],
        size: [u32; 2],
        mut get: impl FnMut(&str) -> Result<Vec<u8>>,
    ) -> Result<Option<LightMap>> {
        let base = self.load_light_map(&mut get)?;
        self.compose_light(bounds, size, base, get)
    }

    /// Composite a resident base with locally published pages. Authoring and
    /// streaming use identical sampling and overlap rules.
    pub fn compose_light(
        &self,
        bounds: [Point; 2],
        size: [u32; 2],
        base: Option<LightMap>,
        get: impl FnMut(&str) -> Result<Vec<u8>>,
    ) -> Result<Option<LightMap>> {
        self.compose_repaired(bounds, size, base, get, |_| Ok(()))
    }
    pub fn compose_repaired(
        &self,
        bounds: [Point; 2],
        size: [u32; 2],
        mut base: Option<LightMap>,
        mut get: impl FnMut(&str) -> Result<Vec<u8>>,
        mut patch: impl FnMut(&mut LightMap) -> Result<()>,
    ) -> Result<Option<LightMap>> {
        if let Some(page) = &mut base {
            page.validate()?;
            patch(page)?;
        }
        if self.irradiance.is_empty() {
            return Ok(base);
        }
        require(
            area_ok(bounds) && size.iter().all(|n| (1..=1024).contains(n)),
            "Invalid illumination window",
        )?;
        let n = (size[0] * size[1]) as usize;
        let mut out = LightMap {
            size,
            bounds,
            direct: vec![[0.; 3]; n],
            indirect: vec![[0.; 3]; n],
            distance: vec![0.; n],
            ao: vec![1.; n],
        };
        let mut used = false;
        let mut overlay = |page: &LightMap| {
            for y in 0..size[1] {
                for x in 0..size[0] {
                    let p = std::array::from_fn(|i| {
                        bounds[0][i]
                            + ([x, y][i] as f32 + 0.5) * (bounds[1][i] - bounds[0][i])
                                / size[i] as f32
                    });
                    if let Some([r, g, b, ao]) = page.bilinear(p) {
                        let i = (y * size[0] + x) as usize;
                        out.indirect[i] = [r, g, b];
                        out.ao[i] = ao;
                        let nearest = page.cell_at(p);
                        out.direct[i] = page.direct[nearest];
                        out.distance[i] = page.distance[nearest];
                        used = true;
                    }
                }
            }
        };
        if let Some(base) = base {
            overlay(&base);
        }
        for page in self.irradiance.iter().filter(|s| overlap(bounds, s.bounds)) {
            let mut restored = self.validate_page(page, &get(&page.file)?)?;
            patch(&mut restored)?;
            overlay(&restored);
        }
        Ok(used.then_some(out))
    }
}
impl LightMap {
    fn coordinate(&self, p: Point) -> Point {
        std::array::from_fn(|i| {
            (p[i] - self.bounds[0][i]) / (self.bounds[1][i] - self.bounds[0][i])
                * self.size[i] as f32
        })
    }
    fn cell_at(&self, p: Point) -> usize {
        let [x, y] = self.coordinate(p);
        ((y as u32).min(self.size[1] - 1) * self.size[0] + (x as u32).min(self.size[0] - 1))
            as usize
    }
    pub fn bilinear(&self, p: Point) -> Option<[f32; 4]> {
        if self.size.contains(&0)
            || !valid(p)
            || (0..2).any(|i| p[i] < self.bounds[0][i] || p[i] >= self.bounds[1][i])
        {
            return None;
        }
        let [x, y] = self.coordinate(p).map(|t| t - 0.5);
        let (u, v) = (x.floor(), y.floor());
        let mut result = [0.; 4];
        for (a, wx) in [(u, 1. + u - x), (u + 1., x - u)] {
            for (b, wy) in [(v, 1. + v - y), (v + 1., y - v)] {
                let i = ((b as u32).min(self.size[1] - 1) * self.size[0]
                    + (a as u32).min(self.size[0] - 1)) as usize;
                for (s, c) in result
                    .iter_mut()
                    .zip(self.indirect.get(i)?.iter().chain([self.ao.get(i)?]))
                {
                    *s += *c * wx * wy;
                }
            }
        }
        result[3] = result[3].clamp(0., 1.);
        Some(result)
    }
}

/// Irradiance can be invalidated in just the affected texels. Direct
/// lighting and the new silhouette continue to use the live shadow edges.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct LightDamage {
    pub layer: i32,
    pub bounds: [Point; 2],
    pub cast: u32,
}
impl WorldIndex {
    /// Rebuild the affected part at the original page's sampling pitch.
    /// Keep a transport halo around the changed samples for light bounces.
    pub fn repair_bake(
        &self,
        map: &mut LightMap,
        camera: Point,
        visible: [Point; 2],
        changes: &[LightDamage],
        mut sample: impl FnMut([Point; 2], [u32; 2]) -> Result<LightMap>,
    ) -> Result<()> {
        if changes.is_empty() || !overlap(map.bounds, visible) {
            return Ok(());
        }
        map.validate()?;
        let [w, h] = map.size;
        let step = [
            (map.bounds[1][0] - map.bounds[0][0]) / w as f32,
            (map.bounds[1][1] - map.bounds[0][1]) / h as f32,
        ];
        let pixel = step[0].max(step[1]);
        let corner = |x: u32, y: u32| add(map.bounds[0], [x as f32 * step[0], y as f32 * step[1]]);
        let mut start = [w, h];
        let mut end = [0u32; 2];
        let mut mask = vec![0f32; (w * h) as usize];
        for change in changes {
            let Some(layer) = self
                .layers
                .iter()
                .find(|l| l.key == change.layer && l.visible)
            else {
                continue;
            };
            let offset = layer.translation(camera);
            let [a, b] = change.bounds.map(|p| add(offset, p));
            let center = mul(add(a, b), 0.5);
            let radius = 0.5 * len(sub(b, a));
            let lamps = self
                .lights
                .lamps
                .iter()
                .filter(|l| {
                    l.shadows
                        && l.mask & change.cast != 0
                        && (matches!(l.shape, LampShape::Sun { .. })
                            || len(sub(l.position, center)) <= l.radius + l.softness + radius)
                })
                .collect::<Vec<_>>();
            let reach = radius
                + lamps
                    .iter()
                    .map(|l| l.radius + l.softness)
                    .fold(0f32, f32::max)
                + pixel * 7.;
            let bound = [sub(center, [reach; 2]), add(center, [reach; 2])];
            if !overlap(bound, map.bounds) || !overlap(bound, visible) {
                continue;
            }
            let uv = bound.map(|p| map.coordinate(p));
            for y in (uv[0][1].floor().max(0.) as u32)..(uv[1][1].ceil() as u32).min(h) {
                for x in (uv[0][0].floor().max(0.) as u32)..(uv[1][0].ceil() as u32).min(w) {
                    let p = add(corner(x, y), mul(step, 0.5));
                    if (0..2).any(|i| p[i] < visible[0][i] - pixel || p[i] > visible[1][i] + pixel)
                    {
                        continue;
                    }
                    let mut distance = len(sub(center, p)) - radius;
                    // Trace the same receiver-to-light segments as the live
                    // shadow pass. A lamp on the other side of the room does
                    // not invalidate its entire bounding rectangle.
                    for light in &lamps {
                        let ray = match light.shape {
                            LampShape::Sun { direction } => {
                                mul(norm([direction[0], direction[1]]), light.radius)
                            }
                            _ => sub(light.position, p),
                        };
                        let length = len(ray);
                        if length > light.radius + pixel * 2. {
                            continue;
                        }
                        let t = (dot(sub(center, p), ray) / dot(ray, ray).max(1e-8)).clamp(0., 1.);
                        let penumbra =
                            len(sub(center, add(p, mul(ray, t)))) - radius - light.softness * t;
                        distance = distance.min(penumbra.max(length - light.radius));
                    }
                    let weight = (1. - distance.max(0.) / (pixel * 5.)).clamp(0., 1.);
                    if weight <= 0. {
                        continue;
                    }
                    let i = (y * w + x) as usize;
                    mask[i] = mask[i].max(weight * weight * (3. - 2. * weight));
                    start = [start[0].min(x), start[1].min(y)];
                    end = [end[0].max(x + 1), end[1].max(y + 1)];
                }
            }
        }
        if start[0] >= end[0] {
            return Ok(());
        }
        let lo = start.map(|v| v.saturating_sub(6));
        let hi = [(end[0] + 6).min(w), (end[1] + 6).min(h)];
        let size = [hi[0] - lo[0], hi[1] - lo[1]];
        let bounds = [corner(lo[0], lo[1]), corner(hi[0], hi[1])];
        let next = sample(bounds, size)?;
        next.validate()?;
        require(
            next.size == size && next.bounds == bounds,
            "Incorrect replacement light patch",
        )?;
        for y in start[1]..end[1] {
            for x in start[0]..end[0] {
                let i = (y * w + x) as usize;
                if mask[i] == 0. {
                    continue;
                }
                let j = ((y - lo[1]) * size[0] + x - lo[0]) as usize;
                let mix = |a: f32, b: f32| a + (b - a) * mask[i];
                for k in 0..3 {
                    map.direct[i][k] = mix(map.direct[i][k], next.direct[j][k]);
                    map.indirect[i][k] = mix(map.indirect[i][k], next.indirect[j][k]);
                }
                map.ao[i] = mix(map.ao[i], next.ao[j]);
                map.distance[i] = mix(map.distance[i], next.distance[j]);
            }
        }
        Ok(())
    }
}
