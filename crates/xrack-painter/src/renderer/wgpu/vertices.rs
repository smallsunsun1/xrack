//! Retain repeated glyph-bearing vertex streams, independent of paint uniforms.
//! Never assume a flushed command buffer has already reached the GPU.
use super::super::Command;
use wgpu::util::DeviceExt;

const LIMIT: usize = 1024 * 1024;
const HISTORY: usize = 3;

#[derive(Default, Debug)]
pub(super) struct Cache {
    entries: Vec<Entry>,
    page: ScrollPage,
    hits: u64,
    saved: u64,
    // Admission hints only. Never reuse a buffer without comparing all bytes.
    recent: [[u64; 4]; HISTORY],
}
#[derive(Debug)]
struct Entry {
    bytes: Vec<u8>,
    buffer: Option<wgpu::Buffer>,
    last: u64,
}

impl Cache {
    pub(super) fn stats(&self) -> (u64, u64) {
        (self.hits, self.saved)
    }

    pub(super) fn resolve(
        &mut self,
        device: &wgpu::Device,
        commands: &[Command],
        bytes: &[u8],
        frame: u64,
    ) -> Option<wgpu::Buffer> {
        self.entries.retain(|e| frame.wrapping_sub(e.last) <= 30);
        if !(512..=LIMIT).contains(&bytes.len()) {
            return None;
        }
        let word = |i: usize| u64::from_ne_bytes(std::array::from_fn(|n| bytes[i + n]));
        let probe = [
            bytes.len() as u64,
            word(24),
            word(bytes.len() / 2),
            word(bytes.len() - 8),
        ];
        let repeated = self.recent.contains(&probe);
        self.recent.rotate_right(1);
        self.recent[0] = probe;
        if !repeated
            || !commands
                .iter()
                .any(|c| c.glyph_texture.image_id().is_some())
        {
            return None;
        }
        if let Some(e) = self.entries.iter_mut().find(|e| e.bytes == bytes) {
            e.last = frame;
            if let Some(buffer) = &e.buffer {
                self.hits += 1;
                self.saved += bytes.len() as u64;
                return Some(buffer.clone());
            }
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("XRack immutable text vertices"),
                contents: bytes,
                usage: wgpu::BufferUsages::VERTEX,
            });
            e.buffer = Some(buffer.clone());
            return Some(buffer);
        }
        // Recycle CPU storage on a scrolling miss. Avoid allocating a GPU
        // resource for a stream that has never repeated.
        if self.entries.len() < HISTORY {
            self.entries.push(Entry {
                bytes: bytes.to_vec(),
                buffer: None,
                last: frame,
            });
        } else if let Some(old) = self.entries.iter_mut().min_by_key(|e| e.last) {
            old.bytes.clear();
            old.bytes.reserve_exact(bytes.len());
            old.bytes.extend_from_slice(bytes);
            old.buffer = None;
            old.last = frame;
        }
        None
    }
}

// Each block is immutable from creation. A returned command buffer may
// still be waiting for submission when a later frame reuses its runs.
// Initialize new blocks directly to avoid a separate queue transfer.
use crate::renderer::{CommandType, Vertex};
const PAGE_VERTICES: usize = 16384;
const MAX_RUNS: usize = 128;

#[derive(Default, Debug)]
struct ScrollPage {
    vertices: usize,
    runs: fnv::FnvHashMap<[u32; 4], (Vec<Vertex>, wgpu::Buffer)>,
}

pub(super) struct ScrollDraws {
    pub prefix: usize,
    pub draws: Vec<(usize, wgpu::Buffer, u32)>,
}

fn signature(run: &[Vertex]) -> [u32; 4] {
    // A changing value often sits between identical prefixes and suffixes.
    // Probe the UVs of every quad and confirm all vertices before reuse.
    let hash = run.iter().step_by(6).fold(0u64, |h, v| {
        let uv = (u64::from(v.u.to_bits()) << 32) | u64::from(v.v.to_bits());
        h.rotate_left(11).wrapping_add(uv)
    });
    [
        run.len() as u32,
        run[0].x.to_bits(),
        hash as u32,
        (hash >> 32) as u32,
    ]
}

