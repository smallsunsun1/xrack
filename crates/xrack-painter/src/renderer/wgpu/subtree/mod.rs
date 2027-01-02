//! Device geometry shared by the draws of one UI subtree. The renderer can
//! certify a complete ordered run of resource-free fills for replay. Every
//! other draw must match the current frame before it can skip its upload.
//! A key is only a lookup hint, never a proof of content identity.
mod mesh_updates;
use super::super::{BatchRoot, Command, CommandType, Vertex};
use crate::Transform2D;
use std::{collections::HashMap, ops::Range, sync::Arc};
use wgpu::util::DeviceExt;

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_ROOTS: usize = 128;
const MAX_VERTICES: usize = 32 * 1024;
const MAX_DRAWS: usize = 4096;
const IDLE_FLUSHES: u64 = 60;
mod admission;
use admission::Admission;

/// Counters for the active canvas encoder. A root can have a mix of
/// retained commands and streamed commands in the same frame.
#[derive(Default, Debug, Clone, Copy)]
pub struct SubtreeStats {
    /// Draws whose integral boxes no longer need feather triangles.
    pub compact_fills: u64,
    /// Indexed PaintNode commands submitted, including cache hits.
    pub mesh_draws: u64,
    /// New immutable vertex/index allocations for those commands.
    pub mesh_uploads: u64,
    /// Bytes uploaded for indexed vertices and indices, excluding placements.
    pub mesh_bytes: u64,
    /// Partial writes to retained mesh buffers, excluding initial allocation.
    pub mesh_patch_bytes: u64,
    /// Number of coalesced mesh updates encoded.
    pub mesh_writes: u64,
    /// Previously recorded trees submitted without repainting their children.
    pub replayed_roots: u64,
    /// Source commands merged into those indexed draws.
    pub replayed_fills: u64,
    /// Image and glyph runs whose vertices came from immutable buffers.
    pub replayed_runs: u64,
    /// Actual dirty glyph slots copied into retained buffers.
    pub patched_glyphs: u64,
    /// Slots visited during CPU diff, including unchanged glyphs.
    pub compared_glyphs: u64,
    /// Edits with a verified predecessor on the encoder.
    pub incremental_runs: u64,
    /// Contiguous GPU updates, coalesced within a run.
    pub glyph_writes: u64,
    /// Payload of incremental copies, separate from initial allocations.
    pub glyph_patch_bytes: u64,
    /// Hot single slots drawn from the existing frame stream.
    pub streamed_glyphs: u64,
    /// Immutable meshes allocated on the GPU.
    pub builds: u64,
    /// Painter commands backed by a matching mesh, including promotion.
    pub reused_draws: u64,
    /// Candidate commands recorded with fresh geometry.
    pub streamed_draws: u64,
    /// Total bytes allocated for immutable vertices and indices.
    pub geometry_bytes: u64,
    /// Bytes written for root placements.
    pub transform_bytes: u64,
    /// Payload for coordinates whose UVs and indices stayed resident.
    pub position_bytes: u64,
    /// Commands reusing indices and UVs with fresh coordinates.
    pub position_draws: u64,
    /// Convex commands submitted as one indexed fill and fringe.
    pub joined_draws: u64,
    /// Cold roots streamed rather than displacing a hot working set.
    pub admission_deferrals: u64,
    /// Entries released before the normal lifetime under memory pressure.
    pub pressure_evictions: u64,
    /// Bytes reserved for mesh data, including pending admission.
    pub resident_bytes: u64,
}

#[derive(Default, Debug)]
pub(super) struct Cache {
    entries: HashMap<u64, Entry>,
    admission: Admission,
    bytes: usize,
    pub stats: SubtreeStats,
}

#[derive(Debug)]
struct Entry {
    hot: Option<usize>,
    overlaid: Option<std::sync::Weak<Mesh>>,
    mesh: Arc<Mesh>,
    last: u64,
    buffer: Option<wgpu::Buffer>,
}

#[derive(Debug, Clone)]
struct MeshDelta {
    // Glyph slots for a glyph run, packed byte ranges for an indexed mesh.
    // Both are relative to the exact previous CPU snapshot.
    base: std::sync::Weak<Mesh>,
    dirty: super::super::DirtyRanges,
}

// Ordinary UI captures construct and own their Vecs. Only indexed geometry
// shares independent streams between immutable revisions.
#[derive(Clone, Debug)]
enum Stream<T> {
    Local(Vec<T>),
    Shared(Arc<Vec<T>>),
}

impl<T> std::ops::Deref for Stream<T> {
    type Target = Vec<T>;
    fn deref(&self) -> &Self::Target {
        match self {
            Self::Local(v) => v,
            Self::Shared(v) => v,
        }
    }
}

impl<T: Clone> std::ops::DerefMut for Stream<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            Self::Local(v) => v,
            Self::Shared(v) => Arc::make_mut(v),
        }
    }
}

#[derive(Debug, Clone)]
struct Mesh {
    delta: Option<Box<MeshDelta>>,
    glyphs: Vec<[Vertex; 2]>,
    base: Transform2D,
    colors: Stream<[f32; 4]>,
    vertices: Stream<Local>,
    indices: Stream<u32>,
    slots: Vec<Slot>,
}

impl std::ops::Deref for Entry {
    type Target = Mesh;
    fn deref(&self) -> &Mesh {
        &self.mesh
    }
}

// Keep the device-space position from the reference placement. The matrix
// maps this reference space into today's viewport. The final two floats
// describe the pixel fringe; it rotates with the surface but doesn't zoom.
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Local {
    vertex: Vertex,
    edge: [f32; 2],
}

#[derive(Debug, Clone)]
struct Slot {
    vertices: Range<usize>,
    first_index: u32,
    fans: Vec<(usize, usize)>,
    joined: Option<(usize, usize)>,
}

#[derive(Clone, Debug)]
pub(super) struct Binding {
    pub shader: Option<super::IndexedShader>,
    pub buffer: wgpu::Buffer,
    pub index_base: u64,
    pub instance: u64,
    pub positions: Option<u32>,
    pub overlay: Option<(u32, u64)>,
    pub color_base: Option<u64>,
    pub joined: Option<u32>,
    pub first_index: u32,
}

