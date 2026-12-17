//! A binary forest over rigid geometry. The two children of a split share
//! one content page so a cut never exposes just half a replacement.
use super::*;
use std::collections::VecDeque;
type Point = [u32; 3];
type Face = [Vertex; 3];
const LEAF: usize = PAGE / 6;
const NONE: u32 = u32::MAX;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClusterNode {
    pub center: [f32; 3],
    pub radius: f32,
    /// Conservative object-space error measured against descendant geometry.
    pub error: f32,
    pub vertices: u32,
    /// Children are adjacent. No page is published until both are present.
    pub children: Option<u32>,
    page: Option<Blob>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClusterTree {
    roots: Vec<Blob>,
    nodes: Vec<ClusterNode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pairs: Vec<u32>,
}
fn key(v: Vertex) -> Point {
    v.position.map(|x| if x == 0. { 0 } else { x.to_bits() })
}
fn dist(a: Vertex, b: Vertex) -> f64 {
    (0..3)
        .map(|i| (f64::from(a.position[i]) - f64::from(b.position[i])).powi(2))
        .sum()
}
fn normal(t: Face) -> [f64; 3] {
    let edge = |k: usize| -> [f64; 3] {
        std::array::from_fn(|i| f64::from(t[k].position[i]) - f64::from(t[0].position[i]))
    };
    let (a, b) = (edge(1), edge(2));
    std::array::from_fn(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])
}
fn area(t: Face) -> f64 {
    normal(t).iter().map(|x| x * x).sum::<f64>().sqrt()
}

fn components(tris: &[Face]) -> Vec<Vec<usize>> {
    let mut parent: Vec<_> = (0..tris.len()).collect();
    fn root(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    let mut seen = BTreeMap::new();
    for (i, t) in tris.iter().enumerate() {
        for v in t {
            let prev = *seen.entry(key(*v)).or_insert(i);
            let a = root(&mut parent, i);
            let b = root(&mut parent, prev);
            parent[a.max(b)] = a.min(b);
        }
    }
    let mut groups = BTreeMap::<usize, Vec<usize>>::new();
    for i in 0..tris.len() {
        groups.entry(root(&mut parent, i)).or_default().push(i);
    }
    groups.into_values().collect()
}

struct Branch {
    span: std::ops::Range<usize>,
    faces: Vec<Face>,
    error: f64,
    children: Option<Box<[Branch; 2]>>,
}
// Collapse an interior edge of a manifold patch. Never move a vertex on
// a chunk boundary, an open edge, a non-manifold edge or an attribute seam.
fn collapse(tris: &mut Vec<Face>, locked: &BTreeSet<Point>) -> Option<f64> {
    let mut fixed = locked.clone();
    let mut edges = BTreeMap::<(Point, Point), usize>::new();
    let mut neighbors = BTreeMap::<Point, BTreeSet<Point>>::new();
    let mut vertices = BTreeMap::<Point, Vertex>::new();
    for t in tris.iter() {
        for i in 0..3 {
            let (a, b) = (key(t[i]), key(t[(i + 1) % 3]));
            if a == b {
                return None;
            }
            if let Some(prev) = vertices.insert(a, t[i])
                && (prev.uv != t[i].uv || prev.normal != t[i].normal)
            {
                fixed.insert(a);
            }
            *edges.entry((a.min(b), a.max(b))).or_default() += 1;
            neighbors.entry(a).or_default().insert(b);
            neighbors.entry(b).or_default().insert(a);
        }
    }
    for (&(a, b), &n) in &edges {
        if n != 2 {
            fixed.extend([a, b]);
        }
    }
    let mut candidates = vec![];
    for (&(a, b), &n) in &edges {
        if n != 2 || neighbors[&a].intersection(&neighbors[&b]).count() != 2 {
            continue;
        }
        for (from, to) in [(a, b), (b, a)] {
            if !fixed.contains(&from) && !fixed.contains(&to) {
                candidates.push((dist(vertices[&from], vertices[&to]), from, to));
            }
        }
    }
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
    'edge: for (d, from, to) in candidates {
        let mut next = Vec::with_capacity(tris.len());
        let mut unique = BTreeSet::new();
        for &tri in tris.iter() {
            let mut t = tri;
            if tri.iter().any(|v| key(*v) == from) {
                if tri.iter().any(|v| key(*v) == to) {
                    continue;
                }
                for v in &mut t {
                    if key(*v) == from {
                        *v = vertices[&to];
                    }
                }
                let a = normal(tri);
                let b = normal(t);
                if (0..3).map(|i| a[i] * b[i]).sum::<f64>() <= 0. {
                    continue 'edge;
                }
            }
            let mut signature = t.map(key);
            signature.sort_unstable();
            if !unique.insert(signature) {
                continue 'edge;
            }
            next.push(t);
        }
        if !next.is_empty() && next.len() + 2 == tris.len() {
            *tris = next;
            return Some(d.sqrt());
        }
    }
    None
}

