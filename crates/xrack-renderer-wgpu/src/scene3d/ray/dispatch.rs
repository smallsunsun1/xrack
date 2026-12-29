//! Split large inline path-tracing dispatches without changing the sample grid.
//! Immutable column indices live as long as the pipeline.
use wgpu::{self as w, util::DeviceExt};

const MAX_COLUMNS: u32 = 32;
// At a 2560x1440 input this covers 320x1440 pixels per dispatch. Smaller
// surfaces automatically use fewer columns, including a single dispatch.
// trace_column uses one 8x4 workgroup per warp on the measured device.
const GROUPS_PER_DISPATCH: u32 = 14_400;

// One atomic count per column followed by a single column of pending
// rays. The indirect dispatch consumes that column before it is reused.
const COUNTER_BYTES: u64 = MAX_COLUMNS as u64 * 4;
const RAY_BYTES: u64 = 96;
const MAX_WORK_BYTES: u64 = 48 << 20;

#[derive(Clone, Copy)]
pub(super) struct Mode {
    pub queued: bool,
    pub columns: Option<u32>,
    budget: u64,
}

impl Mode {
    pub fn select(device: &w::Device, query: bool) -> Self {
        let limits = device.limits();
        let settings = super::settings();
        let queued = super::path::enabled()
            && settings.path_queue
            && settings.debug == 0
            && limits.max_compute_workgroup_storage_size >= 520
            && limits.max_compute_invocations_per_workgroup >= 128;
        let mut mode = Self {
            queued,
            columns: None,
            budget: 0,
        };
        if !query || queued || !super::path::enabled() || settings.debug != 0 {
            return mode;
        }
        let info = device.adapter_info();
        let automatic = cfg!(target_os = "windows")
            && info.backend == w::Backend::Vulkan
            && info.vendor == 0x10de;
        let requested = std::env::var("XRACK_PT_STRIPES")
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|&n| n > 0);
        mode.columns = match requested {
            Some(1) => None,
            Some(n) => Some(n.min(MAX_COLUMNS)),
            None => automatic.then_some(0),
        };
        if automatic
            && limits.max_bind_groups >= 3
            && std::env::var("XRACK_PT_COMPACT").as_deref() != Ok("0")
        {
            mode.budget = MAX_WORK_BYTES
                .min(limits.max_buffer_size)
                .min(u64::from(limits.max_storage_buffer_binding_size));
        }
        mode
    }

    pub fn work_bytes(self, extent: [u32; 2], eligible: bool, replay: bool) -> Option<u64> {
        let columns = self.columns?;
        // One continuation per pixel covers both fresh paths and a full
        // cache miss. Replay may trace several candidates per pixel.
        if !eligible || replay || extent.contains(&0) || extent.iter().any(|&v| v > 65536) {
            return None;
        }
        let grid = grid(extent, columns);
        let bytes = COUNTER_BYTES + u64::from(grid.width) * u64::from(grid.height) * 32 * RAY_BYTES;
        (bytes <= self.budget).then_some(bytes)
    }
}