#[derive(Default)]
pub(super) struct Plan {
    pub stream: Vec<Vertex>,
    pub bindings: Vec<Option<Binding>>,
    patches: Vec<Patch>,
    mesh_patches: Vec<MeshPatch>,
}

fn supported(cmd: &Command) -> bool {
    match &cmd.cmd_type {
        CommandType::ConvexFill { .. }
        | CommandType::ConcaveFill { .. }
        | CommandType::Stroke { .. }
        | CommandType::StencilStroke { .. } => true,
        CommandType::Triangles { params } => !params.atlas_instances && !params.glyph_instances,
        _ => false,
    }
}

fn ranges(cmd: &Command) -> impl Iterator<Item = (usize, usize)> + '_ {
    cmd.drawables
        .iter()
        .flat_map(|d| [d.fill_verts, d.stroke_verts])
        .flatten()
        .chain(cmd.triangles_verts)
}

fn rewrite(cmd: &mut Command, mut remap: impl FnMut(usize, usize) -> usize) {
    for (start, count) in cmd
        .drawables
        .iter_mut()
        .flat_map(|d| [&mut d.fill_verts, &mut d.stroke_verts])
        .filter_map(Option::as_mut)
        .chain(cmd.triangles_verts.as_mut())
    {
        *start = remap(*start, *count);
    }
}

fn fans(cmd: &Command) -> impl Iterator<Item = (usize, usize)> + '_ {
    let fill = matches!(
        cmd.cmd_type,
        CommandType::ConvexFill { .. } | CommandType::ConcaveFill { .. }
    );
    let mut offset = 0;
    cmd.drawables.iter().filter_map(move |d| {
        let start = offset;
        offset += d.fill_verts.map_or(0, |v| v.1) + d.stroke_verts.map_or(0, |v| v.1);
        d.fill_verts.filter(|_| fill).map(|(_, n)| (start, n))
    })
}

// The first fan and its fringe must appear in their original order.
// A single contour can be emitted as one indexed list without crossing a
// change of material, clip, stencil test, blend state or render target.
fn join(cmd: &Command) -> Option<(usize, usize)> {
    if !matches!(cmd.cmd_type, CommandType::ConvexFill { .. }) {
        return None;
    }
    let [d] = cmd.drawables.as_slice() else {
        return None;
    };
    let (_, n) = d.fill_verts?;
    let (_, m) = d.stroke_verts?;
    (n >= 3 && m >= 3).then_some((n, m))
}

fn valid(t: Transform2D) -> bool {
    let [a, b, c, d, _, _] = t.0;
    t.0.into_iter().all(f32::is_finite) && (a * d - b * c).abs() > 1e-5
}

struct Motion {
    matrix: Transform2D,
    fringe: f32,
}

impl Motion {
    fn new(from: Transform2D, to: Transform2D) -> Self {
        // Do not round-trip an unchanged basis through an inverse. A
        // translated rotated panel should still get an exact translation.
        let matrix = if from.0[..4] == to.0[..4] {
            Transform2D::translation(to.0[4] - from.0[4], to.0[5] - from.0[5])
        } else {
            from.inverse() * to
        };
        let [a, b, _, _, _, _] = matrix.0;
        Self {
            matrix,
            fringe: 1. / a.hypot(b) - 1.,
        }
    }
    fn matches(&self, old: &Local, new: &Vertex) -> bool {
        if old.vertex.u != new.u || old.vertex.v != new.v {
            return false;
        }
        let (x, y) = self.matrix.transform_point(
            old.vertex.x + old.edge[0] * self.fringe,
            old.vertex.y + old.edge[1] * self.fringe,
        );
        // Even a tiny change at an antialiased edge can affect a color
        // channel. Never promote geometry solely on a quantized comparison.
        x == new.x && y == new.y && x.is_finite() && y.is_finite()
    }
    fn instance(&self) -> [Vertex; 2] {
        let [a, b, c, d, x, y] = self.matrix.0;
        [Vertex::new(a, b, c, d), Vertex::new(x, y, self.fringe, 0.)]
    }
}

impl Mesh {
    fn bytes(&self) -> usize {
        self.vertices.len() * std::mem::size_of::<Local>()
            + self.glyphs.len() * 32
            + self.indices.len() * 4
            + self.colors.len() * 16
    }
    fn capture(root: &BatchRoot, commands: &[Command], items: &[usize], verts: &[Vertex]) -> Self {
        let mut entry = Self {
            base: root.transform,
            delta: None,
            glyphs: Vec::new(),
            colors: Stream::Local(Vec::new()),
            vertices: Stream::Local(Vec::new()),
            indices: Stream::Local(Vec::new()),
            slots: Vec::with_capacity(items.len()),
        };
        for &index in items {
            let cmd = &commands[index];
            let first = entry.vertices.len();
            for (start, n) in ranges(cmd) {
                entry
                    .vertices
                    .extend(verts[start..start + n].iter().map(|&vertex| Local {
                        vertex,
                        edge: [0.; 2],
                    }));
            }
            let first_index = entry.indices.len() as u32;
            let fans: Vec<_> = fans(cmd).collect();
            for &(base, n) in &fans {
                let hub = (first + base) as u32;
                for rim in 1..n.saturating_sub(1) as u32 {
                    entry
                        .indices
                        .extend_from_slice(&[hub, hub + rim, hub + rim + 1]);
                }
            }
            let joined = join(cmd);
            if let Some((fill_count, strip_count)) = joined {
                let base = (first + fill_count) as u32;
                for i in 0..(strip_count - 2) as u32 {
                    let v = base + i;
                    // Triangle strips reverse their winding every other triangle.
                    let tri = if i % 2 == 0 {
                        [v, v + 1, v + 2]
                    } else {
                        [v + 1, v, v + 2]
                    };
                    entry.indices.extend_from_slice(&tri);
                }
            }
            if matches!(cmd.cmd_type, CommandType::ConvexFill { .. }) {
                for (d, &(base, n)) in cmd.drawables.iter().zip(&fans) {
                    // The painter emits an inner fan and a ring of paired
                    // inner/outer samples. Bevels fall back to exact matching.
                    if d.stroke_verts.is_none_or(|(_, len)| len != 2 * (n + 1)) || n == 0 {
                        continue;
                    }
                    let start = first + base;
                    for i in 0..=n {
                        let a = start + n + 2 * i;
                        let p = entry.vertices[a].vertex;
                        let q = entry.vertices[a + 1].vertex;
                        let edge = [(p.x - q.x) * 0.5, (p.y - q.y) * 0.5];
                        entry.vertices[a].edge = edge;
                        entry.vertices[a + 1].edge = [-edge[0], -edge[1]];
                        if i < n && entry.vertices[start + i].vertex == p {
                            entry.vertices[start + i].edge = edge;
                        }
                    }
                }
            }
            entry.slots.push(Slot {
                vertices: first..entry.vertices.len(),
                first_index,
                fans,
                joined,
            });
        }
        entry
    }
    fn classify(
        &self,
        slot: &Slot,
        cmd: &Command,
        verts: &[Vertex],
        motion: &Motion,
    ) -> Option<bool> {
        if join(cmd) != slot.joined || !fans(cmd).eq(slot.fans.iter().copied()) {
            return None;
        }
        let mut old = &self.vertices[slot.vertices.clone()];
        let mut exact = true;
        for (start, n) in ranges(cmd) {
            let (head, rest) = old.split_at_checked(n)?;
            for (a, b) in head.iter().zip(&verts[start..start + n]) {
                if a.vertex.u != b.u || a.vertex.v != b.v {
                    return None;
                }
                exact &= motion.matches(a, b);
            }
            old = rest;
        }
        old.is_empty().then_some(exact)
    }
}