fn reduce(
    children: &[Branch; 2],
    touch: &BTreeMap<Point, (usize, usize)>,
    preserve: f64,
    dag: bool,
) -> Option<(Vec<Face>, f64)> {
    let mut faces = children
        .iter()
        .flat_map(|c| c.faces.iter().copied())
        .collect::<Vec<_>>();
    let mut error = children[0].error.max(children[1].error);
    let mut boundary = BTreeSet::new();
    for v in faces.iter().flatten() {
        let (a, b) = touch[&key(*v)];
        if a < children[0].span.start || b >= children[1].span.end {
            boundary.insert(key(*v));
        }
    }
    // Independent details such as window panels may disappear together.
    // Partially represented components must preserve their interface.
    let mut islands = components(&faces);
    islands.sort_by(|a, b| {
        let weight = |ids: &Vec<usize>| ids.iter().map(|&i| area(faces[i])).sum::<f64>();
        weight(a).total_cmp(&weight(b))
    });
    let mut remove = BTreeSet::new();
    for part in islands {
        let left = faces.len() - remove.len();
        if left <= LEAF {
            break;
        }
        // A disconnected structural shell is not a dispensable detail.
        // Keep long edges even when the enclosing cell has many islands.
        if part
            .iter()
            .any(|&i| (0..3).any(|k| dist(faces[i][k], faces[i][(k + 1) % 3]) >= preserve))
            || part.len() >= left
            || part
                .iter()
                .any(|&i| faces[i].iter().any(|v| boundary.contains(&key(*v))))
        {
            continue;
        }
        remove.extend(part);
    }
    if !remove.is_empty() {
        let kept: Vec<_> = faces
            .iter()
            .enumerate()
            .filter_map(|(i, t)| (!remove.contains(&i)).then_some(*t))
            .collect();
        // For every discarded triangle, one surviving point bounds the
        // distance from the whole triangle, not only its nearest corner.
        let bound = remove
            .iter()
            .map(|&i| {
                kept.iter()
                    .flatten()
                    .map(|p| faces[i].iter().map(|v| dist(*p, *v)).fold(0., f64::max))
                    .fold(f64::INFINITY, f64::min)
            })
            .fold(0., f64::max);
        error += bound.sqrt();
        faces = kept;
    }
    while faces.len() > LEAF {
        let Some(cost) = collapse(&mut faces, &boundary) else {
            if dag {
                break;
            }
            return None;
        };
        error += cost;
    }
    if faces.len() >= children[0].faces.len() + children[1].faces.len() {
        return None;
    }
    Some((faces, error.max(1e-6)))
}
// Group touching siblings only. Independent islands retain their own
// decisions and compete for physical slots separately.
fn shares_edge(left: &[Face], right: &[Face]) -> bool {
    let edges = |t: &Face| {
        std::array::from_fn::<_, 3, _>(|i| {
            let a = key(t[i]);
            let b = key(t[(i + 1) % 3]);
            (a.min(b), a.max(b))
        })
    };
    let boundary: BTreeSet<_> = left
        .iter()
        .flat_map(edges)
        .filter(|(a, b)| a != b)
        .collect();
    right.iter().flat_map(edges).any(|e| boundary.contains(&e))
}
fn store<'a>(cache: &Cache, faces: impl Iterator<Item = &'a Face>) -> io::Result<Blob> {
    let mut bytes = vec![];
    for &v in faces.flatten() {
        v.encode(&mut bytes)?;
    }
    cache.store(&bytes)
}
fn read(cache: &Cache, blob: &Blob) -> io::Result<Vec<Vertex>> {
    let raw = cache.read(blob)?;
    raw.as_chunks::<STRIDE>()
        .0
        .iter()
        .map(|b| Vertex::decode(b))
        .collect()
}

