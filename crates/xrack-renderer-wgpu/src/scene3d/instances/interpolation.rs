//! Pack only changed words into a compute dispatch. A translation word can
//! reference a resident pair of endpoints instead of carrying a new float.
//! All other changes, including poses of child meshes, keep their exact bits.
use super::*;
use xrack_painter::renderer::programs::DevicePrograms as _;
use xrack_runtime::TranslationSample;

const AXES_PER_WORD: usize = 30;
type Tracks = Arc<[[[f64; 3]; 2]]>;

#[derive(Default)]
pub(super) struct Interpolator {
    pipeline: Option<wgpu::ComputePipeline>,
    resident: Option<Resident>,
    pub packet_bytes: u64,
    pub keyframe_bytes: u64,
    pub phase_only: u64,
    pub allocations: u64,
    pub binding_reuses: u64,
    routes: Routes,
    pub words: u64,
    pub dispatches: u64,
    pub reuses: u64,
}

// One immutable GPU root for each routed physical slot. A variable pose
// (skin, material, parent or orientation) does not invalidate other roots.
struct Resident {
    tracks: Option<Tracks>,
    previous: Vec<u8>,
    roots: wgpu::Buffer,
    binding: Option<Binding>,
}
struct Binding {
    output: wgpu::Buffer,
    edits: wgpu::Buffer,
    group: wgpu::BindGroup,
}

impl Interpolator {
    pub(super) fn release(&mut self) {
        self.resident = None;
        self.routes = Routes::default();
    }
}
fn words(v: InstanceVertex) -> [u32; 18] {
    let mut out = [0; 18];
    for (dst, src) in out.iter_mut().zip(v.transform.into_iter().flatten()) {
        *dst = src.to_bits();
    }
    for (dst, c) in out[12..15].iter_mut().zip(v.color.0.to_be_bytes()) {
        *dst = (f32::from(c) / 255.).to_bits();
    }
    out[15] = v.tint_alpha.to_bits();
    out[16] = v.metadata;
    out[17] = v.lighting_index;
    out
}

// WGSL implementations can contract a multiply and add. Only elide a CPU
// value if either implementation reconstructs exactly the expected bits.
fn exact(start: f32, delta: f32, t: f32, word: u32) -> bool {
    start.is_finite()
        && delta.is_finite()
        && t.is_finite()
        && (start + delta * t).to_bits() == word
        && delta.mul_add(t, start).to_bits() == word
        && [start, delta, t, start + delta * t, delta * t]
            .into_iter()
            .all(|x| x == 0. || x.is_normal())
}

/// Slots are hints for one immutable segment. Reordering or an attachment
/// can make a hint stale. The per-word exactness check remains mandatory.
#[derive(Default)]
struct Routes {
    tracks: Option<std::sync::Weak<[[[f64; 3]; 2]]>>,
    rows: Vec<u16>,
    active: Vec<(usize, usize)>,
}

impl Routes {
    fn resolve(&mut self, new: &[InstanceVertex], sample: &TranslationSample) {
        if self.rows.len() == new.len()
            && self
                .tracks
                .as_ref()
                .is_some_and(|t| std::ptr::eq(t.as_ptr(), Arc::as_ptr(&sample.endpoints)))
        {
            return;
        }
        self.tracks = Some(Arc::downgrade(&sample.endpoints));
        let mut lookup = HashMap::with_capacity(sample.endpoints.len());
        for (i, [a, b]) in sample.endpoints.iter().enumerate() {
            if a != b {
                let key: [u32; 3] = std::array::from_fn(|k| {
                    ((a[k] + (b[k] - a[k]) * sample.fraction) as f32).to_bits()
                });
                lookup.insert(key, i as u16);
            }
        }
        self.rows.clear();
        self.active.clear();
        for (slot, v) in new.iter().enumerate() {
            let row = lookup
                .get(&v.transform.map(|r| r[3].to_bits()))
                .copied()
                .unwrap_or(u16::MAX);
            if row != u16::MAX {
                self.active.push((slot, row as usize));
            }
            self.rows.push(row);
        }
    }

    fn keyframes(&self, sample: &TranslationSample) -> Vec<u8> {
        let mut data = Vec::with_capacity(self.active.len() * 32);
        for &(slot, index) in &self.active {
            let [a, b] = sample.endpoints[index];
            append_floats(&mut data, a.map(|x| x as f32));
            data.extend_from_slice(&(slot as f32).to_ne_bytes());
            append_floats(&mut data, (0..3).map(|k| (b[k] - a[k]) as f32));
            data.extend_from_slice(&0u32.to_ne_bytes());
        }
        data
    }
}