impl Entry {
    fn upload(&mut self, device: &wgpu::Device, stats: &mut SubtreeStats) -> wgpu::Buffer {
        let mesh = &self.mesh;
        let size = mesh.bytes();
        self.buffer
            .get_or_insert_with(|| {
                let mut data = Vec::with_capacity(size);
                data.extend_from_slice(rgb::bytemuck::cast_slice(&mesh.glyphs));
                for v in mesh.vertices.iter() {
                    data.extend_from_slice(rgb::bytemuck::bytes_of(&v.vertex));
                    data.extend_from_slice(rgb::bytemuck::bytes_of(&v.edge));
                }
                data.extend_from_slice(rgb::bytemuck::cast_slice(&mesh.indices));
                data.extend_from_slice(rgb::bytemuck::cast_slice(&mesh.colors));
                stats.geometry_bytes += size as u64;
                stats.builds += 1;
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("XRack subtree geometry"),
                    contents: &data,
                    usage: wgpu::BufferUsages::VERTEX
                        | if mesh.glyphs.is_empty() {
                            wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST
                        } else {
                            wgpu::BufferUsages::COPY_DST
                        },
                })
            })
            .clone()
    }
}

impl Cache {
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        commands: &mut [Command],
        verts: &[Vertex],
        frame: u64,
    ) -> Option<Plan> {
        self.admission.observe(self.entries.len(), self.bytes);
        if !self.entries.is_empty() {
            let lifetime = self.admission.lifetime();
            self.entries.retain(|_, e| {
                let age = frame.wrapping_sub(e.last);
                if age <= lifetime {
                    return true;
                }
                self.stats.pressure_evictions += u64::from(age <= IDLE_FLUSHES);
                self.bytes -= e.bytes();
                false
            });
            self.stats.resident_bytes = self.bytes as u64;
        }
        if !commands.iter().any(|c| c.batch.is_some()) {
            return None;
        }
        let mut plan = Plan::default();
        let commands_len = commands.len();
        let mut roots: HashMap<u64, (Arc<BatchRoot>, Vec<usize>)> = HashMap::new();
        for (i, cmd) in commands.iter_mut().enumerate() {
            let Some(root) = cmd.batch.take() else {
                continue;
            };
            if let Some(fills) = &root.frozen {
                if plan.bindings.is_empty() {
                    plan.bindings.resize(commands_len, None);
                }
                let indexed = matches!(&cmd.cmd_type, CommandType::Triangles { params } if params.indexed_mesh);
                let binding = self.replay(device, &root, fills, frame, &mut plan, indexed);
                plan.bindings[i] = Some(binding);
                cmd.batch = Some(root);
                continue;
            }
            if !supported(cmd) || !valid(root.transform) || ranges(cmd).next().is_none() {
                continue;
            }
            let key = root.key;
            if roots.len() >= MAX_ROOTS && !roots.contains_key(&key) {
                continue;
            }
            let group = roots
                .entry(key)
                .or_insert_with(|| (root.clone(), Vec::new()));
            if Arc::ptr_eq(&group.0, &root) && group.1.len() < MAX_DRAWS {
                group.1.push(i);
            }
        }
        for (key, (root, items)) in roots {
            let size = items
                .iter()
                .flat_map(|&i| ranges(&commands[i]))
                .map(|(_, n)| n)
                .sum::<usize>();
            if !(8..=MAX_VERTICES).contains(&size) {
                continue;
            }
            if self.admission.defer_stream(size) && !self.entries.contains_key(&key) {
                self.stats.admission_deferrals += 1;
                self.stats.streamed_draws += items.len() as u64;
                continue;
            }
            let mut hits = 0;
            if let Some(entry) = self.entries.get_mut(&key) {
                entry.last = frame;
                let motion = Motion::new(entry.base, root.transform);
                let mut matrix = None;
                let mut binding = None;
                for (&index, slot) in items.iter().zip(0..entry.slots.len()) {
                    let cmd = &mut commands[index];
                    let Some(exact) = entry.classify(&entry.slots[slot], cmd, verts, &motion)
                    else {
                        continue;
                    };
                    let buffer = binding.get_or_insert_with(|| {
                        if plan.bindings.is_empty() {
                            plan.bindings.resize(commands_len, None);
                        }
                        entry.upload(device, &mut self.stats)
                    });
                    let slot = &entry.slots[slot];
                    let joined = slot
                        .joined
                        .map(|(fill, strip)| 3 * ((fill - 2) + (strip - 2)) as u32);
                    if joined.is_some() {
                        self.stats.joined_draws += 1;
                    }
                    let (instance, positions, mut cursor) = if exact {
                        let offset = *matrix.get_or_insert_with(|| {
                            let offset = plan.stream.len() as u64 * 16;
                            plan.stream.extend_from_slice(&motion.instance());
                            self.stats.transform_bytes += 32;
                            offset
                        });
                        (offset, None, slot.vertices.start)
                    } else {
                        // Reuse UVs and topology even when tessellation assigns
                        // a slightly different position on an antialiased edge.
                        // Pack two XY pairs into each dynamic arena element.
                        let base = plan.stream.len();
                        let count = slot.vertices.len();
                        if count == 0 {
                            continue;
                        }
                        plan.stream
                            .resize(base + count.div_ceil(2), Vertex::default());
                        let packed: &mut [[f32; 2]] =
                            rgb::bytemuck::cast_slice_mut(&mut plan.stream[base..]);
                        let mut i = 0;
                        for (start, n) in ranges(cmd) {
                            for v in &verts[start..start + n] {
                                packed[i] = [v.x, v.y];
                                i += 1;
                            }
                        }
                        self.stats.position_bytes += (plan.stream.len() - base) as u64 * 16;
                        self.stats.position_draws += 1;
                        (base as u64 * 16, Some(slot.vertices.start as u32), 0)
                    };
                    rewrite(cmd, |_, n| {
                        let start = cursor;
                        cursor += n;
                        start
                    });
                    cmd.batch = Some(root.clone());
                    plan.bindings[index] = Some(Binding {
                        shader: None,
                        buffer: buffer.clone(),
                        index_base: (entry.vertices.len() * std::mem::size_of::<Local>()) as u64,
                        first_index: slot.first_index,
                        instance,
                        positions,
                        color_base: None,
                        overlay: None,
                        joined,
                    });
                    hits += 1;
                }
            }
            self.stats.reused_draws += hits as u64;
            self.stats.streamed_draws += (items.len() - hits) as u64;
            if hits == 0 && (self.entries.len() < MAX_ROOTS || self.entries.contains_key(&key)) {
                if let Some(old) = self.entries.remove(&key) {
                    self.bytes -= old.bytes();
                }
                let entry = Entry {
                    hot: None,
                    overlaid: None,
                    mesh: Arc::new(Mesh::capture(&root, commands, &items, verts)),
                    last: frame,
                    buffer: None,
                };
                if self.bytes + entry.bytes() <= MAX_BYTES {
                    self.bytes += entry.bytes();
                    self.entries.insert(key, entry);
                }
            }
        }
        self.stats.resident_bytes = self.bytes as u64;
        if plan.bindings.is_empty() {
            return None;
        }
        // Compact the live stream without changing draw order. Keep instance
        // starts aligned even if a retained path occupied an odd vertex count.
        for cmd in commands.iter_mut().filter(|cmd| cmd.batch.is_none()) {
            let alignment = match &cmd.cmd_type {
                CommandType::Triangles { params } if params.atlas_instances => 3,
                CommandType::Triangles { params } if params.glyph_instances => 2,
                _ => 1,
            };
            rewrite(cmd, |start, n| {
                while !plan.stream.len().is_multiple_of(alignment) {
                    plan.stream.push(Vertex::default());
                }
                let first = plan.stream.len();
                plan.stream.extend_from_slice(&verts[start..start + n]);
                first
            });
        }
        Some(plan)
    }
}

