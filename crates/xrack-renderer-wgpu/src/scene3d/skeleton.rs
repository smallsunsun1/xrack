//! GPU palette synthesis for repeated glTF characters. A page is keyed by
//! the immutable sampled palette, never the actor index or an approximate time.
//! Per-draw uniforms keep their bindings stable across animation frames.
use super::{SceneUploads, append_floats};
use std::{collections::HashMap, sync::Arc};
use xrack_painter::renderer::programs::DevicePrograms as _;
use xrack_runtime::scene3d::{JointPalette, MAX_SKIN_JOINTS};

const STRIDE: u64 = MAX_SKIN_JOINTS as u64 * 48;
const BATCH: usize = 128;
const PAGES: usize = 2048;
const RIGS: usize = 32;

#[derive(Default)]
pub(super) struct Skeletons {
    atlas: Option<Atlas>,
    pub dispatches: u64,
    pub palettes: u64,
    pub hits: u64,
    pub bytes: u64,
}

struct Atlas {
    pipe: wgpu::ComputePipeline,
    group: wgpu::BindGroup,
    frames: wgpu::Buffer,
    binds: wgpu::Buffer,
    output: wgpu::Buffer,
    rigs: Vec<JointPalette>,
    mapped: HashMap<usize, usize>,
    entries: Vec<JointPalette>,
    next: usize,
    outputs: Vec<JointPalette>,
    cursor: usize,
    jobs: Vec<[u32; 4]>,
    packet: Vec<u8>,
    header: Vec<u8>,
    // A page already referenced by this batch must not be evicted.
    pinned: [bool; PAGES],
}
impl Atlas {
    fn new(device: &wgpu::Device) -> Self {
        use wgpu::BufferUsages as U;
        let make = |name, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(name),
                size,
                usage: U::STORAGE | usage,
                mapped_at_creation: false,
            })
        };
        let frames = make(
            "Skeletal samples",
            BATCH as u64 * (STRIDE + 16),
            U::COPY_DST,
        );
        let binds = make("Skeleton inverse binds", RIGS as u64 * STRIDE, U::COPY_DST);
        let pages = make(
            "Resident skeletal palettes",
            PAGES as u64 * STRIDE,
            U::empty(),
        );
        let output = make("Animated draw uniforms", BATCH as u64 * STRIDE, U::UNIFORM);
        let module = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Skeletal animation"),
            source: wgpu::ShaderSource::Wgsl(include_str!("skeleton.wgsl").into()),
        });
        let pipe = device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Synthesize skeletal animation"),
            layout: None,
            module: &module,
            entry_point: Some("synthesize"),
            compilation_options: Default::default(),
            cache: None,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Resident skeletal animation"),
            layout: &pipe.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frames.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: binds.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: pages.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: output.as_entire_binding(),
                },
            ],
        });
        Self {
            pipe,
            group,
            frames,
            binds,
            output,
            rigs: vec![],
            mapped: HashMap::new(),
            entries: vec![],
            next: 0,
            outputs: vec![],
            cursor: 0,
            jobs: vec![],
            packet: vec![],
            header: vec![],
            pinned: [false; PAGES],
        }
    }
    fn reserve(&mut self, pose: &JointPalette) -> usize {
        let slot = if self.entries.len() < PAGES {
            self.entries.push(pose.clone());
            self.entries.len() - 1
        } else {
            while self.pinned[self.next] {
                self.next = (self.next + 1) % PAGES;
            }
            let slot = self.next;
            self.next = (slot + 1) % PAGES;
            self.mapped.remove(&(self.entries[slot].as_ptr() as usize));
            self.entries[slot] = pose.clone();
            slot
        };
        self.mapped.insert(pose.as_ptr() as usize, slot);
        slot
    }
}

impl Skeletons {
    pub fn begin_frame(&mut self) {
        if let Some(a) = &mut self.atlas {
            a.cursor = 0;
            // A full table may have belonged to a previous scene.
            if a.rigs.len() == RIGS {
                a.rigs.clear();
            }
        }
    }
    pub fn discard(&mut self) {
        self.atlas = None;
    }