pub(super) fn workspace(d: &w::Device, bytes: u64) -> w::Buffer {
    d.create_buffer(&w::BufferDescriptor {
        label: Some("Path continuations"),
        size: bytes,
        usage: w::BufferUsages::STORAGE | w::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

#[test]
fn bounded_worklist_covers_a_whole_column_or_uses_the_inline_path() {
    let mut mode = Mode {
        queued: false,
        columns: Some(0),
        budget: MAX_WORK_BYTES,
    };
    let full = [2560, 1440];
    let bytes = COUNTER_BYTES + 320 * 1440 * RAY_BYTES;
    assert_eq!(mode.work_bytes(full, true, false), Some(bytes));
    let uhd = [3840, 2160];
    let all_pixels = COUNTER_BYTES + 216 * 2160 * RAY_BYTES;
    assert_eq!(mode.work_bytes(uhd, true, false), Some(all_pixels));
    assert_eq!(mode.work_bytes(uhd, true, true), None);
    assert_eq!(mode.work_bytes(full, true, true), None);
    assert_eq!(mode.work_bytes(full, false, false), None);
    for size in [
        [1, 1],
        [137, 72],
        [1279, 719],
        [1919, 1079],
        [2557, 1441],
        [3840, 2160],
        [65536, 1],
    ] {
        let n = mode.work_bytes(size, true, false).unwrap();
        let g = grid(size, 0);
        assert!(n <= MAX_WORK_BYTES);
        assert!(n >= COUNTER_BYTES + u64::from(g.width * 8) * u64::from(size[1]) * RAY_BYTES);
    }
    assert!(mode.work_bytes([7680, 4320], true, false).is_none());
    assert!(mode.work_bytes([65537, 1], true, false).is_none());
    mode.budget = bytes - 1;
    assert!(mode.work_bytes(full, true, false).is_none());
    mode.budget = MAX_WORK_BYTES;
    mode.columns = Some(2);
    assert!(mode.work_bytes(full, true, false).is_none());
    mode.columns = None;
    assert!(mode.work_bytes(full, true, false).is_none());
}

#[derive(Debug)]
struct Grid {
    width: u32,
    height: u32,
    columns: u32,
}

fn grid([w, h]: [u32; 2], requested: u32) -> Grid {
    let x = w.div_ceil(8).max(1);
    let height = h.div_ceil(4).max(1);
    let count = if requested == 0 {
        x.saturating_mul(height).div_ceil(GROUPS_PER_DISPATCH)
    } else {
        requested
    }
    .clamp(1, MAX_COLUMNS);
    let width = x.div_ceil(count);
    Grid {
        width,
        height,
        columns: x.div_ceil(width),
    }
}

pub(super) struct Columns {
    index: Vec<w::BindGroup>,
    requested: u32,
}

impl Columns {
    pub fn new(device: &w::Device, trace: &w::ComputePipeline, requested: u32) -> Self {
        let count = if requested == 0 {
            MAX_COLUMNS
        } else {
            requested
        };
        let stride = device.limits().min_uniform_buffer_offset_alignment.max(16) as usize;
        let mut data = vec![0; count as usize * stride];
        for (i, row) in data.chunks_exact_mut(stride).enumerate() {
            row[..4].copy_from_slice(&(i as u32).to_le_bytes());
        }
        let buffer = device.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("Path column indices"),
            usage: w::BufferUsages::UNIFORM,
            contents: &data,
        });
        let layout = trace.get_bind_group_layout(1);
        let index = (0..count)
            .map(|i| {
                device.create_bind_group(&w::BindGroupDescriptor {
                    label: Some("Path column"),
                    layout: &layout,
                    entries: &[w::BindGroupEntry {
                        binding: 0,
                        resource: w::BindingResource::Buffer(w::BufferBinding {
                            buffer: &buffer,
                            offset: u64::from(i) * stride as u64,
                            size: w::BufferSize::new(16),
                        }),
                    }],
                })
            })
            .collect();
        Self { index, requested }
    }

    pub fn plan(&self, extent: [u32; 2]) -> ([u32; 2], &[w::BindGroup]) {
        let plan = grid(extent, self.requested);
        (
            [plan.width, plan.height],
            &self.index[..plan.columns as usize],
        )
    }
}

#[test]
fn column_grid_covers_each_workgroup_exactly_once_even_on_partial_tiles() {
    for size in [
        [1, 1],
        [7, 9],
        [23, 103],
        [1365, 767],
        [1920, 1080],
        [2557, 1441],
        [2560, 1440],
        [3840, 2160],
        [8192, 8192],
        [32768, 1],
        [1, 32768],
    ] {
        for requested in [0, 1, 2, 8, 13, MAX_COLUMNS] {
            let plan = grid(size, requested);
            let width = size[0].div_ceil(8);
            let columns = if requested == 0 {
                MAX_COLUMNS
            } else {
                requested
            };
            assert!((1..=columns).contains(&plan.columns));
            assert_eq!(plan.height, size[1].div_ceil(4));
            let mut seen = vec![false; width as usize];
            for i in 0..plan.columns {
                for local in 0..plan.width {
                    let x = i * plan.width + local;
                    if let Some(hit) = seen.get_mut(x as usize) {
                        assert!(!*hit);
                        *hit = true;
                    } else {
                        assert_eq!(i + 1, plan.columns);
                    }
                }
            }
            assert!(seen.iter().all(|v| *v));
        }
    }
    assert_eq!(grid([2560, 1440], 0).columns, 8);
    assert_eq!(grid([640, 360], 0).columns, 1);
}

// Both pipelines infer their bind group layouts. Each group must be
// created with the pipeline that will actually consume it.
struct Bindings {
    inputs: w::BindGroup,
    work: Option<w::BindGroup>,
}

impl Bindings {
    fn new(
        d: &w::Device,
        pipeline: &w::ComputePipeline,
        inputs: &[w::BindGroupEntry<'_>],
        work: Option<&w::Buffer>,
    ) -> Self {
        let inputs = d.create_bind_group(&w::BindGroupDescriptor {
            label: Some("Ray tracing"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: inputs,
        });
        let work = work.map(|buffer| {
            d.create_bind_group(&w::BindGroupDescriptor {
                label: Some("Path worklist"),
                layout: &pipeline.get_bind_group_layout(2),
                entries: &[super::buf(0, buffer)],
            })
        });
        Self { inputs, work }
    }
    fn dispatch(
        &self,
        e: &mut w::CommandEncoder,
        label: &'static str,
        trace: &w::ComputePipeline,
        column: Option<&w::BindGroup>,
        grid: [u32; 2],
    ) {
        let mut pass = crate::viewport_gpu_timing::compute_pass(
            e,
            &w::ComputePassDescriptor {
                label: Some(label),
                ..Default::default()
            },
        );
        pass.set_pipeline(trace);
        pass.set_bind_group(0, &self.inputs, &[]);
        if let Some(col) = column {
            pass.set_bind_group(1, col, &[]);
        }
        if let Some(work) = &self.work {
            pass.set_bind_group(2, work, &[]);
        }
        pass.dispatch_workgroups(grid[0], grid[1], 1);
    }
}

pub(super) fn record(
    d: &w::Device,
    e: &mut w::CommandEncoder,
    p: &super::Programs,
    extent: [u32; 2],
    inputs: &[w::BindGroupEntry<'_>],
    work: Option<&w::Buffer>,
    log: bool,
) {
    let primary = Bindings::new(d, &p.trace, inputs, work);
    let (grid, columns) = p.columns.as_ref().map_or_else(
        || {
            let width = if p.queued { 16 } else { 8 };
            ([extent[0].div_ceil(width), extent[1].div_ceil(8)], &[][..])
        },
        |columns| columns.plan(extent),
    );
    if log && !columns.is_empty() {
        eprintln!(
            "XRack PT columns={} workgroups={}x{} compact={} scratch_bytes={}",
            columns.len(),
            grid[0],
            grid[1],
            work.is_some(),
            work.map_or(0, w::Buffer::size)
        );
    }
    debug_assert_eq!(p.secondary.is_some(), work.is_some());
    if let Some(buffer) = work {
        e.clear_buffer(buffer, 0, Some(COUNTER_BYTES));
    }
    let secondary = p.secondary.as_ref().map(|(program, tables)| {
        let next = Bindings::new(d, program, inputs, work);
        (program, next, tables.plan(extent).1)
    });
    // The passes share the command buffer and queue submission. Pass
    // boundaries order the producer and consumer of each reused slice.
    for i in 0..columns.len().max(1) {
        primary.dispatch(e, "Ray scene queries", &p.trace, columns.get(i), grid);
        if let Some((program, next, tables)) = &secondary {
            next.dispatch(e, "Ray tile indirect", program, Some(&tables[i]), grid);
        }
    }
}

#[test]
fn continuation_shader_matches_the_workspace_and_leaves_other_bindings_untouched() {
    use wgpu::naga::{TypeInner, front::wgsl, valid};
    let source = super::native::shaders(true, true, false, false);
    let module = wgsl::parse_str(&source[0]).unwrap();
    let info = valid::Validator::new(valid::ValidationFlags::all(), valid::Capabilities::all())
        .validate(&module)
        .unwrap();
    let (handle, buffer) = module
        .global_variables
        .iter()
        .find(|(_, v)| v.name.as_deref() == Some("pending_rays"))
        .unwrap();
    let TypeInner::Struct { members, .. } = &module.types[buffer.ty].inner else {
        panic!("expected a worklist")
    };
    assert_eq!(u64::from(members[1].offset), COUNTER_BYTES);
    let TypeInner::Array { stride, .. } = &module.types[members[1].ty].inner else {
        panic!("expected an array of rays")
    };
    assert_eq!(u64::from(*stride), RAY_BYTES);
    let mut consumers = Vec::new();
    for (i, entry) in module.entry_points.iter().enumerate() {
        if !info.get_entry_point(i)[handle].is_empty() {
            consumers.push(entry.name.as_str());
        }
    }
    assert_eq!(consumers, ["trace_continuations"]);
}