/// Immutable, painter-ordered geometry. Queued frames can outlive the UI cache.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct FrozenMesh(Arc<Mesh>, Option<super::IndexedShader>);

impl FrozenMesh {
    pub(super) fn with_shader(&self, shader: Option<super::IndexedShader>) -> Self {
        Self(self.0.clone(), shader)
    }
    pub(super) fn index_count(&self) -> usize {
        self.0.indices.len()
    }
    // Reuse the resident subtree layout: local vertices, u32 indices and
    // per-vertex premultiplied colors in a single device buffer.
    pub(super) fn indexed(
        vertices: impl ExactSizeIterator<Item = ([f32; 2], [f32; 2], crate::Color)>,
        indices: Arc<Vec<u32>>,
    ) -> Option<Self> {
        let count = vertices.len();
        if indices.is_empty()
            || !indices.len().is_multiple_of(3)
            || count
                .saturating_mul(40)
                .saturating_add(indices.len().saturating_mul(4))
                > 128 * 1024 * 1024
            || indices.iter().any(|&i| i as usize >= count)
        {
            return None;
        }
        let mut packed = Vec::with_capacity(count);
        let mut colors = Vec::with_capacity(count);
        for ([x, y], [u, v], color) in vertices {
            if ![x, y, u, v].into_iter().all(f32::is_finite) {
                return None;
            }
            packed.push(Local {
                vertex: Vertex::new(x, y, u, v),
                edge: [0.; 2],
            });
            colors.push(color.premultiplied().to_array());
        }
        (packed.len() == count).then(|| {
            Self(
                Arc::new(Mesh {
                    base: Transform2D::identity(),
                    vertices: Stream::Shared(Arc::new(packed)),
                    colors: Stream::Shared(Arc::new(colors)),
                    indices: Stream::Shared(indices),
                    slots: Vec::new(),
                    delta: None,
                    glyphs: Vec::new(),
                }),
                None,
            )
        })
    }

    pub(super) fn indexed_key(&self) -> u64 {
        // Cache::replay also checks Arc identity. Its entry owns the Arc for
        // as long as the key is resident, including across dropped frames.
        Arc::as_ptr(&self.0) as usize as u64
    }

    pub fn bytes(&self) -> usize {
        self.0.bytes()
    }
}

/// Only consume the commands produced inside this particular paint scope.
#[doc(hidden)]
#[derive(Debug)]
pub struct FillMarker {
    first: usize,
    root: Arc<BatchRoot>,
}

impl crate::Canvas<super::WGPURenderer> {
    /// A moving draw must never carry a screen-fixed scissor across a boundary.
    #[doc(hidden)]
    pub fn fill_marker(&self, bounds: [f32; 4]) -> Option<FillMarker> {
        Some(FillMarker {
            first: self.unclipped_marker(bounds)?,
            root: self.batch_root.clone()?,
        })
    }

