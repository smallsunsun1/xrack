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

// A scroll page is append-only. A returned command buffer may not yet have
// been submitted, so a wrap allocates another buffer, never overwrites a slot.
// The material, scissor, glyph texture and stencil still come from this frame.
use crate::renderer::{CommandType, Vertex};
const PAGE_VERTICES: usize = 16384;
const MAX_RUNS: usize = 128;

#[derive(Default, Debug)]
struct ScrollPage {
    buffer: Option<wgpu::Buffer>,
    vertices: Vec<Vertex>,
    runs: std::collections::HashMap<[u32;4],(usize,usize)>,
}

pub(super) struct ScrollDraws {
    pub first: usize,
    pub prefix: usize,
    pub buffer: wgpu::Buffer,
    pub draws: Vec<(u32,u32)>,
}

fn signature(run: &[Vertex]) -> [u32;4] {
    let last=run[run.len()-1];
    [run.len() as u32,run[0].x.to_bits(),last.u.to_bits()^run[run.len()-7].u.to_bits().rotate_left(11),last.v.to_bits()^run[run.len()-7].v.to_bits().rotate_left(13)]
}

fn translation(old: &[Vertex], new: &[Vertex]) -> Option<u32> {
    let dy=new[0].y-old[0].y;
    if dy.abs()>16383. || dy.fract()!=0. || !old.iter().zip(new).all(|(a,b)|
        a.x==b.x && a.y+dy==b.y && a.u==b.u && a.v==b.v) {return None}
    // Signed device-pixel translation in the low 16 bits of first_instance.
    Some(u32::from(dy as i16 as u16))
}

impl Cache {
    pub(super) fn scroll(&mut self, device:&wgpu::Device, queue:&wgpu::Queue, commands:&[Command], verts:&[Vertex]) -> Option<ScrollDraws> {
        let mut prefix=verts.len();
        let mut first=commands.len();
        for cmd in commands.iter().rev().take(MAX_RUNS) {
            let CommandType::Triangles{params}= &cmd.cmd_type else {break};
            let Some((start,count))=cmd.triangles_verts else {break};
            if params.atlas_instances || cmd.glyph_texture.image_id().is_none() || count<12 || count%6!=0 || start+count!=prefix {break}
            if first<commands.len() && commands[first].glyph_texture.image_id()!=cmd.glyph_texture.image_id(){break}
            first-=1;
            prefix=start;
        }
        let count=commands.len()-first;
        if count<3 || verts.len()-prefix>PAGE_VERTICES/4 || commands[..first].iter().any(|c|{
            let outside=|(a,b):(usize,usize)|a+b>prefix;
            c.triangles_verts.is_some_and(outside)||c.drawables.iter().any(|d|d.stroke_verts.is_some_and(outside)||d.fill_verts.is_some_and(outside))
        }) {return None;}
        let page=&mut self.page;
        if page.vertices.len()+verts.len()-prefix>PAGE_VERTICES {
            page.buffer=None;
            page.runs.clear();
            page.vertices.clear();
        }
        let uploaded=page.vertices.len();
        let mut draws=Vec::with_capacity(count);
        for cmd in &commands[first..] {
            let (start,len)=cmd.triangles_verts?;
            let run=&verts[start..start+len];
            let key=signature(run);
            if let Some(&(a,b))=page.runs.get(&key)
                && let Some(offset)=translation(&page.vertices[a..b],run) {
                draws.push((a as u32,offset));
                self.hits+=1;
                self.saved+=std::mem::size_of_val(run) as u64;
            }else{
                let a=page.vertices.len();
                page.vertices.extend_from_slice(run);
                page.runs.insert(key,(a,a+len));
                draws.push((a as u32,0));
            }
        }
        let buffer=page.buffer.get_or_insert_with(||device.create_buffer(&wgpu::BufferDescriptor{
            label:Some("XRack retained atlas runs"),
            size:(PAGE_VERTICES*std::mem::size_of::<Vertex>()) as u64,
            usage:wgpu::BufferUsages::VERTEX|wgpu::BufferUsages::COPY_DST,
            mapped_at_creation:false,
        }));
        if page.vertices.len()>uploaded {
            queue.write_buffer(buffer,(uploaded*std::mem::size_of::<Vertex>()) as u64,rgb::bytemuck::cast_slice(&page.vertices[uploaded..]));
        }
        Some(ScrollDraws{first,prefix,buffer:buffer.clone(),draws})
    }
}