// A frame packet is [fraction, active roots, dirty row count, mask length],
// followed by optional 3-bit exclusions and a sparse row table and changed words.
// Each table entry is [base address, 18-bit change mask, payload offset].
// A pure translation frame with exactly representable samples costs 16 bytes.
// The exclusion mask guarantees one writer per output word, even after a
// mid-interval change to the scene's physical slot order.
struct Packet {
    bytes: Vec<u8>,
    hits: u64,
    work: usize,
}
fn changes(
    routes: &mut Routes,
    old: &[InstanceVertex],
    new: &[InstanceVertex],
    sample: &TranslationSample,
) -> Option<Packet> {
    if old.len() != new.len()
        || new.len() > (1 << 24)
        || sample.endpoints.len() > 4096
        || !(0.0..=1.0).contains(&sample.fraction)
    {
        return None;
    }
    routes.resolve(new, sample);
    let n = routes.active.len();
    if n == 0 {
        return None;
    }
    let mut mask = vec![0u32; (n * 3).div_ceil(AXES_PER_WORD)];
    let t = sample.fraction as f32;
    let mut edits = Vec::new();
    let mut values = Vec::new();
    let mut hits = 0;
    let mut active = 0;
    for (slot, (&a, &b)) in old.iter().zip(new).enumerate() {
        let row = routes.rows[slot];
        let mut sampled = 0u32;
        if row != u16::MAX {
            let [start, end] = sample.endpoints[row as usize];
            for axis in 0..3 {
                let delta = (end[axis] - start[axis]) as f32;
                let dst = b.transform[axis][3].to_bits();
                if exact(start[axis] as f32, delta, t, dst) {
                    sampled |= 1 << (axis * 4 + 3);
                    hits += u64::from(a.transform[axis][3].to_bits() != dst);
                } else {
                    let bit = active * 3 + axis;
                    mask[bit / AXES_PER_WORD] |= 1 << (bit % AXES_PER_WORD);
                }
            }
            active += 1;
        }
        if a == b {
            continue;
        }
        let first = values.len();
        let mut dirty = 0u32;
        for (k, (prior, word)) in words(a).into_iter().zip(words(b)).enumerate() {
            if prior != word && sampled & (1 << k) == 0 {
                dirty |= 1 << k;
                values.push(word);
            }
        }
        if dirty != 0 {
            edits.push([(slot * 18) as u32, dirty, first as u32]);
        }
    }
    if hits == 0 {
        return None;
    }
    if mask.iter().all(|&m| m == 0) {
        mask.clear();
    }
    let size = 16 + mask.len() * 4 + edits.len() * 12 + values.len() * 4;
    if size >= new.len() * 72 {
        return None;
    }
    let work = n.max(edits.len());
    let bytes = [t.to_bits(), n as u32, edits.len() as u32, mask.len() as u32]
        .into_iter()
        .chain(mask)
        .chain(edits.into_iter().flatten())
        .chain(values)
        .flat_map(u32::to_ne_bytes)
        .collect();
    Some(Packet { bytes, hits, work })
}

fn changed_bytes(previous: &[u8], next: &[u8]) -> Option<Range<usize>> {
    let common = previous.len().min(next.len());
    let left = previous[..common]
        .chunks_exact(32)
        .zip(next.chunks_exact(32))
        .take_while(|(a, b)| a == b)
        .count()
        * 32;
    if left == next.len() {
        return None;
    }
    let right = if next.len() > previous.len() {
        0
    } else {
        previous[left..next.len()]
            .rchunks_exact(32)
            .zip(next[left..].rchunks_exact(32))
            .take_while(|(a, b)| a == b)
            .count()
            * 32
    };
    Some(left..next.len() - right)
}