    /// Position of the next command if the entire run is inside the scissor.
    #[doc(hidden)]
    pub fn unclipped_marker(&self, [x, y, w, h]: [f32; 4]) -> Option<usize> {
        let state = self.state();
        let clip = state
            .scissor
            .as_rect(self.width() as f32, self.height() as f32)?;
        if self.current_render_target != crate::RenderTarget::Screen
            || self.commands_suppressed()
            || self.device_pixel_coverage
            || !self.clip_stack.is_empty()
            || state.alpha != 1.
            || state.composite_operation != Default::default()
            || state.shadow_color.a != 0.
            || !matches!(self.device_px_ratio, 1. | 2.)
            || x < clip.x
            || y < clip.y
            || x + w > clip.x + clip.w
            || y + h > clip.y + clip.h
            || x < 0.
            || y < 0.
            || x + w > self.width() as f32
            || y + h > self.height() as f32
        {
            return None;
        }
        Some(self.commands.len())
    }

    /// Capture actual painter output, not a second tessellator. Reject the
    /// entire run on any resource, clip, blend or nested-root boundary.
    #[doc(hidden)]
    pub fn freeze_fills(&self, marker: FillMarker) -> Option<FrozenMesh> {
        let commands = self.commands.get(marker.first..)?;
        if !(4..=MAX_VERTICES / 14).contains(&commands.len()) {
            return None;
        }
        let mut colors = Vec::with_capacity(commands.len() * 14);
        for cmd in commands {
            let CommandType::ConvexFill { params } = &cmd.cmd_type else {
                return None;
            };
            if !Arc::ptr_eq(cmd.batch.as_ref()?, &marker.root)
                || cmd.clip_active
                || cmd.composite_operation != Default::default()
                || cmd.image.is_some()
                || cmd.triangles_verts.is_some()
                || !matches!(params.shader_type, super::ShaderType::FillColor)
                || params.glyph_texture_type != 0
                || params.clip.is_some()
                || params.clip_mask.is_some()
                || params.stroke_mult != 1.
                || params.stroke_thr != -1.
                || params.scissor_mat != [0.; 12]
                || params.scissor_ext != [1.; 2]
                || join(cmd) != Some((4, 10))
            {
                return None;
            }
            colors.extend([params.inner_col; 14]);
        }
        let items: Vec<_> = (0..commands.len()).collect();
        let mut mesh = Mesh::capture(&marker.root, commands, &items, &self.verts);
        // A canonical box has four miters and no bevel. Its inner fan and
        // feather share the very same corner positions.
        let half = self.coverage_fringe() * 0.5;
        if mesh
            .vertices
            .iter()
            .any(|v| v.edge[0].abs() != half || v.edge[1].abs() != half)
        {
            return None;
        }
        // Retain the original feather indices for individual edits. Build
        // a second, short range of fan indices for integral replay only.
        // Moving each inner corner by -edge gives the hard box at the
        // midpoint of the original inner/outer samples.
        for slot in &mesh.slots {
            let corners = &mesh.vertices[slot.vertices.start..slot.vertices.start + 4];
            let points = |i: usize| {
                let corner = corners[i % 4];
                (
                    corner.vertex.x - corner.edge[0],
                    corner.vertex.y - corner.edge[1],
                )
            };
            for (i, corner) in corners.iter().enumerate() {
                let (x, y) = points(i);
                let (nx, ny) = points(i + 1);
                let (ox, oy) = points(i + 2);
                if x.fract() != 0.
                    || y.fract() != 0.
                    || x == ox
                    || y == oy
                    || (x != nx && y != ny)
                    || corner.vertex.u != 0.5
                    || corner.vertex.v != 1.
                {
                    return None;
                }
            }
            let first = slot.first_index as usize;
            mesh.indices.extend_from_within(first..first + 6);
        }
        mesh.colors = Stream::Local(colors);
        Some(FrozenMesh(Arc::new(mesh), None))
    }

    #[doc(hidden)]
    pub fn replay_fills(&mut self, marker: FillMarker, fills: &FrozenMesh) {
        let mut command = Command::new(CommandType::ConvexFill {
            params: super::super::Params {
                shader_type: super::ShaderType::FillColor,
                ..Default::default()
            },
        });
        command.batch = Some(Arc::new(BatchRoot {
            key: marker.root.key,
            transform: marker.root.transform,
            frozen: Some(fills.clone()),
        }));
        self.commands.push(command);
    }
}

