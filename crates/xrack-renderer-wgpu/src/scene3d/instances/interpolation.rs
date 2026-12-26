//! Pack only changed words into a compute dispatch. A translation word can
//! reference a resident pair of endpoints instead of carrying a new float.
//! All other changes, including poses of child meshes, keep their exact bits.
use super::*;
use xrack_painter::renderer::programs::DevicePrograms as _;
use xrack_runtime::TranslationSample;

const SAMPLE: u32 = 1 << 31;
type Tracks = Arc<[[[f64; 3]; 2]]>;

#[derive(Default)]
pub(super) struct Interpolator {
    pipeline: Option<wgpu::ComputePipeline>,
    resident: Option<(Tracks, wgpu::Buffer)>,
    pub words: u64,
    pub dispatches: u64,
    pub reuses: u64,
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

fn changes(
    old: &[InstanceVertex],
    new: &[InstanceVertex],
    sample: &TranslationSample,
) -> Option<(Vec<u8>, u64)> {
    if old.len() != new.len()
        || new.len() > SAMPLE as usize / 18
        || !(0.0..=1.0).contains(&sample.fraction)
    {
        return None;
    }
    // The position is a lookup hint, never a proof of row identity. A
    // collision only affects compression. Every encoded word is validated.
    let t = sample.fraction as f32;
    let mut lookup = HashMap::with_capacity(sample.endpoints.len());
    for (i, [a, b]) in sample.endpoints.iter().enumerate() {
        if a != b {
            let key: [u32; 3] = std::array::from_fn(|k| {
                ((a[k] + (b[k] - a[k]) * sample.fraction) as f32).to_bits()
            });
            lookup.insert(key, i);
        }
    }
    let mut bytes = t.to_ne_bytes().to_vec();
    let mut hits = 0;
    for (i, (&a, &b)) in old.iter().zip(new).enumerate() {
        if a == b {
            continue;
        }
        let row = lookup.get(&b.transform.map(|r| r[3].to_bits())).copied();
        for (k, (prior, word)) in words(a).into_iter().zip(words(b)).enumerate() {
            if prior == word {
                continue;
            }
            let mut addr = (i * 18 + k) as u32;
            let mut value = word;
            if matches!(k, 3 | 7 | 11)
                && let Some(row) = row
            {
                let axis = k / 4;
                let [start, end] = sample.endpoints[row];
                let delta = (end[axis] - start[axis]) as f32;
                if delta != 0. && exact(start[axis] as f32, delta, t, word) {
                    addr |= SAMPLE;
                    value = (row * 3 + axis) as u32;
                    hits += 1;
                }
            }
            bytes.extend_from_slice(&addr.to_ne_bytes());
            bytes.extend_from_slice(&value.to_ne_bytes());
        }
    }
    (hits >= 8 && bytes.len() < new.len() * 72).then_some((bytes, hits))
}

impl VertexTransfers {
    pub(super) fn interpolate(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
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
        let (bytes, hits) = changes(&old.vertices, new, sample)?;
        let count = (bytes.len() / 8).div_ceil(32) as u32;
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
        let tracks = if let Some((_, b)) = cache
            .resident
            .as_ref()
            .filter(|(a, _)| Arc::ptr_eq(a, &sample.endpoints))
        {
            cache.reuses += 1;
            b
        } else {
            let mut data = Vec::with_capacity(sample.endpoints.len() * 32);
            for [a, b] in sample.endpoints.iter() {
                append_floats(&mut data, a.map(|x| x as f32).into_iter().chain([0.]));
                append_floats(&mut data, (0..3).map(|k| (b[k] - a[k]) as f32).chain([0.]));
            }
            self.bytes += data.len() as u64;
            &cache
                .resident
                .insert((
                    sample.endpoints.clone(),
                    buffer(
                        device,
                        "Motion keyframes",
                        &data,
                        wgpu::BufferUsages::STORAGE,
                    ),
                ))
                .1
        };
        let edits = buffer(device, "Motion edits", &bytes, wgpu::BufferUsages::STORAGE);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Scene motion samples"),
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
                    resource: tracks.as_entire_binding(),
                },
            ],
        });
        let mut pass = crate::viewport_gpu_timing::compute_pass(
            encoder,
            &wgpu::ComputePassDescriptor {
                label: Some("Sample instance positions"),
                timestamp_writes: None,
            },
        );
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, &group, &[]);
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
    let (wire, hits) = changes(&old, &live, &sample).unwrap();
    assert_eq!(hits, 32);
    let mut rebuilt: Vec<_> = old.iter().flat_map(|v| words(*v)).collect();
    for entry in wire[4..].chunks_exact(8) {
        let slot = u32::from_ne_bytes(entry[..4].try_into().unwrap());
        let value = u32::from_ne_bytes(entry[4..].try_into().unwrap());
        rebuilt[(slot & !SAMPLE) as usize] = if slot & SAMPLE == 0 {
            value
        } else {
            let [a, b] = sample.endpoints[value as usize / 3];
            let k = value as usize % 3;
            ((b[k] - a[k]) as f32)
                .mul_add(sample.fraction as f32, a[k] as f32)
                .to_bits()
        };
    }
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
    assert!(changes(&old, &live[1..], &sample).is_none());
    sample.fraction = f64::NAN;
    assert!(changes(&old, &live, &sample).is_none());
    assert!(!exact(1., 1., 0.25, 1.5f32.to_bits()));
}