impl VertexTransfers {
    pub(super) fn interpolate(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        uploads: &mut SceneUploads,
        old: &InstanceSet,
        new: &[InstanceVertex],
        sample: &TranslationSample,
    ) -> Option<(wgpu::Buffer, Upload)> {
        let limits = device.limits();
        if !self.compute
            || !old.buffer.usage().contains(wgpu::BufferUsages::STORAGE)
            || old.buffer.size() > limits.max_storage_buffer_binding_size
            || sample.endpoints.len() > 4096
            || limits.max_storage_buffers_per_shader_stage < 3
            || limits.max_compute_invocations_per_workgroup < 32
            || limits.max_compute_workgroup_size_x < 32
        {
            return None;
        }
        // A failed admission can still replace the CPU routes. Mark the
        // table stale before that happens, including A -> B -> A.
        if let Some(r) = &mut self.interpolation.resident
            && (self.interpolation.routes.rows.len() != new.len()
                || r.tracks
                    .as_ref()
                    .is_none_or(|a| !Arc::ptr_eq(a, &sample.endpoints)))
        {
            r.tracks = None;
        }
        let Packet { bytes, hits, work } =
            changes(&mut self.interpolation.routes, &old.vertices, new, sample)?;
        let count = work.div_ceil(32) as u32;
        let root_size = self.interpolation.routes.active.len() as u64 * 32;
        if root_size > limits.max_storage_buffer_binding_size {
            return None;
        }
        if count > limits.max_compute_workgroups_per_dimension {
            return None;
        }
        let cache = &mut self.interpolation;
        let pipe = cache.pipeline.get_or_insert_with(|| {
            let module = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Scene motion segments"),
                source: wgpu::ShaderSource::Wgsl(include_str!("../instance_compact.wgsl").into()),
            });
            device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Interpolate scene motion"),
                layout: None,
                module: &module,
                entry_point: Some("interpolate_rows"),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        // Keep both storage buffers and their binding across fixed ticks.
        // A new interval only transfers its changed record range.
        if cache
            .resident
            .as_ref()
            .is_none_or(|r| r.roots.size() < root_size)
        {
            let limit = limits
                .max_storage_buffer_binding_size
                .min(limits.max_buffer_size);
            cache.resident = Some(Resident {
                tracks: None,
                previous: Vec::new(),
                roots: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Resident actor keyframes"),
                    size: root_size.next_power_of_two().min(limit),
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                binding: None,
            });
            cache.allocations += 1;
        }
        let resident = cache.resident.as_mut()?;
        if resident.tracks.is_some() {
            cache.reuses += 1;
        } else {
            let data = cache.routes.keyframes(sample);
            if let Some(range) = changed_bytes(&resident.previous, &data) {
                let size = wgpu::BufferSize::new(range.len() as u64)?;
                uploads.copy(
                    device,
                    encoder,
                    &resident.roots,
                    range.start as u64,
                    &data[range],
                    size,
                );
                cache.keyframe_bytes += size.get();
                self.bytes += size.get();
            }
            resident.previous = data;
            resident.tracks = Some(sample.endpoints.clone());
        }
        let size = wgpu::BufferSize::new(bytes.len() as u64)?;
        let binding = if resident
            .binding
            .as_ref()
            .is_some_and(|b| b.output == old.buffer && b.edits.size() >= size.get())
        {
            cache.binding_reuses += 1;
            resident.binding.as_ref()?
        } else {
            cache.allocations += 1;
            let edits = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Resident motion frame packet"),
                size: size.get().next_power_of_two().min(old.buffer.size()),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Resident scene motion"),
                layout: &pipe.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: edits.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: old.buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 7,
                        resource: resident.roots.as_entire_binding(),
                    },
                ],
            });
            resident.binding.insert(Binding {
                output: old.buffer.clone(),
                edits,
                group,
            })
        };
        // Ordered copies keep submissions independent even with queued
        // offscreen frames. Queue writes could overwrite an earlier sample.
        uploads.copy(device, encoder, &binding.edits, 0, &bytes, size);
        cache.packet_bytes += size.get();
        cache.phase_only += u64::from(bytes.len() == 16);
        let mut pass = crate::viewport_gpu_timing::compute_pass(
            encoder,
            &wgpu::ComputePassDescriptor {
                label: Some("Sample instance positions"),
                timestamp_writes: None,
            },
        );
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, &binding.group, &[]);
        pass.dispatch_workgroups(count, 1, 1);
        cache.words += hits;
        cache.dispatches += 1;
        self.patches += 1;
        self.bytes += bytes.len() as u64;
        Some((old.buffer.clone(), Upload::Patched))
    }
}