impl Cache {
    fn replay(
        &mut self,
        device: &wgpu::Device,
        root: &BatchRoot,
        fills: &FrozenMesh,
        frame: u64,
        plan: &mut Plan,
        indexed: bool,
    ) -> Binding {
        let before = self.stats.geometry_bytes;
        let mesh = &fills.0;
        // Only a buffer not yet bound by this frame can be patched. Compare
        // against the last encoded snapshot, not the last frame produced by UI.
        if indexed
            && let Some(old) = self.entries.get_mut(&root.key)
            && old.last != frame
            && !Arc::ptr_eq(&old.mesh, mesh)
            && old.glyphs.is_empty()
            && old.slots.is_empty()
            && old.vertices.len() == mesh.vertices.len()
            && old.indices.len() == mesh.indices.len()
            && old.colors.len() == mesh.colors.len()
            && let Some(target) = &old.buffer
        {
            let edits = mesh
                .delta
                .as_deref()
                .filter(|delta| std::ptr::eq(delta.base.as_ptr(), Arc::as_ptr(&old.mesh)));
            let mut offset = 0;
            for (before, after) in [
                (
                    rgb::bytemuck::cast_slice::<_, u8>(&old.vertices),
                    rgb::bytemuck::cast_slice::<_, u8>(&mesh.vertices),
                ),
                (
                    rgb::bytemuck::cast_slice(&old.indices),
                    rgb::bytemuck::cast_slice(&mesh.indices),
                ),
                (
                    rgb::bytemuck::cast_slice(&old.colors),
                    rgb::bytemuck::cast_slice(&mesh.colors),
                ),
            ] {
                if let Some(edits) = edits {
                    for span in edits.dirty.intervals() {
                        let start = span.start.max(offset);
                        let end = span.end.min(offset + after.len());
                        if start < end {
                            let local = (start - offset)..(end - offset);
                            plan.diff_mesh(
                                target,
                                start,
                                &before[local.clone()],
                                &after[local],
                                &mut self.stats,
                            );
                        }
                    }
                } else {
                    // A skipped submission, eviction or another mesh of the
                    // same family can leave a different version resident.
                    plan.diff_mesh(target, offset, before, after, &mut self.stats);
                }
                offset += after.len();
            }
            old.mesh = mesh.clone();
        }
        let mut overlay = None;
        // Compare with the mesh actually seen by the encoder. Intermediate
        // UI snapshots may have been dropped before reaching this worker.
        if !mesh.glyphs.is_empty()
            && let Some(old) = self.entries.get_mut(&root.key)
            && old.last != frame
            && !Arc::ptr_eq(&old.mesh, mesh)
            && old.glyphs.len() == mesh.glyphs.len()
            && let Some(buffer) = &old.buffer
        {
            // For repeat edits of the same slot, the mapped stream is
            // already bound for placement. Reuse it instead of opening a
            // copy pass. An undo can draw the original bytes immediately.
            // Weak retains the allocation identity, never the vertex data.
            // A skipped packet or a streamed overlay may leave an older base.
            let mut combined;
            let full = 0..mesh.glyphs.len();
            let intervals = if let Some(delta) = &mesh.delta
                && std::ptr::eq(delta.base.as_ptr(), Arc::as_ptr(&old.mesh))
            {
                self.stats.incremental_runs += 1;
                delta.dirty.intervals()
            } else if let (Some(delta), Some(last), Some(slot)) =
                (&mesh.delta, &old.overlaid, old.hot)
                && delta.base.ptr_eq(last)
            {
                // The previous draw replaced one slot on the fly. Include
                // that slot when comparing against the resident GPU buffer.
                combined = delta.dirty.clone();
                combined.mark(slot..slot + 1);
                self.stats.incremental_runs += 1;
                combined.intervals()
            } else {
                std::slice::from_ref(&full)
            };
            self.stats.compared_glyphs += intervals.iter().map(|r| r.len() as u64).sum::<u64>();
            if let Some(slot) = old.hot
                && old.overlaid.is_none()
                && old.glyphs[slot] != mesh.glyphs[slot]
                && intervals.iter().all(|range| {
                    range
                        .clone()
                        .all(|i| i == slot || old.glyphs[i] == mesh.glyphs[i])
                })
            {
                overlay = Some((slot as u32, plan.stream.len() as u64 * 16));
                plan.stream.extend_from_slice(&mesh.glyphs[slot]);
                self.stats.streamed_glyphs += 1;
                old.overlaid = Some(Arc::downgrade(mesh));
            } else {
                let first = plan.patches.len();
                for span in intervals {
                    plan.diff_glyphs(buffer, &old.glyphs, mesh, span.clone(), &mut self.stats);
                }
                old.hot = match &plan.patches[first..] {
                    [p] if p.range.len() == 1 => Some(p.range.start),
                    [] => old.hot,
                    _ => None,
                };
                old.mesh = mesh.clone();
                old.overlaid = None;
            }
        }
        if overlay.is_none()
            && self
                .entries
                .get(&root.key)
                .is_some_and(|e| !Arc::ptr_eq(&e.mesh, mesh))
            && let Some(stale) = self.entries.remove(&root.key)
        {
            self.bytes -= stale.bytes();
        }
        // An oversized custom mesh can be drawn without evicting the entire
        // resident cache or letting the cache grow beyond its byte budget.
        let defer = mesh.bytes() <= MAX_BYTES
            && self.bytes + mesh.bytes() > MAX_BYTES
            && !self.entries.contains_key(&root.key)
            && self.admission.defer_mesh(root.key, mesh.bytes(), frame);
        self.stats.admission_deferrals += u64::from(defer);
        let buffer = if mesh.bytes() > MAX_BYTES || defer {
            Entry {
                hot: None,
                overlaid: None,
                mesh: mesh.clone(),
                last: frame,
                buffer: None,
            }
            .upload(device, &mut self.stats)
        } else {
            // The in-flight packet owns the mesh even if its slot was evicted.
            // Prefer a reusable slot over repeated transient uploads under pressure.
            if !self.entries.contains_key(&root.key) {
                while self.entries.len() >= MAX_ROOTS || self.bytes + mesh.bytes() > MAX_BYTES {
                    let Some((&victim, _)) = self.entries.iter().min_by_key(|(_, e)| e.last) else {
                        break;
                    };
                    if let Some(old) = self.entries.remove(&victim) {
                        self.bytes -= old.bytes();
                    }
                }
            }
            let entry = self.entries.entry(root.key).or_insert_with(|| {
                self.bytes += mesh.bytes();
                Entry {
                    hot: None,
                    overlaid: None,
                    mesh: mesh.clone(),
                    last: frame,
                    buffer: None,
                }
            });
            entry.last = frame;
            entry.upload(device, &mut self.stats)
        };
        let instance = plan.stream.len() as u64 * 16;
        let compact = !indexed && !mesh.colors.is_empty() && !mesh.slots.is_empty();
        let index_base = if mesh.glyphs.is_empty() {
            let mut motion = Motion::new(mesh.base, root.transform);
            if compact {
                motion.fringe = -1.;
            }
            plan.stream.extend_from_slice(&motion.instance());
            (mesh.vertices.len() * std::mem::size_of::<Local>()) as u64
        } else {
            // Four strip corners consume the same translation per vertex.
            let [_, _, _, _, x, y] = root.transform.0;
            plan.stream.extend_from_slice(&[Vertex::new(x, y, x, y); 2]);
            buffer.size()
        };
        let solid = !mesh.colors.is_empty();
        if indexed {
            let bytes = self.stats.geometry_bytes - before;
            self.stats.mesh_draws += 1;
            self.stats.mesh_uploads += u64::from(bytes != 0);
            self.stats.mesh_bytes += bytes;
            self.stats.reused_draws += 1;
        } else if solid {
            let count = mesh.slots.len() as u64;
            self.stats.compact_fills += count;
            self.stats.replayed_roots += 1;
            self.stats.replayed_fills += count;
            self.stats.reused_draws += count;
            self.stats.joined_draws += count;
        } else {
            self.stats.replayed_runs += 1;
            self.stats.reused_draws += 1;
        }
        self.stats.transform_bytes += 32;
        let index_count = if compact {
            mesh.slots.len() * 6
        } else {
            mesh.indices.len()
        };
        Binding {
            buffer,
            shader: fills.1.clone(),
            index_base,
            first_index: (mesh.indices.len() - index_count) as u32,
            instance,
            positions: None,
            overlay,
            color_base: solid.then_some(index_base + mesh.indices.len() as u64 * 4),
            joined: solid.then_some(index_count as u32),
        }
    }
}

