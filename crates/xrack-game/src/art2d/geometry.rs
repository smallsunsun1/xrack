use super::*;
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Mesh {
    pub points: Vec<Point>,
    pub uv: Vec<Point>,
    pub indices: Vec<u32>,
}
impl Mesh {
    pub fn validate(&self) -> Result<()> {
        require(
            !self.points.is_empty()
                && self.points.len() <= 262144
                && self.uv.len() == self.points.len()
                && self.points.iter().chain(&self.uv).copied().all(valid)
                && !self.indices.is_empty()
                && self.indices.len() <= 1_572_864
                && self.indices.len().is_multiple_of(3)
                && self
                    .indices
                    .iter()
                    .all(|&i| (i as usize) < self.points.len()),
            "Invalid 2D triangle mesh",
        )
    }
    /// An editable, evenly tessellated sprite with normalized UVs.
    pub fn grid(size: Point, cells: [u32; 2]) -> Result<Self> {
        let [w, h] = cells;
        require(
            (1..=511).contains(&w)
                && (1..=511).contains(&h)
                && valid(size)
                && size.iter().all(|&v| v > 0.),
            "Invalid sprite grid",
        )?;
        let mut mesh = Self::default();
        for y in 0..=h {
            for x in 0..=w {
                let uv = [x as f32 / w as f32, y as f32 / h as f32];
                mesh.points.push([size[0] * uv[0], size[1] * uv[1]]);
                mesh.uv.push(uv);
                if x < w && y < h {
                    let i = y * (w + 1) + x;
                    mesh.indices
                        .extend([i, i + 1, i + w + 1, i + w + 1, i + 1, i + w + 2]);
                }
            }
        }
        Ok(mesh)
    }
    /// Merge opaque spans vertically. Holes stay empty and adjacent rectangles
    /// share corner vertices. This also works on disconnected sprite parts.
    pub fn from_alpha(image: &Image, threshold: u8) -> Result<Self> {
        let [w, h] = image.size();
        let mut mesh = Self::default();
        let mut last = BTreeMap::new();
        let mut boxes: Vec<[u32; 4]> = vec![];
        for y in 0..h {
            let mut x = 0;
            let mut row = BTreeMap::new();
            while x < w {
                if image.get([x, y])[3] <= threshold {
                    x += 1;
                    continue;
                }
                let start = x;
                while x < w && image.get([x, y])[3] > threshold {
                    x += 1;
                }
                let index = last.get(&(start, x)).copied().unwrap_or_else(|| {
                    boxes.push([start, y, x, y + 1]);
                    boxes.len() - 1
                });
                require(boxes.len() <= 131072, "Alpha contour too detailed")?;
                boxes[index][3] = y + 1;
                row.insert((start, x), index);
            }
            last = row;
        }

        // Merged spans may end halfway along their neighbors. Reuse every
        // endpoint on each shared scanline so bending leaves no T-junctions.
        let mut ends = BTreeSet::new();
        for &[x, y, r, b] in &boxes {
            ends.extend([(y, x), (y, r), (b, x), (b, r)]);
        }
        require(ends.len() <= 262144, "Alpha contour too detailed")?;
        let mut vertices = HashMap::new();
        for &(y, x) in &ends {
            vertices.insert((y, x), mesh.points.len() as u32);
            mesh.points.push([x as f32, y as f32]);
            mesh.uv.push([x as f32 / w as f32, y as f32 / h as f32]);
        }
        for [x, y, r, b] in boxes {
            let run = |row| {
                ends.range((row, x)..=(row, r))
                    .map(|p| (p.1, vertices[p]))
                    .collect::<Vec<_>>()
            };
            let top = run(y);
            let bottom = run(b);
            let (mut i, mut j) = (0, 0);
            while i + 1 < top.len() || j + 1 < bottom.len() {
                let a = top[i].1;
                let c = bottom[j].1;
                if j + 1 == bottom.len() || (i + 1 < top.len() && top[i + 1].0 <= bottom[j + 1].0) {
                    i += 1;
                    mesh.indices.extend([a, top[i].1, c]);
                } else {
                    j += 1;
                    mesh.indices.extend([c, a, bottom[j].1]);
                }
            }
        }
        mesh.validate()?;
        Ok(mesh)
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Contour {
    pub vertices: Vec<Point>,
}
impl Contour {
    pub fn edges(&self) -> impl Iterator<Item = (Point, Point)> + '_ {
        self.vertices
            .iter()
            .copied()
            .zip(self.vertices.iter().copied().cycle().skip(1))
    }
    pub fn signed_area(&self) -> f32 {
        self.edges().map(|(a, b)| cross(a, b)).sum::<f32>() * 0.5
    }
    pub fn contains(&self, p: Point) -> bool {
        let mut inside = false;
        for (a, b) in self.edges() {
            if (a[1] > p[1]) != (b[1] > p[1])
                && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1])
            {
                inside = !inside
            }
        }
        inside
    }
    pub fn transform(&self, t: Transform) -> Self {
        Self {
            vertices: self.vertices.iter().map(|p| t.map(*p)).collect(),
        }
    }
    pub fn validate(&self) -> Result<()> {
        let n = self.vertices.len();
        require(
            (3..=2048).contains(&n)
                && self.vertices.iter().copied().all(valid)
                && self.signed_area().abs() > 1e-6,
            "Invalid polygon",
        )?;
        for (i, (a, b)) in self.edges().enumerate() {
            require(len(sub(b, a)) > 1e-6, "Zero length polygon edge")?;
            for (j, (c, d)) in self.edges().enumerate().skip(i + 2) {
                if i == 0 && j + 1 == n {
                    continue;
                }
                require(!crosses(a, b, c, d), "Self-intersecting polygon")?;
            }
        }
        Ok(())
    }
    /// Closest ray intersection, with a unit normal opposing the ray.
    pub fn cast(&self, origin: Point, direction: Point, max: f32) -> Option<(f32, Point)> {
        let dir = norm(direction);
        self.edges()
            .filter_map(|(a, b)| {
                let ab = sub(b, a);
                let denom = cross(dir, ab);
                if denom.abs() < 1e-8 {
                    return None;
                }
                let d = sub(a, origin);
                let t = cross(d, ab) / denom;
                let u = cross(d, dir) / denom;
                if t < 0. || t > max || !(0.0..=1.).contains(&u) {
                    return None;
                }
                let n = norm(perp(ab));
                Some((t, if dot(n, dir) > 0. { mul(n, -1.) } else { n }))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }
}
fn crosses(a: Point, b: Point, c: Point, d: Point) -> bool {
    if (0..2).any(|k| a[k].max(b[k]) < c[k].min(d[k]) || c[k].max(d[k]) < a[k].min(b[k])) {
        return false;
    }
    let ab = sub(b, a);
    let cd = sub(d, c);
    cross(ab, sub(c, a)) * cross(ab, sub(d, a)) <= 0.
        && cross(cd, sub(a, c)) * cross(cd, sub(b, c)) <= 0.
}
/// Even-odd contour fill, including cutouts.
pub fn intersections(paths: &[Contour], point: Point) -> bool {
    paths.iter().fold(false, |v, path| v ^ path.contains(point))
}

pub fn contours(image: &Image, threshold: u8) -> Result<Vec<Contour>> {
    collider(image.size(), |[x, y]| image.get([x, y])[3] > threshold)
}
/// Extract the boundary of the union. Empty cells and holes generate
/// counter-wound loops. At a diagonal touch turn toward the owning cell.
pub fn collider(size: [u32; 2], solid: impl Fn([u32; 2]) -> bool) -> Result<Vec<Contour>> {
    let [w, h] = size;
    Image::byte_count(size)?;
    type Cell = [i32; 2];
    let sample = |[x, y]: Cell| {
        x >= 0 && y >= 0 && (x as u32) < w && (y as u32) < h && solid([x as u32, y as u32])
    };
    let mut edges = BTreeSet::new();
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            if !sample([x, y]) {
                continue;
            }
            for (other, a, b) in [
                ([x, y - 1], [x, y], [x + 1, y]),
                ([x + 1, y], [x + 1, y], [x + 1, y + 1]),
                ([x, y + 1], [x + 1, y + 1], [x, y + 1]),
                ([x - 1, y], [x, y + 1], [x, y]),
            ] {
                if !sample(other) {
                    edges.insert((a, b));
                }
            }
            require(edges.len() <= 1_048_576, "Too many silhouette edges")?;
        }
    }
    let mut paths = vec![];
    while let Some((first, mut point)) = edges.pop_first() {
        let mut previous = first;
        let mut vertices = vec![first.map(|v| v as f32)];
        while point != first {
            let [u, v] = [point[0] - previous[0], point[1] - previous[1]];
            let mut next = None;
            for [dx, dy] in [[-v, u], [u, v], [v, -u]] {
                let n = [point[0] + dx, point[1] + dy];
                if edges.remove(&(point, n)) {
                    if [dx, dy] != [u, v] {
                        vertices.push(point.map(|x| x as f32))
                    }
                    next = Some(n);
                    break;
                }
            }
            previous = point;
            point = next.ok_or("Open silhouette")?;
        }
        if vertices.len() >= 3 {
            paths.push(Contour { vertices });
        }
    }
    Ok(paths)
}