impl ClusterTree {
    /// The first sibling in each two-page transition.
    pub fn refinement_pairs(&self) -> &[u32] {
        &self.pairs
    }
    pub(super) fn version(&self) -> u32 {
        if !self.pairs.is_empty() {
            4
        } else if self.shared_groups() > 0 {
            3
        } else {
            2
        }
    }
    pub fn shared_groups(&self) -> usize {
        self.nodes
            .iter()
            .filter(|n| n.children.is_some() && n.page.is_none())
            .count()
    }
    /// Packed vertices required before the first refinement request.
    pub fn root_vertices(&self) -> usize {
        self.roots.iter().map(|p| p.bytes as usize / STRIDE).sum()
    }
    pub fn refinement_pages(&self) -> usize {
        self.nodes.iter().filter(|n| n.page.is_some()).count()
    }
    pub fn nodes(&self) -> &[ClusterNode] {
        &self.nodes
    }
    pub fn pages(&self) -> impl Iterator<Item = &Blob> {
        self.roots
            .iter()
            .chain(self.nodes.iter().filter_map(|n| n.page.as_ref()))
    }
    pub fn roots(&self, cache: &Cache) -> io::Result<Vec<Vertex>> {
        let mut vertices = Vec::new();
        for root in &self.roots {
            vertices.extend(read(cache, root)?);
        }
        Ok(vertices)
    }
    pub fn children(&self, cache: &Cache, parent: usize) -> io::Result<Vec<Vertex>> {
        let owner = match self.nodes.get(parent) {
            Some(n) if n.children.is_some() && n.page.is_none() => parent.saturating_sub(1),
            _ => parent,
        };
        let page = self
            .nodes
            .get(owner)
            .and_then(|n| n.page.as_ref())
            .ok_or_else(|| bad("not a refinement group"))?;
        read(cache, page)
    }
    pub(super) fn validate(&self, total: usize) -> io::Result<()> {
        if self.nodes.is_empty() || self.nodes.len() > 65535 || self.roots.is_empty() {
            return Err(bad("invalid cluster tree size"));
        }
        let mut parents = vec![NONE; self.nodes.len()];
        let mut leaves = 0usize;
        for (i, n) in self.nodes.iter().enumerate() {
            if !n.center.iter().all(|v| v.is_finite())
                || !n.radius.is_finite()
                || n.radius <= 0.
                || !n.error.is_finite()
                || n.error < 0.
                || n.vertices == 0
                || n.vertices > 96
                || n.vertices % 3 != 0
            {
                return Err(bad("invalid cluster descriptor"));
            }
            match (n.children, &n.page) {
                (None, None) => {
                    leaves += n.vertices as usize;
                }
                (Some(child), Some(blob)) => {
                    let a = child as usize;
                    if a <= i
                        || a >= parents.len() - 1
                        || parents[a] != NONE
                        || parents[a + 1] != NONE
                    {
                        return Err(bad("invalid cluster link"));
                    }
                    let pair = &self.nodes[a..=a + 1];
                    let sum = u64::from(pair[0].vertices) + u64::from(pair[1].vertices);
                    blob.check()?;
                    if blob.bytes != sum * STRIDE as u64
                        || sum <= u64::from(n.vertices)
                        || pair.iter().any(|k| k.error > n.error)
                    {
                        return Err(bad("invalid refinement page"));
                    }
                    parents[a] = i as u32;
                    parents[a + 1] = i as u32;
                }
                (Some(child), None) if i > 0 => {
                    let leader = &self.nodes[i - 1];
                    let a = child as usize;
                    if a <= i
                        || a >= parents.len() - 1
                        || parents[a] != (i - 1) as u32
                        || parents[i - 1] != parents[i]
                        || leader.children != Some(child)
                        || leader.page.is_none()
                        || n.center != leader.center
                        || n.radius != leader.radius
                        || n.error != leader.error
                        || u64::from(self.nodes[a].vertices) + u64::from(self.nodes[a + 1].vertices)
                            <= u64::from(leader.vertices) + u64::from(n.vertices)
                    {
                        return Err(bad("invalid shared refinement page"));
                    }
                }
                _ => return Err(bad("missing refinement page")),
            }
        }
        let mut next = 0;
        for &k in &self.pairs {
            let i = k as usize;
            if i < next
                || i >= self.nodes.len() - 1
                || parents[i] != parents[i + 1]
                || (i..=i + 1).any(|j| {
                    self.nodes[j].page.is_none()
                        || self
                            .nodes
                            .get(j + 1)
                            .is_some_and(|n| n.children == self.nodes[j].children)
                })
            {
                return Err(bad("invalid paired refinement pages"));
            }
            next = i + 2;
        }
        let pinned: usize = parents
            .iter()
            .zip(&self.nodes)
            .filter(|(p, _)| **p == NONE)
            .map(|(_, n)| n.vertices as usize)
            .sum();
        let mut bytes = 0u64;
        for root in &self.roots {
            root.check()?;
            if root.bytes == 0
                || root.bytes > (PAGE * STRIDE) as u64
                || !root.bytes.is_multiple_of((STRIDE * 3) as u64)
            {
                return Err(bad("invalid pinned page"));
            }
            bytes += root.bytes;
        }
        if leaves != total || bytes != (pinned * STRIDE) as u64 {
            return Err(bad("cluster coverage mismatch"));
        }
        Ok(())
    }
    fn bake(cache: &Cache, input: &[Vertex], dag: bool) -> io::Result<Self> {
        // Geometry level zero already has Morton order. Keep each connected
        // island together; large connected surfaces retain their local order.
        let source = input.as_chunks::<3>().0;
        let mut diameter = 0f64;
        for i in 0..3 {
            let (min, max) = input
                .iter()
                .map(|v| v.position[i] as f64)
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
                    (a.min(v), b.max(v))
                });
            diameter = diameter.max(max - min);
        }
        let preserve = (diameter * 0.17).powi(2);
        let mut faces = Vec::with_capacity(source.len());
        let mut spans = vec![];
        let mut start = 0;
        for island in components(source) {
            if faces.len() > start && faces.len() - start + island.len() > LEAF {
                spans.push(start..faces.len());
                start = faces.len();
            }
            for i in island {
                faces.push(source[i]);
                if faces.len() - start == LEAF {
                    spans.push(start..faces.len());
                    start = faces.len();
                }
            }
        }
        if faces.len() > start {
            spans.push(start..faces.len());
        }
        let mut touch = BTreeMap::new();
        for (i, v) in faces.iter().enumerate() {
            for &p in v {
                touch.entry(key(p)).or_insert((i, i)).1 = i;
            }
        }
        let mut level: Vec<_> = spans
            .into_iter()
            .map(|span| Branch {
                faces: faces[span.clone()].to_vec(),
                span,
                error: 0.,
                children: None,
            })
            .collect();
        let mut roots = Vec::new();
        while level.len() > 1 {
            let mut next = vec![];
            let mut it = level.into_iter();
            while let Some(a) = it.next() {
                let Some(b) = it.next() else {
                    next.push(a);
                    break;
                };
                if a.span.end != b.span.start {
                    roots.push(a);
                    next.push(b);
                    continue;
                }
                let pair = [a, b];
                if let Some((proxy, error)) = reduce(&pair, &touch, preserve, dag) {
                    // A boundary-heavy proxy that still needs two pieces is
                    // a terminal co-parent group. Keep its child pair intact.
                    let dest = if proxy.len() > LEAF {
                        &mut roots
                    } else {
                        &mut next
                    };
                    dest.push(Branch {
                        span: pair[0].span.start..pair[1].span.end,
                        faces: proxy,
                        error,
                        children: Some(Box::new(pair)),
                    });
                } else {
                    roots.extend(pair);
                }
            }
            level = next;
        }
        roots.extend(level);
        let pinned: Vec<_> = roots.iter().flat_map(|v| v.faces.iter().copied()).collect();
        let mut tree = Self {
            roots: pinned
                .chunks(PAGE / 3)
                .map(|chunk| store(cache, chunk.iter()))
                .collect::<io::Result<Vec<_>>>()?,
            nodes: Vec::new(),
            pairs: vec![],
        };
        let mut trailing = roots.iter().filter(|r| r.faces.len() > LEAF).count();
        let mut queue: VecDeque<_> = roots.into();
        while let Some(branch) = queue.pop_front() {
            let original = &faces[branch.span];
            let mut lo = [f32::INFINITY; 3];
            let mut hi = [f32::NEG_INFINITY; 3];
            for v in original.iter().flatten() {
                for i in 0..3 {
                    lo[i] = lo[i].min(v.position[i]);
                    hi[i] = hi[i].max(v.position[i]);
                }
            }
            let center = std::array::from_fn(|i| lo[i] * 0.5 + hi[i] * 0.5);
            let radius = original
                .iter()
                .flatten()
                .map(|v| length(std::array::from_fn(|i| v.position[i] - center[i])))
                .fold(0.001, f64::max) as f32;
            let mut node = ClusterNode {
                center,
                radius: radius.next_up(),
                error: branch.error as f32,
                vertices: (branch.faces.len() * 3) as u32,
                children: None,
                page: None,
            };
            if let Some(pair) = branch.children {
                node.children = Some((tree.nodes.len() + queue.len() + 1 + trailing) as u32);
                if dag
                    && pair.iter().all(|child| child.children.is_some())
                    && shares_edge(&pair[0].faces, &pair[1].faces)
                {
                    tree.pairs
                        .push(node.children.ok_or_else(|| bad("missing pair index"))?);
                }
                node.page = Some(store(cache, pair.iter().flat_map(|k| k.faces.iter()))?);
                queue.extend(*pair);
            }
            if branch.faces.len() > LEAF {
                trailing -= 1;
                let mut second = node.clone();
                node.vertices = (branch.faces.len().div_ceil(2) * 3) as u32;
                second.vertices -= node.vertices;
                second.page = None;
                tree.nodes.push(node);
                tree.nodes.push(second);
            } else {
                tree.nodes.push(node);
            }
        }
        tree.validate(input.len())?;
        Ok(tree)
    }
}
impl Geometry {
    /// Offline build for assets intended for automatic residency. Key the
    /// expensive hierarchy by the immutable source index. Repair missing
    /// child blobs even when the cached index itself is still readable.
    pub fn compile_streamable(
        cache: &Cache,
        target: &str,
        input: &[Vertex],
    ) -> io::Result<(Self, Artifact)> {
        let (mesh, base) = Self::compile(cache, target, input)?;
        if input.len() <= PAGE {
            return Ok((mesh, base));
        }
        let build = || -> io::Result<Vec<u8>> {
            let (_, index) = mesh.with_cluster_dag(cache)?;
            cache.read(&index)
        };
        let mut artifact =
            cache.derive(target, "cluster-dag-4", &[base.blob.hash.as_bytes()], build)?;
        let geometry = Self::decode(&cache.read(&artifact.blob)?)?;
        if artifact.hit
            && geometry
                .clusters()
                .ok_or_else(|| bad("missing stream hierarchy"))?
                .pages()
                .any(|blob| cache.read(blob).is_err())
        {
            if digest(&build()?) != artifact.blob.hash {
                return Err(bad("inconsistent cluster recipe"));
            }
            artifact.hit = false;
        }
        artifact.hit &= base.hit;
        Ok((geometry, artifact))
    }
    pub fn clusters(&self) -> Option<&ClusterTree> {
        self.clusters.as_ref()
    }
    /// Derive a validated forest while preserving all whole-mesh LODs for
    /// the resident and whole-level loaders.
    pub fn with_clusters(&self, cache: &Cache) -> io::Result<(Self, Blob)> {
        self.bake_clusters(cache, false)
    }
    /// Retain a partially simplified pair as two co-parents when exterior
    /// edges prevent reducing their union to a single 32-triangle piece.
    pub fn with_cluster_dag(&self, cache: &Cache) -> io::Result<(Self, Blob)> {
        self.bake_clusters(cache, true)
    }
    fn bake_clusters(&self, cache: &Cache, dag: bool) -> io::Result<(Self, Blob)> {
        let full = self.load(cache, 0, u64::MAX)?;
        if full.index != 0 {
            return Err(bad("missing original geometry for cluster bake"));
        }
        let mut output = self.clone();
        let tree = ClusterTree::bake(cache, &full.vertices, dag)?;
        output.version = tree.version();
        output.clusters = Some(tree);
        let bytes = serde_json::to_vec(&output)?;
        if bytes.len() > MAX_CHUNK {
            return Err(bad("oversized cluster index"));
        }
        let blob = cache.store(&bytes)?;
        Ok((output, blob))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::tests::Scratch;
    fn patch(side: usize) -> Vec<Vertex> {
        let mut out = vec![];
        for y in 0..side {
            for x in 0..side {
                for [dx, dy] in [[0, 0], [1, 0], [1, 1], [0, 0], [1, 1], [0, 1]] {
                    let u = (x + dx) as f32 / side as f32;
                    let v = (y + dy) as f32 / side as f32;
                    out.push(Vertex {
                        position: [u, v, 0.],
                        normal: [0., 0., 1.],
                        uv: [u, v],
                    });
                }
            }
        }
        out
    }
    fn boundary(tris: &[Vertex]) -> BTreeMap<(Point, Point), i32> {
        let mut result = BTreeMap::new();
        for t in tris.as_chunks::<3>().0 {
            assert!(normal(*t)[2] > 0.);
            for k in 0..3 {
                let a = key(t[k]);
                let b = key(t[(k + 1) % 3]);
                *result.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
            }
        }
        result.retain(|_, value| *value != 0);
        result
    }
    #[test]
    fn every_mixed_cut_preserves_shared_edges_and_finest_triangles() -> io::Result<()> {
        let dir = Scratch::new();
        let cache = Cache::new(&dir.0);
        let source = patch(8);
        let (base, _) = Geometry::compile(&cache, "plane", &source)?;
        let (mesh, blob) = base.with_clusters(&cache)?;
        let tree = mesh.clusters().unwrap();
        let parents = tree.nodes.iter().filter(|n| n.children.is_some()).count();
        assert!(parents > 0, "connected surface did not refine");
        let roots = tree.nodes.len() - 2 * parents;
        let pinned = tree.roots(&cache)?;
        let mut active = BTreeMap::new();
        let mut first = 0;
        for i in 0..roots {
            let end = first + tree.nodes[i].vertices as usize;
            active.insert(i, pinned[first..end].to_vec());
            first = end;
        }
        let exterior = boundary(&source);
        for (i, node) in tree.nodes.iter().enumerate() {
            let Some(child) = node.children else {
                continue;
            };
            let page = tree.children(&cache, i)?;
            assert!(page.len() <= PAGE);
            let coarse = active.remove(&i).unwrap();
            assert_eq!(boundary(&coarse), boundary(&page));
            let split = tree.nodes[child as usize].vertices as usize;
            active.insert(child as usize, page[..split].to_vec());
            active.insert(child as usize + 1, page[split..].to_vec());
            assert_eq!(
                boundary(&active.values().flatten().copied().collect::<Vec<_>>()),
                exterior
            );
        }
        let keys = |v: &[Vertex]| {
            let mut faces = v
                .as_chunks::<3>()
                .0
                .iter()
                .map(|t| t.map(key))
                .collect::<Vec<_>>();
            faces.sort_unstable();
            faces
        };
        assert_eq!(
            keys(&active.values().flatten().copied().collect::<Vec<_>>()),
            keys(&source)
        );
        let (_, second) = base.with_clusters(&cache)?;
        assert_eq!(second, blob);
        let mut malformed = mesh.clone();
        malformed.clusters.as_mut().unwrap().nodes[0].children = Some(0);
        assert!(Geometry::decode(&serde_json::to_vec(&malformed)?).is_err());
        Ok(())
    }
    #[test]
    fn streamable_recipe_reuses_and_repairs_child_pages() -> io::Result<()> {
        let dir = Scratch::new();
        let cache = Cache::new(&dir.0);
        let patch = patch(8);
        let (mesh, first) = Geometry::compile_streamable(&cache, "city", &patch)?;
        assert!(!first.hit);
        let tree = mesh.clusters().unwrap();
        assert_eq!(tree.root_vertices(), tree.roots(&cache)?.len());
        let (_, second) = Geometry::compile_streamable(&cache, "city", &patch)?;
        assert!(second.hit);
        assert_eq!(first.blob, second.blob);
        let child = tree.nodes.iter().find_map(|n| n.page.as_ref()).unwrap();
        std::fs::remove_file(dir.0.join("objects").join(&child.hash))?;
        let (_, repaired) = Geometry::compile_streamable(&cache, "city", &patch)?;
        assert!(!repaired.hit);
        assert_eq!(first.blob, repaired.blob);
        cache.read(child)?;
        Ok(())
    }
    #[test]
    fn paired_refinements_roundtrip_and_reject_overlapping_edges() -> io::Result<()> {
        let dir = Scratch::new();
        let cache = Cache::new(&dir.0);
        let (base, _) = Geometry::compile(&cache, "touching-cells", &patch(8))?;
        let (mesh, blob) = base.with_cluster_dag(&cache)?;
        let decoded = Geometry::decode(&cache.read(&blob)?)?;
        let tree = decoded.clusters().unwrap();
        assert!(!tree.refinement_pairs().is_empty());
        assert_eq!(mesh.version, 4);
        let mut invalid = decoded.clone();
        let pairs = &mut invalid.clusters.as_mut().unwrap().pairs;
        pairs.push(pairs[0]);
        assert!(Geometry::decode(&serde_json::to_vec(&invalid)?).is_err());
        let mut invalid = decoded;
        invalid.clusters.as_mut().unwrap().pairs[0] = u32::MAX;
        assert!(Geometry::decode(&serde_json::to_vec(&invalid)?).is_err());
        Ok(())
    }
    #[test]
    fn dag_keeps_two_coarse_pieces_on_an_attribute_seam() -> io::Result<()> {
        let dir = Scratch::new();
        let cache = Cache::new(&dir.0);
        let mut surface = patch(5);
        // Leave just one interior edge free, locking the remaining vertices
        // through UV seams. Only two of fifty triangles can disappear.
        for (i, v) in surface.iter_mut().enumerate() {
            if !matches!(v.position, [0.4, 0.4, _] | [0.6, 0.4, _]) {
                v.uv[0] = i as f32 / 256.;
            }
        }
        let (mesh, _) = Geometry::compile(&cache, "seams", &surface)?;
        let (tree, _) = mesh.with_clusters(&cache)?;
        let (dag, blob) = mesh.with_cluster_dag(&cache)?;
        assert_eq!(tree.clusters().unwrap().roots(&cache)?.len(), 150);
        assert_eq!(dag.version, 3);
        let decoded = Geometry::decode(&cache.read(&blob)?)?;
        let g = decoded.clusters().unwrap();
        assert_eq!(
            (g.shared_groups(), g.nodes.len(), g.pages().count()),
            (1, 4, 2)
        );
        let coarse = g.roots(&cache)?;
        let fine = g.children(&cache, 0)?;
        assert_eq!((coarse.len(), fine.len()), (144, 150));
        assert_eq!(boundary(&coarse), boundary(&fine));
        assert_eq!(g.children(&cache, 1)?, fine);
        let mut wrong = decoded.clone();
        wrong.clusters.as_mut().unwrap().nodes[1].radius *= 0.5;
        assert!(Geometry::decode(&serde_json::to_vec(&wrong)?).is_err());
        let mut old = decoded;
        old.version = 2;
        assert!(Geometry::decode(&serde_json::to_vec(&old)?).is_err());
        Ok(())
    }

    #[test]
    fn release_keeps_refinement_pages_and_corruption_cannot_publish() -> io::Result<()> {
        let dir = Scratch::new();
        let root = dir.0.join("source");
        let base = Snapshot::open(&root)?;
        let (g, _) = Geometry::compile(base.cache(), "test", &patch(8))?;
        let (mesh, index) = g.with_clusters(base.cache())?;
        let mut edit = base.edit();
        edit.bind_geometry(44, index.clone())?;
        let snap = edit.commit()?;
        let package = dir.0.join("package");
        let review = snap.publish("mac", None, &package)?;
        let out = dir.0.join("installed");
        let installed = Snapshot::install(&package, &out, "mac", &review)?;
        let loaded = Geometry::decode(&installed.cache.read(&index)?)?;
        let tree = loaded.clusters().unwrap();
        let i = tree
            .nodes
            .iter()
            .position(|n| n.children.is_some())
            .unwrap();
        assert_eq!(
            tree.children(installed.cache(), i)?,
            mesh.clusters().unwrap().children(base.cache(), i)?
        );
        let hash = &tree.nodes[i].page.as_ref().unwrap().hash;
        fs::write(package.join("objects").join(hash), b"broken")?;
        let broken = dir.0.join("broken");
        assert!(Snapshot::install(&package, &broken, "mac", &review).is_err());
        assert!(Snapshot::open(&broken)?.revision().is_none());
        Ok(())
    }
}