/// A single atlas draw in its original order. No texture or live UI handle
/// crosses into the mesh. The owner has to renew its atlas lease on replay.
#[derive(Debug)]
#[doc(hidden)]
pub struct FrozenQuads {
    mesh: FrozenMesh,
    params: super::super::Params,
    texture: crate::paint::GlyphTexture,
    labels: Vec<Range<usize>>,
}

impl FrozenQuads {
    pub fn atlas(&self) -> Option<crate::ImageId> {
        self.texture.image_id()
    }

    pub fn bytes(&self) -> usize {
        self.mesh.bytes()
    }

    /// A point inside each tile, used once to track atlas reclamation.
    pub fn tile_centers(&self) -> impl Iterator<Item = [f32; 2]> + '_ {
        let mesh = &self.mesh.0;
        mesh.vertices
            .as_chunks::<6>()
            .0
            .iter()
            .map(|v| [v[0].vertex, v[1].vertex])
            .chain(mesh.glyphs.iter().copied())
            .filter(|[a, b]| a.x != b.x && a.y != b.y)
            .map(|[a, b]| [(a.u + b.u) * 0.5, (a.v + b.v) * 0.5])
    }
}

impl crate::Canvas<super::WGPURenderer> {
    /// Capture a completed textured batch only. Mask preparation, render
    /// target switches, screen-relative clipping and filters are barriers.
    #[doc(hidden)]
    pub fn freeze_quads(&self, start: usize, glyphs: bool) -> Option<FrozenQuads> {
        use crate::paint::GlyphTexture;
        let [cmd] = self.commands.get(start..)? else {
            return None;
        };
        let CommandType::Triangles { mut params } = cmd.cmd_type else {
            return None;
        };
        if !matches!(
            (glyphs, cmd.glyph_texture),
            (true, GlyphTexture::AlphaMask(_)) | (false, GlyphTexture::ColorTexture(_))
        ) || cmd.clip_active
            || cmd.composite_operation != Default::default()
            || cmd.image.is_some()
            || cmd.batch.is_some()
            || params.atlas_instances
            || !matches!(params.shader_type, super::ShaderType::FillColor)
            || params.clip.is_some()
            || params.clip_mask.is_some()
            || params.scissor_mat != [0.; 12]
            || params.scissor_ext != [1.; 2]
        {
            return None;
        }
        let mut expanded = Vec::new();
        let source = if let Some(batch) = &cmd.quads {
            if batch.quads.len() > MAX_VERTICES / 6 {
                return None;
            }
            crate::QuadBatch::append(&mut expanded, &batch.quads, &batch.swapped, batch.transform);
            expanded.as_slice()
        } else {
            let (offset, len) = cmd.triangles_verts?;
            let data = self.verts.get(offset..offset + len)?;
            if !params.glyph_instances {
                data
            } else {
                if !len.is_multiple_of(2) || len > MAX_VERTICES / 3 {
                    return None;
                }
                for &[a, b] in data.as_chunks::<2>().0 {
                    let tr = Vertex::new(b.x, a.y, b.u, a.v);
                    let bl = Vertex::new(a.x, b.y, a.u, b.v);
                    expanded.extend_from_slice(&[a, b, tr, a, bl, b]);
                }
                expanded.as_slice()
            }
        };
        if !(6..=MAX_VERTICES).contains(&source.len())
            || !source.len().is_multiple_of(6)
            || source.iter().any(|v| !v.x.is_finite() || !v.y.is_finite())
        {
            return None;
        }
        params.glyph_instances = false;
        let vertices = source
            .iter()
            .map(|&vertex| Local {
                vertex,
                edge: [0.; 2],
            })
            .collect();
        let mesh = FrozenMesh(
            Arc::new(Mesh {
                base: Transform2D::identity(),
                delta: None,
                glyphs: Vec::new(),
                vertices: Stream::Local(vertices),
                colors: Stream::Local(vec![]),
                slots: vec![],
                indices: Stream::Local(vec![]),
            }),
            None,
        );
        Some(FrozenQuads {
            mesh,
            params,
            texture: cmd.glyph_texture,
            labels: vec![],
        })
    }

    #[doc(hidden)]
    pub fn replay_quads(&mut self, run: &FrozenQuads, key: u64, offset: [f32; 2]) {
        debug_assert!(run.atlas().and_then(|id| self.images.get(id)).is_some());
        let mut cmd = Command::new(CommandType::Triangles { params: run.params });
        cmd.glyph_texture = run.texture;
        let mesh = &run.mesh.0;
        cmd.triangles_verts = Some((0, mesh.vertices.len() + 2 * mesh.glyphs.len()));
        cmd.batch = Some(Arc::new(BatchRoot {
            key,
            transform: Transform2D::translation(offset[0], offset[1]),
            frozen: Some(run.mesh.clone()),
        }));
        self.commands.push(cmd);
    }
}

// Each slot stores top-left and bottom-right with their atlas coordinates.
// Empty slots are zero-area strips. Slack lets a label grow without moving
// the other labels or rewriting their UVs.
const GLYPH_BYTES: usize = std::mem::size_of::<[Vertex; 2]>();

struct MeshPatch {
    target: wgpu::Buffer,
    offset: u64,
    bytes: Vec<u8>,
}
impl Plan {
    fn diff_mesh(
        &mut self,
        target: &wgpu::Buffer,
        base: usize,
        old: &[u8],
        new: &[u8],
        stats: &mut SubtreeStats,
    ) {
        mesh_updates::changed_words(old, new, |range| {
            stats.mesh_patch_bytes += range.len() as u64;
            stats.mesh_writes += 1;
            self.mesh_patches.push(MeshPatch {
                target: target.clone(),
                offset: (base + range.start) as u64,
                bytes: new[range].to_vec(),
            });
        });
    }
}