#[test]
fn motion_reconstruction_preserves_literal_fields_and_validates_float_rounding() {
    let template = InstanceVertex {
        transform: [[0.; 4]; 3],
        color: Color(0x85dceeff),
        tint_alpha: 0.6,
        metadata: 1,
        lighting_index: 0,
    };
    let old = [template; 16];
    let mut live = old;
    let mut endpoints = Vec::new();
    for (i, v) in live.iter_mut().enumerate() {
        let x = i as f64;
        endpoints.push([[x, 0., 0.], [x + 1., 0., 1.]]);
        v.transform[0][3] = x as f32 + 0.25;
        v.transform[2][3] = 0.25;
    }
    live[3].color = Color(0xff1122ff);
    live[2].metadata = 77;
    live[4].transform[0][0] = -1.;
    let mut sample = TranslationSample {
        fraction: 0.25,
        endpoints: endpoints.into(),
    };
    let mut routes = Routes::default();
    let packet = changes(&mut routes, &old, &live, &sample).unwrap();
    assert_eq!(packet.hits, 32);
    let mut rebuilt: Vec<_> = old.iter().flat_map(|v| words(*v)).collect();
    apply_packet(&routes, &sample, &packet, &mut rebuilt);
    let mut cpu = vec![];
    for row in live {
        row.pack(&mut cpu);
    }
    assert_eq!(
        cpu,
        rebuilt
            .into_iter()
            .flat_map(u32::to_ne_bytes)
            .collect::<Vec<_>>()
    );
    assert!(changes(&mut Routes::default(), &old, &live[1..], &sample).is_none());
    sample.fraction = f64::NAN;
    assert!(changes(&mut Routes::default(), &old, &live, &sample).is_none());
    assert!(!exact(1., 1., 0.25, 1.5f32.to_bits()));
}

#[cfg(test)]
fn apply_packet(routes: &Routes, sample: &TranslationSample, packet: &Packet, target: &mut [u32]) {
    let data = packet
        .bytes
        .chunks_exact(4)
        .map(|w| u32::from_ne_bytes(w.try_into().unwrap()))
        .collect::<Vec<_>>();
    let keys = routes
        .keyframes(sample)
        .chunks_exact(4)
        .map(|w| u32::from_ne_bytes(w.try_into().unwrap()))
        .collect::<Vec<_>>();
    let skip = data[3] as usize;
    for slot in 0..data[1] as usize {
        let base = slot * 8;
        for k in 0..3 {
            let bit = slot * 3 + k;
            if skip != 0 && data[4 + bit / 30] & (1 << (bit % 30)) != 0 {
                continue;
            }
            target[f32::from_bits(keys[base + 3]) as usize * 18 + k * 4 + 3] =
                (f32::from_bits(keys[base + 4 + k]) * f32::from_bits(data[0])
                    + f32::from_bits(keys[base + k]))
                .to_bits();
        }
    }
    let end = 4 + skip + data[2] as usize * 3;
    for row in data[4 + skip..end].chunks_exact(3) {
        let mut dirty = row[1];
        let mut src = end + row[2] as usize;
        while dirty != 0 {
            target[(row[0] + dirty.trailing_zeros()) as usize] = data[src];
            src += 1;
            dirty &= dirty - 1;
        }
    }
}
#[test]
fn stable_root_tracks_only_need_a_clock_until_a_slot_changes() {
    let row = InstanceVertex {
        transform: [[0.; 4]; 3],
        color: Color(0xffffffff),
        tint_alpha: 1.,
        metadata: 0,
        lighting_index: 0,
    };
    let mut sample = TranslationSample {
        fraction: 0.25,
        endpoints: (0..32)
            .map(|i| [[i as f64, 0., 0.], [i as f64 + 1., 0., 0.]])
            .collect(),
    };
    let mut routes = Routes::default();
    let old = [row; 32];
    let mut next = old;
    for (i, item) in next.iter_mut().enumerate() {
        item.transform[0][3] = i as f32 + 0.25;
    }
    let packet = changes(&mut routes, &old, &next, &sample).unwrap();
    assert_eq!(packet.bytes.len(), 16);
    sample.fraction = 0.5;
    let mut moved = next;
    for item in &mut moved {
        item.transform[0][3] += 0.25;
    }
    moved.swap(0, 31);
    moved[10].transform[2][3] = 9.;
    let packet = changes(&mut routes, &next, &moved, &sample).unwrap();
    let mut rebuilt = next.iter().flat_map(|v| words(*v)).collect::<Vec<_>>();
    apply_packet(&routes, &sample, &packet, &mut rebuilt);
    assert_eq!(
        rebuilt,
        moved.iter().flat_map(|v| words(*v)).collect::<Vec<_>>()
    );
}

#[test]
fn resident_segment_uploads_include_growth_and_preserve_unchanged_edges() {
    let mut now = [0; 128];
    let prior = now;
    assert_eq!(changed_bytes(&prior, &now), None);
    now[42] = 7;
    assert_eq!(changed_bytes(&prior, &now), Some(32..64));
    assert_eq!(changed_bytes(&now, &now[..64]), None);
    assert_eq!(changed_bytes(&now[..64], &now), Some(64..128));
    assert_eq!(changed_bytes(&prior[..32], &now), Some(32..128));
}