pub fn triangulate(shape: &Contour) -> Result<Mesh> {
    shape.validate()?;
    let n = shape.vertices.len();
    let mut order: Vec<_> = (0..n).collect();
    if shape.signed_area() < 0. {
        order.reverse();
    }
    let mut indices = Vec::with_capacity((n - 2) * 3);
    let p = &shape.vertices;
    let mut work = 0usize;
    while order.len() > 2 {
        let mut found = false;
        for i in 0..order.len() {
            let prev = order[(i + order.len() - 1) % order.len()];
            let mid = order[i];
            let next = order[(i + 1) % order.len()];
            let [a, b, c] = [p[prev], p[mid], p[next]];
            let area = cross(sub(b, a), sub(c, a));
            if area.abs() < 1e-7 {
                order.remove(i);
                found = true;
                break;
            }
            if area < 0. {
                continue;
            }
            work += order.len();
            require(
                work <= 32_000_000,
                "Polygon exceeds triangulation work budget",
            )?;
            if order.iter().copied().any(|j| {
                j != prev
                    && j != mid
                    && j != next
                    && cross(sub(b, a), sub(p[j], a)) >= -1e-6
                    && cross(sub(c, b), sub(p[j], b)) >= -1e-6
                    && cross(sub(a, c), sub(p[j], c)) >= -1e-6
            }) {
                continue;
            }
            indices.extend([prev as u32, mid as u32, next as u32]);
            order.remove(i);
            found = true;
            break;
        }
        require(found, "Polygon cannot be triangulated")?;
    }
    let extent = |axis: usize| {
        let a = p.iter().map(|v| v[axis]).fold(f32::INFINITY, f32::min);
        let b = p.iter().map(|v| v[axis]).fold(f32::NEG_INFINITY, f32::max);
        (a, (b - a).max(1e-6))
    };
    let (x, w) = extent(0);
    let (y, h) = extent(1);
    let mesh = Mesh {
        points: p.clone(),
        uv: p.iter().map(|a| [(a[0] - x) / w, (a[1] - y) / h]).collect(),
        indices,
    };
    mesh.validate()?;
    Ok(mesh)
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Control {
    pub at: Point,
    /// Incoming and outgoing handles relative to the control point.
    pub incoming: Point,
    pub outgoing: Point,
    pub width: f32,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Path {
    pub keys: Vec<Control>,
    pub closed: bool,
}
#[derive(Clone, Debug)]
pub struct Stroke {
    pub mesh: Mesh,
    pub boundaries: Vec<Contour>,
    pub length: f32,
}
impl Path {
    pub(super) fn flatten(&self, tolerance: f32) -> Result<Vec<(Point, f32)>> {
        require(
            tolerance.is_finite()
                && tolerance > 0.
                && (2..=2048).contains(&self.keys.len())
                && self.keys.iter().all(|k| {
                    valid(k.at)
                        && valid(k.incoming)
                        && valid(k.outgoing)
                        && (0.0001..1e6).contains(&k.width)
                }),
            "Invalid spline",
        )?;
        let mut points = vec![(self.keys[0].at, self.keys[0].width)];
        for i in 0..self.keys.len() - usize::from(!self.closed) {
            let a = self.keys[i];
            let b = self.keys[(i + 1) % self.keys.len()];
            let mut stack = vec![(
                [a.at, add(a.at, a.outgoing), add(b.at, b.incoming), b.at],
                a.width,
                b.width,
                0,
            )];
            while let Some(([p, q, r, s], w, z, depth)) = stack.pop() {
                // A straight segment with two collapsed handles is still
                // geometrically flat. Subdividing by parameter speed creates
                // tiny spans shorter than the miter at a sharp endpoint.
                let chord = sub(s, p);
                let span = dot(chord, chord);
                let a = dot(sub(q, p), chord);
                let b = dot(sub(r, p), chord);
                let error = if span > 1e-12 && 0. <= a && a <= b && b <= span {
                    cross(sub(q, p), chord)
                        .abs()
                        .max(cross(sub(r, p), chord).abs())
                        / span.sqrt()
                } else {
                    len(sub(q, lerp(p, s, 1. / 3.))).max(len(sub(r, lerp(p, s, 2. / 3.))))
                };
                if depth >= 12 || error <= tolerance {
                    if len(sub(s, points[points.len() - 1].0)) > 1e-5 {
                        points.push((s, z));
                    }
                    require(points.len() <= 65535, "Spline subdivision limit reached")?;
                } else {
                    let a = lerp(p, q, 0.5);
                    let b = lerp(q, r, 0.5);
                    let c = lerp(r, s, 0.5);
                    let d = lerp(a, b, 0.5);
                    let e = lerp(b, c, 0.5);
                    let mid = lerp(d, e, 0.5);
                    let wm = (w + z) * 0.5;
                    stack.push(([mid, e, c, s], wm, z, depth + 1));
                    stack.push(([p, a, d, mid], w, wm, depth + 1));
                }
            }
        }
        require(
            points.len() >= 2 + usize::from(self.closed) * 2,
            "Degenerate spline",
        )?;
        Ok(points)
    }
    pub fn fill(&self, tolerance: f32) -> Result<Mesh> {
        require(self.closed, "Fill requires a closed spline")?;
        let mut points = self.flatten(tolerance)?;
        points.pop();
        triangulate(&Contour {
            vertices: points.into_iter().map(|v| v.0).collect(),
        })
    }
    /// A tileable strip with a bounded miter and width varying along the path.
    pub fn stroke(&self, tolerance: f32, repeat: f32) -> Result<Stroke> {
        require(
            repeat.is_finite() && repeat > 1e-6,
            "Invalid repetition length",
        )?;
        let path = self.flatten(tolerance)?;
        let n = path.len();
        let mut mesh = Mesh::default();
        let mut length = 0.;
        let (mut left, mut right) = (Vec::new(), Vec::new());
        for i in 0..n {
            let (p, w) = path[i];
            if i > 0 {
                length += len(sub(p, path[i - 1].0))
            }
            let prev = if i > 0 {
                path[i - 1].0
            } else if self.closed {
                path[n - 2].0
            } else {
                p
            };
            let next = if i + 1 < n {
                path[i + 1].0
            } else if self.closed {
                path[1].0
            } else {
                p
            };
            let a = perp(norm(sub(p, prev)));
            let b = perp(norm(sub(next, p)));
            let axis = if len(add(a, b)) < 1e-4 {
                b
            } else {
                norm(add(a, b))
            };
            let offset = mul(
                axis,
                0.5 * w / dot(axis, if next == p { a } else { b }).abs().max(0.35),
            );
            left.push(add(p, offset));
            right.push(sub(p, offset));
            mesh.points.extend([left[i], right[i]]);
            mesh.uv
                .extend([[length / repeat, 0.], [length / repeat, 1.]]);
            if i > 0 {
                let k = (2 * i) as u32;
                mesh.indices.extend([k - 2, k - 1, k, k, k - 1, k + 1]);
            }
        }
        mesh.validate()?;
        right.reverse();
        let boundaries = if self.closed {
            left.pop();
            right.pop();
            vec![Contour { vertices: left }, Contour { vertices: right }]
        } else {
            left.extend(right);
            vec![Contour { vertices: left }]
        };
        Ok(Stroke {
            mesh,
            boundaries,
            length,
        })
    }
}

/// Inverse correspondence between the displayed triangle and its bind pose.
/// Brush strokes use the affine differential for displacements as well as
/// the barycentric position. Back-to-front traversal picks the topmost fold.
impl Mesh {
    pub fn bind_transform(
        &self,
        deformed: &[Point],
        world: Transform,
        cursor: Point,
    ) -> Result<Option<Transform>> {
        self.validate()?;
        require(
            deformed.len() == self.points.len()
                && world.valid()
                && valid(cursor)
                && deformed.iter().copied().all(valid),
            "Invalid deformation query",
        )?;
        for &face in self.indices.as_chunks::<3>().0.iter().rev() {
            let basis = |points: &[Point]| {
                let [a, b, c] = face.map(|v| points[v as usize]);
                Transform {
                    x: sub(b, a),
                    y: sub(c, a),
                    offset: a,
                }
            };
            let Some(inverse) = basis(deformed).then(world).inverse() else {
                continue;
            };
            let [x, y] = inverse.map(cursor);
            if x >= -1e-5 && y >= -1e-5 && x + y <= 1.00001 {
                let t = inverse.then(basis(&self.points));
                if t.valid() {
                    return Ok(Some(t));
                }
            }
        }
        Ok(None)
    }
}