struct Patch {
    target: wgpu::Buffer,
    mesh: Arc<Mesh>,
    range: Range<usize>,
}

impl Plan {
    fn diff_glyphs(
        &mut self,
        buffer: &wgpu::Buffer,
        previous: &[[Vertex; 2]],
        mesh: &Arc<Mesh>,
        span: Range<usize>,
        stats: &mut SubtreeStats,
    ) {
        let mut index = span.start;
        while index < span.end {
            if previous[index] == mesh.glyphs[index] {
                index += 1;
                continue;
            }
            let start = index;
            index += 1;
            while index < span.end && previous[index] != mesh.glyphs[index] {
                index += 1;
            }
            stats.patched_glyphs += (index - start) as u64;
            stats.glyph_patch_bytes += ((index - start) * GLYPH_BYTES) as u64;
            stats.glyph_writes += 1;
            self.patches.push(Patch {
                target: buffer.clone(),
                mesh: mesh.clone(),
                range: start..index,
            });
        }
    }

    // The copies precede this frame's draws in the same command buffer.
    // A window packet still waiting for the worker owns its own CPU snapshot.
    pub(super) fn encode_patches(
        &self,
        belt: &mut wgpu::util::StagingBelt,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        for patch in &self.mesh_patches {
            if let Some(size) = wgpu::BufferSize::new(patch.bytes.len() as u64) {
                belt.write_buffer(encoder, &patch.target, patch.offset, size)
                    .copy_from_slice(&patch.bytes);
            }
        }
        // Use a single mapped allocation for a scatter update. Keep the
        // destination ranges separate so unchanged slots are never uploaded.
        if self.patches.len() > 1 {
            let total = self
                .patches
                .iter()
                .map(|p| p.range.len() as u64 * GLYPH_BYTES as u64)
                .sum::<u64>();
            if total <= super::STAGING_CHUNK_BYTES
                && let (Some(size), Some(align)) = (
                    wgpu::BufferSize::new(total),
                    wgpu::BufferSize::new(wgpu::COPY_BUFFER_ALIGNMENT),
                )
            {
                let staging = belt.allocate(size, align);
                if let Ok(mut bytes) = staging.get_mapped_range_mut() {
                    let mut cursor = 0;
                    for patch in &self.patches {
                        let data =
                            rgb::bytemuck::cast_slice(&patch.mesh.glyphs[patch.range.clone()]);
                        bytes
                            .slice(cursor..cursor + data.len())
                            .copy_from_slice(data);
                        encoder.copy_buffer_to_buffer(
                            staging.buffer(),
                            staging.offset() + cursor as u64,
                            &patch.target,
                            (patch.range.start * GLYPH_BYTES) as u64,
                            data.len() as u64,
                        );
                        cursor += data.len();
                    }
                    return;
                }
            }
        }
        for patch in &self.patches {
            let data = rgb::bytemuck::cast_slice(&patch.mesh.glyphs[patch.range.clone()]);
            if let Some(size) = wgpu::BufferSize::new(data.len() as u64) {
                belt.write_buffer(
                    encoder,
                    &patch.target,
                    (patch.range.start * GLYPH_BYTES) as u64,
                    size,
                )
                .copy_from_slice(data);
            }
        }
    }
}

impl FrozenQuads {
    /// The ends come from the actual mask builder after shaping and clipping.
    /// Never infer a glyph count from the number of characters.
    pub fn index_labels(&mut self, ends: &[usize]) -> bool {
        if !matches!(self.texture, crate::paint::GlyphTexture::AlphaMask(_))
            || !self.labels.is_empty()
        {
            return false;
        }
        let quads = self.mesh.0.vertices.as_chunks::<6>().0;
        if ends.last() != Some(&quads.len()) || ends.windows(2).any(|w| w[0] > w[1]) {
            return false;
        }
        let mut glyphs = Vec::with_capacity(quads.len() + 2 * ends.len());
        let mut first = 0;
        for &end in ends {
            let start = glyphs.len();
            glyphs.extend(quads[first..end].iter().map(|q| [q[0].vertex, q[1].vertex]));
            glyphs.extend([[Vertex::default(); 2]; 2]);
            self.labels.push(start..glyphs.len());
            first = end;
        }
        let mesh = Arc::make_mut(&mut self.mesh.0);
        mesh.vertices = Stream::Local(Vec::new());
        mesh.glyphs = glyphs;
        self.params.glyph_instances = true;
        true
    }

    /// Restore the original run's coordinate system before comparing slots.
    /// Extra quads may consume local padding, never a neighbor's allocation.
    pub fn replace_label(
        &mut self,
        label: usize,
        quads: &[crate::Quad],
        dpi: f32,
        offset: [f32; 2],
    ) -> bool {
        let Some(range) = self.labels.get(label) else {
            return false;
        };
        if quads.len() > range.len() {
            return false;
        }
        let shared = &mut self.mesh.0;
        if Arc::get_mut(shared).is_none() {
            let base = Arc::downgrade(shared);
            Arc::make_mut(shared).delta = Some(Box::new(MeshDelta {
                base,
                dirty: Default::default(),
            }));
        }
        let mesh = Arc::make_mut(shared);
        let slots = &mut mesh.glyphs[range.clone()];
        let vertices = quads
            .iter()
            .map(|q| {
                [
                    Vertex::new(q.x0 * dpi - offset[0], q.y0 * dpi - offset[1], q.s0, q.t0),
                    Vertex::new(q.x1 * dpi - offset[0], q.y1 * dpi - offset[1], q.s1, q.t1),
                ]
            })
            .chain(std::iter::repeat([Vertex::default(); 2]));
        for (i, (dst, next)) in slots.iter_mut().zip(vertices).enumerate() {
            if *dst != next {
                *dst = next;
                if let Some(delta) = &mut mesh.delta {
                    let index = range.start + i;
                    delta.dirty.mark(index..index + 1);
                }
            }
        }
        true
    }
}
