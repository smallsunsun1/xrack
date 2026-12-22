//! Optional wavefront scheduling. Every stream is bounded by the trace
//! grid. The compact pass appends once per active lane and ray type.
use super::buf;
use wgpu as w;
use xrack_painter::renderer::programs::DevicePrograms as _;

pub(super) struct Programs {
    compact: w::ComputePipeline,
    arguments: w::ComputePipeline,
    rays: [w::ComputePipeline; 3],
    shade: w::ComputePipeline,
    query: bool,
}

pub(super) struct Queues {
    streams: w::Buffer,
    packets: w::Buffer,
    contacts: w::Buffer,
    args: w::Buffer,
}

fn allocation(size: [u32; 2], limit: u64, max_groups: u32) -> Option<[u64; 3]> {
    if size.contains(&0) || size.iter().any(|&n| n > 65535) {
        return None;
    }
    let n = u64::from(size[0]) * u64::from(size[1]);
    // Indirect dimensions are u32, and this shader dispatches in one dimension.
    let bytes = [16 + n * 16, n * 32, n * 28];
    (n.div_ceil(64) <= u64::from(max_groups)
        && bytes.iter().all(|&s| s <= limit)
        && bytes.iter().sum::<u64>() <= 256 * 1024 * 1024)
        .then_some(bytes)
}

impl Queues {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn bytes(&self) -> u64 {
        self.streams.size() + self.packets.size() + self.contacts.size() + self.args.size()
    }
    // Only for explicit diagnostics. This readback never drives dispatch.
    pub fn read_counts(&self, d: &w::Device, e: &mut w::CommandEncoder, frame: u32) {
        let buffer = d.create_buffer(&w::BufferDescriptor {
            label: Some("Ray queue audit"),
            size: 16,
            usage: w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        e.copy_buffer_to_buffer(&self.streams, 0, &buffer, 0, 16);
        let read = buffer.clone();
        e.map_buffer_on_submit(&buffer, w::MapMode::Read, .., move |result| {
            if result.is_ok()
                && let Ok(bytes) = read.slice(..).get_mapped_range()
                && let [receivers, shadows, hemisphere, reflections] = bytes.as_chunks::<4>().0
            {
                eprintln!(
                    "XRack ray queues frame={frame} receivers={} shadows={} hemisphere={} reflections={}",
                    u32::from_le_bytes(*receivers),
                    u32::from_le_bytes(*shadows),
                    u32::from_le_bytes(*hemisphere),
                    u32::from_le_bytes(*reflections),
                );
            }
        });
    }
    pub fn new(d: &w::Device, extent: [u32; 2]) -> Option<Self> {
        let limits = d.limits();
        let limit = limits
            .max_buffer_size
            .min(limits.max_storage_buffer_binding_size);
        let [list_bytes, surface_bytes, hit_bytes] =
            allocation(extent, limit, limits.max_compute_workgroups_per_dimension)?;
        let alloc = |label, size, extra| {
            d.create_buffer(&w::BufferDescriptor {
                label: Some(label),
                size,
                usage: w::BufferUsages::STORAGE | extra,
                mapped_at_creation: false,
            })
        };
        Some(Self {
            streams: alloc(
                "Ray streams",
                list_bytes,
                w::BufferUsages::COPY_DST | w::BufferUsages::COPY_SRC,
            ),
            packets: alloc("Ray packets", surface_bytes, w::BufferUsages::empty()),
            contacts: alloc("Ray hits", hit_bytes, w::BufferUsages::empty()),
            args: alloc("Ray indirect dispatch", 48, w::BufferUsages::INDIRECT),
        })
    }
}
impl Programs {
    pub fn new(d: &w::Device, module: &w::ShaderModule, query: bool) -> Self {
        let make = |entry| {
            d.cached_compute_pipeline(&w::ComputePipelineDescriptor {
                label: Some(entry),
                module,
                layout: None,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Self {
            compact: make("compact"),
            arguments: make("indirect_args"),
            rays: ["trace_sun", "trace_diffuse", "trace_mirror"].map(make),
            shade: make("resolve_wave"),
            query,
        }
    }
    pub fn record(
        &self,
        d: &w::Device,
        e: &mut w::CommandEncoder,
        extent: [u32; 2],
        inputs: &[w::BindGroupEntry<'_>],
        q: &Queues,
    ) {
        let more = [
            buf(16, &q.streams),
            buf(17, &q.packets),
            buf(18, &q.contacts),
            buf(19, &q.args),
        ];
        let bind = |pipe: &w::ComputePipeline, slots: &[u32]| {
            let entries: Vec<_> = inputs
                .iter()
                .chain(&more)
                .filter(|b| slots.contains(&b.binding))
                .cloned()
                .collect();
            d.create_bind_group(&w::BindGroupDescriptor {
                label: Some("Ray queue inputs"),
                layout: &pipe.get_bind_group_layout(0),
                entries: &entries,
            })
        };
        e.clear_buffer(&q.streams, 0, Some(16));
        let mut dispatch = |label,
                            pipe: &w::ComputePipeline,
                            slots: &[u32],
                            offset: Option<u64>,
                            groups: [u32; 2]| {
            let set = bind(pipe, slots);
            let mut pass = crate::viewport_gpu_timing::compute_pass(
                e,
                &w::ComputePassDescriptor {
                    label: Some(label),
                    ..Default::default()
                },
            );
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, &set, &[]);
            if let Some(off) = offset {
                pass.dispatch_workgroups_indirect(&q.args, off);
            } else {
                pass.dispatch_workgroups(groups[0], groups[1], 1);
            }
        };
        dispatch(
            "Ray compact",
            &self.compact,
            &[0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 13, 14, 15, 16, 17],
            None,
            extent.map(|v| v.div_ceil(8)),
        );
        dispatch("Ray counts", &self.arguments, &[16, 19], None, [1, 1]);
        let slots: &[u32] = if self.query {
            &[0, 1, 3, 16, 17, 18]
        } else {
            &[0, 1, 2, 3, 16, 17, 18]
        };
        for (i, name) in ["Ray shadows", "Ray hemisphere", "Ray reflections"]
            .into_iter()
            .enumerate()
        {
            dispatch(
                name,
                &self.rays[i],
                slots,
                Some((i as u64 + 1) * 12),
                [0, 0],
            );
        }
        dispatch(
            "Ray hit shading",
            &self.shade,
            &[0, 1, 2, 4, 5, 6, 7, 11, 16, 17, 18],
            Some(0),
            [0, 0],
        );
    }
}

#[test]
fn capacity_accounts_for_worst_case_and_partial_tiles() {
    let n = 1919 * 1079;
    assert_eq!(
        allocation([1919, 1079], 128 << 20, 65535),
        Some([16 + n * 16, n * 32, n * 28])
    );
    assert!(allocation([3840, 2160], 128 << 20, 65535).is_none());
    assert!(allocation([128, 129], 128 << 20, 256).is_none());
    assert!(allocation([0, 8], 128 << 20, 65535).is_none());
    assert!(allocation([2, 3], 191, 65535).is_none());
}