    pub fn stage(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        uploads: &mut SceneUploads,
        pose: &JointPalette,
        (world, bind): &(JointPalette, JointPalette),
    ) -> Option<(wgpu::Buffer, u64)> {
        if self.atlas.is_none() {
            let limits = device.limits();
            if limits.max_storage_buffers_per_shader_stage < 4
                || !STRIDE.is_multiple_of(u64::from(limits.min_uniform_buffer_offset_alignment))
                || limits.max_compute_invocations_per_workgroup < 64
                || limits.max_compute_workgroup_size_x < 64
                || limits.max_compute_workgroups_per_dimension < BATCH as u32
                || limits.max_storage_buffer_binding_size < STRIDE * PAGES as u64
                || limits.max_buffer_size < STRIDE * PAGES as u64
            {
                return None;
            }
        }
        let a = self.atlas.get_or_insert_with(|| Atlas::new(device));
        if a.cursor >= BATCH
            || pose.is_empty()
            || pose.len() > MAX_SKIN_JOINTS
            || world.len() != pose.len()
            || bind.len() != pose.len()
        {
            return None;
        }
        let out = a.cursor;
        if let Some(old) = a.outputs.get(out)
            && Arc::ptr_eq(old, pose)
        {
            self.hits += 1;
            a.cursor += 1;
            return Some((a.output.clone(), out as u64 * STRIDE));
        }
        const ROWS: u32 = MAX_SKIN_JOINTS as u32 * 3;
        let page = if let Some(&page) = a.mapped.get(&(pose.as_ptr() as usize)) {
            // The same palette is normally deduplicated by DeformationBuffers.
            if a.pinned[page] {
                return None;
            }
            self.hits += 1;
            a.jobs.push([
                0,
                world.len() as u32 | ((out as u32) << 16),
                u32::MAX,
                page as u32 * ROWS,
            ]);
            page
        } else {
            let rig = if let Some(idx) = a.rigs.iter().position(|r| Arc::ptr_eq(r, bind)) {
                idx
            } else {
                if a.rigs.len() >= RIGS {
                    return None;
                }
                let idx = a.rigs.len();
                let mut bytes = Vec::with_capacity(bind.len() * 48);
                append_floats(&mut bytes, bind.iter().flatten().flatten().copied());
                uploads.copy(
                    device,
                    encoder,
                    &a.binds,
                    idx as u64 * STRIDE,
                    &bytes,
                    wgpu::BufferSize::new(bytes.len() as u64)?,
                );
                self.bytes += bytes.len() as u64;
                a.rigs.push(bind.clone());
                idx
            };
            let page = a.reserve(pose);
            self.palettes += 1;
            a.jobs.push([
                (a.packet.len() / 16) as u32,
                world.len() as u32 | ((out as u32) << 16),
                rig as u32 * ROWS,
                page as u32 * ROWS,
            ]);
            append_floats(&mut a.packet, world.iter().flatten().flatten().copied());
            page
        };
        a.pinned[page] = true;
        if out == a.outputs.len() {
            a.outputs.push(pose.clone());
        } else {
            a.outputs[out] = pose.clone();
        }
        a.cursor += 1;
        Some((a.output.clone(), out as u64 * STRIDE))
    }

    pub fn flush(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        uploads: &mut SceneUploads,
    ) {
        let Some(a) = &mut self.atlas else { return };
        let n = a.jobs.len() as u32;
        if n != 0 {
            let header = &mut a.header;
            header.clear();
            for [offset, count, rig, page] in a.jobs.drain(..) {
                for v in [offset + n, count, rig, page] {
                    header.extend(v.to_ne_bytes());
                }
            }
            header.extend_from_slice(&a.packet);
            a.packet.clear();
            if let Some(size) = wgpu::BufferSize::new(header.len() as u64) {
                uploads.copy(device, encoder, &a.frames, 0, header, size);
            }
            let mut pass = crate::viewport_gpu_timing::compute_pass(
                encoder,
                &wgpu::ComputePassDescriptor {
                    label: Some("Sample skeletal palettes"),
                    timestamp_writes: None,
                },
            );
            pass.set_pipeline(&a.pipe);
            pass.set_bind_group(0, &a.group, &[]);
            pass.dispatch_workgroups(n, 1, 1);
            self.dispatches += 1;
            a.pinned.fill(false);
            self.bytes += header.len() as u64;
        }
    }
}