fn translation(old: &[Vertex], new: &[Vertex]) -> Option<u32> {
    let dy = new[0].y - old[0].y;
    if dy.abs() > 16383.
        || dy.fract() != 0.
        || !old
            .iter()
            .zip(new)
            .all(|(a, b)| a.x == b.x && a.y + dy == b.y && a.u == b.u && a.v == b.v)
    {
        return None;
    }
    // Signed device-pixel translation in the low 16 bits of first_instance.
    Some(u32::from(dy as i16 as u16))
}

impl Cache {
    pub(super) fn scroll(
        &mut self,
        device: &wgpu::Device,
        commands: &[Command],
        verts: &[Vertex],
    ) -> Option<ScrollDraws> {
        // Atlas preparation may interleave upload and target commands
        // between lines. The worker packs the actual quad vertices at the
        // end of the arena. Preserve the original command indices and order.
        if verts.len() < 1024 || commands.len() < 3 {
            return None;
        }
        let mut prefix = verts.len();
        let mut other_end = 0;
        let mut count = 0;
        let mut first = commands.len();
        for (index, cmd) in commands.iter().enumerate().rev() {
            if let Some((start, len)) = cmd.triangles_verts {
                if start + len == prefix
                    && count < MAX_RUNS
                    && len > 0
                    && len % 6 == 0
                    && matches!(&cmd.cmd_type,CommandType::Triangles{params} if !params.atlas_instances && !params.glyph_instances)
                    && cmd.glyph_texture.image_id().is_some()
                {
                    first = index;
                    count += 1;
                    prefix = start;
                } else {
                    other_end = other_end.max(start + len);
                }
            }
            for d in &cmd.drawables {
                for (a, b) in [d.stroke_verts, d.fill_verts].into_iter().flatten() {
                    other_end = other_end.max(a + b);
                }
            }
            if other_end >= prefix {
                break;
            }
        }
        // Small runs stream more efficiently in a single staging copy.
        if count < 3
            || other_end > prefix
            || !(1024..=PAGE_VERTICES / 4).contains(&(verts.len() - prefix))
        {
            return None;
        }
        if commands[..first].iter().any(|c| {
            let beyond = |(a, b): (usize, usize)| a + b > prefix;
            c.triangles_verts.is_some_and(beyond)
                || c.drawables
                    .iter()
                    .any(|d| d.stroke_verts.is_some_and(beyond) || d.fill_verts.is_some_and(beyond))
        }) {
            return None;
        }
        let page = &mut self.page;
        if page.vertices + verts.len() - prefix > PAGE_VERTICES || page.runs.len() + count > 512 {
            page.runs.clear();
            page.vertices = 0;
        }
        let mut draws = Vec::with_capacity(count);
        for (index, cmd) in commands.iter().enumerate().skip(first).rev() {
            let Some((start, len)) = cmd.triangles_verts else {
                continue;
            };
            if start < prefix || len == 0 {
                continue;
            }
            let run = &verts[start..start + len];
            let key = signature(run);
            if let Some((old, buffer)) = page.runs.get(&key)
                && let Some(offset) = translation(old, run)
            {
                draws.push((index, buffer.clone(), offset));
                self.hits += 1;
                self.saved += std::mem::size_of_val(run) as u64;
            } else {
                let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("XRack retained glyph run"),
                    usage: wgpu::BufferUsages::VERTEX,
                    contents: rgb::bytemuck::cast_slice(run),
                });
                if page
                    .runs
                    .insert(key, (run.to_vec(), buffer.clone()))
                    .is_none()
                {
                    page.vertices += len;
                }
                draws.push((index, buffer, 0));
            }
        }
        Some(ScrollDraws { prefix, draws })
    }
}
