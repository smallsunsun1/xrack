//! Authored objects remain separate from tile occupancy. Paths and trigger
//! polygons use the same local coordinate frame as drawing and hit tests.
use super::*;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum ObjectShape {
    Rectangle,
    Ellipse,
    Point,
    Polygon(Vec<Point>),
    Polyline(Vec<Point>),
    Text(BTreeMap<String, serde_json::Value>),
    Tile(Tile),
}

impl Landmark {
    pub(super) fn validate(&self, layout: Layout, palette: &BTreeMap<u32, TileInfo>) -> Result<()> {
        require(
            self.id > 0
                && valid(self.at)
                && valid(self.size)
                && self.size.iter().all(|v| *v >= 0.)
                && self.angle.is_finite()
                && self.projection.valid()
                && self.projection.inverse().is_some(),
            "Invalid map object coordinates",
        )?;
        match &self.shape {
            ObjectShape::Tile(t) => {
                require(
                    palette.contains_key(&t.id)
                        && t.damage == 0
                        && if layout.hex() {
                            t.transform & 4 == 0 && t.transform >> 3 < 6
                        } else {
                            t.transform < 8
                        },
                    "Invalid tile object",
                )?;
            }
            ObjectShape::Polygon(p) => require(
                (3..=65536).contains(&p.len()) && p.iter().copied().all(valid),
                "Invalid polygon object",
            )?,
            ObjectShape::Polyline(p) => require(
                (2..=65536).contains(&p.len()) && p.iter().copied().all(valid),
                "Invalid polyline object",
            )?,
            ObjectShape::Text(t) => require(
                t.get("text").is_some_and(|s| s.is_string()),
                "Text marker is missing its text",
            )?,
            _ => {}
        }
        Ok(())
    }
    pub fn transform(&self, offset: Point) -> Transform {
        self.projection
            .then(Transform::trs(add(self.at, offset), self.angle, [1.; 2]))
    }
    pub fn tile_placement(&self, info: &TileInfo, offset: Point) -> (Point, Transform) {
        let mut extent = self.size;
        let original = info.extent.unwrap_or(extent);
        for (i, x) in extent.iter_mut().enumerate() {
            if *x <= 0. {
                *x = original[i];
            }
        }
        let anchor = info.alignment.unwrap_or([0., 1.]);
        let center = std::array::from_fn(|i| (0.5 - anchor[i]) * extent[i]);
        (
            extent,
            Transform::trs(center, 0., [1.; 2]).then(self.transform(offset)),
        )
    }
    /// Vertices follow the imported winding and do not repeat the first point.
    pub fn vertices(&self, offset: Point, palette: &BTreeMap<u32, TileInfo>) -> Vec<Point> {
        let mut tr = self.transform(offset);
        let [w, h] = self.size;
        let corners = |w: f32, h: f32| vec![[0., 0.], [w, 0.], [w, h], [0., h]];
        let points = match &self.shape {
            ObjectShape::Point => vec![[0.; 2]],
            ObjectShape::Rectangle | ObjectShape::Text(_) => corners(w, h),
            ObjectShape::Ellipse => (0..48)
                .map(|i| {
                    let (s, c) = (i as f32 * std::f32::consts::TAU / 48.).sin_cos();
                    [(1. + c) * w * 0.5, (1. + s) * h * 0.5]
                })
                .collect(),
            ObjectShape::Polygon(v) | ObjectShape::Polyline(v) => v.clone(),
            ObjectShape::Tile(t) => {
                let Some(info) = palette.get(&t.id) else {
                    return vec![];
                };
                let (size, m) = self.tile_placement(info, offset);
                tr = m;
                corners(1., 1.)
                    .into_iter()
                    .map(|p| t.offset(sub(p, [0.5; 2]), size))
                    .collect()
            }
        };
        points.into_iter().map(|p| tr.map(p)).collect()
    }
    pub fn closed(&self) -> bool {
        !matches!(self.shape, ObjectShape::Point | ObjectShape::Polyline(_))
    }
    pub fn segments(
        &self,
        offset: Point,
        palette: &BTreeMap<u32, TileInfo>,
    ) -> Vec<(Point, Point)> {
        let mut v = self.vertices(offset, palette);
        if self.closed()
            && let Some(&p) = v.first()
        {
            v.push(p);
        }
        v.windows(2)
            .filter_map(|v| (v[0] != v[1]).then_some((v[0], v[1])))
            .collect()
    }
    /// Sample a waypoint at a distance along an authored path, in world units.
    pub fn waypoint(&self, distance: f32, offset: Point) -> Option<Point> {
        if !distance.is_finite() {
            return None;
        }
        let ObjectShape::Polyline(v) = &self.shape else {
            return None;
        };
        let mut d = distance.max(0.);
        let tr = self.transform(offset);
        for ab in v.windows(2) {
            let (a, b) = (tr.map(ab[0]), tr.map(ab[1]));
            let length = len(sub(b, a));
            if length > 0. && d <= length {
                return Some(lerp(a, b, d / length));
            }
            d -= length;
        }
        v.last().map(|&p| tr.map(p))
    }
    pub fn hit(
        &self,
        point: Point,
        offset: Point,
        palette: &BTreeMap<u32, TileInfo>,
        radius: f32,
    ) -> bool {
        let vertices = self.vertices(offset, palette);
        if vertices.len() == 1 {
            return len(sub(point, vertices[0])) <= radius;
        }
        if self.closed() && (Contour { vertices }).contains(point) {
            return true;
        }
        self.segments(offset, palette)
            .iter()
            .any(|&(a, b)| Occluder::line(a, b).distance(point) <= radius)
    }
}
impl WorldIndex {
    pub fn objects_at(&self, point: Point, camera: Point, radius: f32) -> Vec<&Landmark> {
        let mut hits = vec![];
        for layer in self.layers.iter().filter(|l| l.visible) {
            let d = layer.translation(camera);
            hits.extend(self.landmarks.iter().filter(|m| {
                m.layer == layer.key && m.visible && m.hit(point, d, &self.palette, radius)
            }));
        }
        hits
    }
}
