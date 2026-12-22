//! A viewport barrier after all local voxel repairs, before any raster pass.
//! Never feed merged data back into the sparse source grids.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
mod occupancy;
pub(super) const PARAMS: usize = 448;
pub(crate) struct Participant(
    pub(in crate::scene3d::world) String,
    pub(in crate::scene3d::world) Rc<RefCell<State>>,
);
type Signature = Rc<[(u64, u64)]>;
pub(super) struct Link {
    pub combined: Buffer,
    merge: Compute,
    restore: Compute,
    occupancy: occupancy::Programs,
    version: (u64, u64),
    seen: Signature,
    params: Option<Buffer>,
    relight: bool,
    refresh_masks: bool,
    shifted: u8,
    shadow_grid: Option<Compute>,
    // Pipeline variants never retain another participant's GPU resources.
    bounds: BTreeMap<usize, Compute>,
    history: Option<Rc<()>>,
}
impl Link {
    pub fn new(d: &Device, bytes: u64) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let module = shader(d, "World light links", include_str!("../../link.wgsl"));
        Self {
            combined: d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Resolved viewport occupancy"),
                size: bytes,
                usage: Use::STORAGE | Use::COPY_SRC | Use::COPY_DST,
                mapped_at_creation: false,
            }),
            merge: Compute::new(d, &module, "merge_occupants", &[]),
            restore: Compute::new(d, &module, "restore_owners", &[]),
            occupancy: Default::default(),
            version: (NEXT.fetch_add(1, Ordering::Relaxed), 0),
            seen: Rc::default(),
            params: None,
            relight: true,
            refresh_masks: true,
            shifted: 0,
            shadow_grid: None,
            bounds: Default::default(),
            history: None,
        }
    }
    pub fn stage(
        &mut self,
        params: Buffer,
        relight: bool,
        repaired: bool,
        shifted: u8,
        refresh_masks: bool,
    ) {
        self.refresh_masks = refresh_masks;
        self.shifted = shifted;
        if repaired {
            self.version.1 = self.version.1.wrapping_add(1);
        }
        self.params = Some(params);
        self.relight = relight;
    }
}
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Grid(String, [u32; 3], Vec<[u32; 4]>);
struct Member {
    name: String,
    state: Rc<RefCell<State>>,
    version: (u64, u64),
    local: Buffer,
    actors: Buffer,
    resolved: Buffer,
    lights: Buffer,
}
// Local IDs differ between recipients. When no mesh emits, every occupied
// cell still injects identical black radiance. A shared solve also requires
// identical direct inputs and matching temporal history on *every* level.
fn equivalent(members: &[Member], changed: bool) -> bool {
    if members.len() < 2 {
        return false;
    }
    let leader = members[0].state.borrow();
    let Some(first) = leader.gpu.as_ref().and_then(|g| g.linked.as_ref()) else {
        return false;
    };
    if !changed && !first.relight {
        return false;
    }
    members.iter().all(|m| {
        let s = m.state.borrow();
        let Some(link) = s.gpu.as_ref().and_then(|g| g.linked.as_ref()) else {
            return false;
        };
        s.catalog.reuse_lighting
            && s.changes.emitters == 0
            && (changed || link.relight)
            && s.frame.lights == leader.frame.lights
            && s.frame.solids == leader.frame.solids
            && s.batch.volume.bounces == leader.batch.volume.bounces
            && s.batch.volume.reflectance == leader.batch.volume.reflectance
            && s.catalog.response.indirect_response == leader.catalog.response.indirect_response
            && s.frame.history == leader.frame.history
            && (s.frame.history == 0. || first.shifted == link.shifted)
            && (s.frame.history == 0.
                || link.shifted == (1 << s.catalog.scene.light_levels) - 1
                || matches!((&first.history,&link.history),(Some(a),Some(b)) if Rc::ptr_eq(a,b)))
    })
}
pub(crate) fn finish_lighting(enc: &mut wgpu::CommandEncoder, participants: Vec<Participant>) {
    let mut groups = BTreeMap::<Grid, Vec<Member>>::new();
    for Participant(name, state) in participants {
        let s = state.borrow();
        let Some(gpu) = &s.gpu else { continue };
        let (Some(link), Some(group)) = (&gpu.linked, &s.catalog.light_group) else {
            continue;
        };
        let levels = usize::from(s.catalog.scene.light_levels);
        let origins = s.stats.grid_origins[..levels]
            .iter()
            .map(|v| v.map(f32::to_bits))
            .collect();
        let grid = Grid(group.clone(), s.batch.volume.size, origins);
        groups.entry(grid).or_default().push(Member {
            name,
            state: state.clone(),
            version: link.version,
            local: gpu.voxels.clone(),
            actors: gpu.actors.clone(),
            resolved: link.combined.clone(),
            lights: gpu.lights.clone(),
        });
    }
    for members in groups.values_mut() {
        members.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        let signature: Signature = members.iter().map(|m| m.version).collect();
        let mut changed = false;
        for m in members.iter() {
            let s = m.state.borrow();
            if let Some(link) = s.gpu.as_ref().and_then(|g| g.linked.as_ref())
                && link.seen != signature
            {
                changed = true;
                break;
            }
        }
        if changed {
            merge(enc, members);
        }
        build_bounds(enc, members, changed);
        let history_id = equivalent(members, changed).then(|| Rc::new(()));
        let mut shared = None;
        for m in members.iter() {
            let mut s = m.state.borrow_mut();
            let State {
                batch,
                frame,
                catalog,
                gpu: Some(gpu),
                stats,
                ..
            } = &mut *s
            else {
                continue;
            };
            let Some(link) = &mut gpu.linked else {
                continue;
            };
            let Some(parameters) = link.params.take() else {
                continue;
            };
            stats.light_peers = members.len() - 1;
            if !changed && !link.relight {
                continue;
            }
            link.seen = signature.clone();
            let raster = stats.passes.split_off(
                stats
                    .passes
                    .iter()
                    .position(|p| matches!(p, Opaque | ParticleDraw))
                    .unwrap_or(stats.passes.len()),
            );
            if changed {
                stats.light_merges += 1;
                stats.passes.push(MergeVoxels);
            }
            // Color, intensity and GI history updates do not move blockers.
            // Every occupancy change in the linked group still invalidates masks.
            if (changed || link.refresh_masks)
                && catalog.cache_shadows
                && catalog.use_light_grid(&frame.lights)
            {
                let shadow = link.shadow_grid.get_or_insert_with(|| {
                    let module = shader(
                        &gpu.device,
                        "Probe light visibility",
                        concat!(
                            include_str!("../../visibility.wgsl"),
                            "\n",
                            include_str!("../../light_grid.wgsl")
                        ),
                    );
                    Compute::new(
                        &gpu.device,
                        &module,
                        "cache_light_shadows",
                        &[&[(0, &gpu.uniforms), (1, &gpu.lights), (11, &link.combined)]],
                    )
                });
                shadow.dispatch(enc, 0, batch.volume.size.map(|v| v.div_ceil(4)));
                stats.shadow_grid_updates += 1;
            }
            link.history = history_id.clone();
            if let Some(source) = &shared {
                enc.copy_buffer_to_buffer(source, 0, &gpu.history, 0, gpu.history.size());
                stats.shared_light_frames += 1;
                stats.passes.push(ShareProbes);
                stats.passes.extend(raster);
                continue;
            }
            if history_id.is_some() {
                shared = Some(gpu.history.clone());
            }
            // Uniform blocks are immutable for the lifetime of the submission.
            let select = |e: &mut wgpu::CommandEncoder, level: u8| {
                e.copy_buffer_to_buffer(
                    &parameters,
                    u64::from(level) * PARAMS as u64,
                    &gpu.uniforms,
                    0,
                    PARAMS as u64,
                );
            };
            let grid = batch.volume.size.map(|v| v.div_ceil(4));
            for level in 0..catalog.scene.light_levels {
                select(enc, level);
                stats.passes.extend([ProbeGrid(level), Inject]);
                gpu.inject.dispatch(enc, 0, grid);
                for i in 0..batch.volume.bounces {
                    stats.passes.push(Bounce(i));
                    gpu.bounce.dispatch(enc, (i % 2) as usize, grid);
                }
                gpu.accumulate.dispatch(enc, 0, grid);
                stats.passes.push(Accumulate);
                stats.probe_updates += 1;
                stats.updated_probe_cells += batch
                    .volume
                    .size
                    .into_iter()
                    .map(u64::from)
                    .product::<u64>();
                stats.level_updates[level as usize] += 1;
            }
            if catalog.scene.light_levels > 1 {
                select(enc, 0);
            }
            stats.passes.extend(raster);
        }
    }
}
fn merge(enc: &mut wgpu::CommandEncoder, members: &[Member]) {
    let Some(first) = members.first() else { return };
    let size = first.resolved.size();
    if members.len() == 1 {
        enc.copy_buffer_to_buffer(&first.local, 0, &first.resolved, 0, size);
        return;
    }
    let nonemitting = members.iter().all(|m| {
        let state = m.state.borrow();
        state.catalog.reuse_lighting && state.changes.emitters == 0
    });
    let mut state = first.state.borrow_mut();
    let State { gpu, stats, .. } = &mut *state;
    let Some(gpu) = gpu.as_mut() else { return };
    let Some(link) = gpu.linked.as_mut() else {
        return;
    };
    let groups = (size / 4).div_ceil(64) as u32;
    let grid = [groups.min(256), groups.div_ceil(256), 1];
    if nonemitting {
        stats.light_merge_dispatches += link.occupancy.merge(enc, &gpu.device, members, grid);
        return;
    }
    // Emissive overlap depends on contributor order. Preserve the sequential
    // HDR path as the reference whenever a group contains a light emitter.
    stats.light_merge_dispatches += members.len() as u64 * 2;
    let run = |enc: &mut wgpu::CommandEncoder, compute: &Compute, inputs: &[&Buffer]| {
        dispatch(enc, &gpu.device, compute, inputs, grid);
    };
    enc.clear_buffer(&first.resolved, 0, None);
    for m in members {
        run(enc, &link.merge, &[&m.local, &first.resolved, &m.actors]);
    }
    for m in &members[1..] {
        enc.copy_buffer_to_buffer(&first.resolved, 0, &m.resolved, 0, size);
    }
    for m in members {
        run(enc, &link.restore, &[&m.local, &m.resolved]);
    }
}

// Bounds have one output buffer and one local occupancy buffer per
// participant. Specialize only the bindings. The scan stays in one WGSL
// function shared by the single-world and linked paths.
fn bounds_program(bins: u8, count: usize) -> String {
    let mut code = format!("const SHADOW_BINS:u32={bins}u;\n");
    let mut owners = String::from("fn owners(index:u32,primary:u32)->vec4u{return vec4u(primary");
    let mut publish = String::from("fn publish(slot:u32,beam:Beam){\n");
    for lane in 0..count {
        let binding = 1 + lane * 2;
        code.push_str(&format!(
            "@group(0) @binding({binding}) var<storage,read_write> bounds{lane}:ShadowBounds;\n\
             @group(0) @binding({}) var<storage,read> occluders{lane}:array<u32>;\n",
            binding + 1
        ));
        if lane > 0 {
            owners.push_str(&format!(",occluders{lane}[index]"));
        }
        publish.push_str(&format!(
            "bounds{lane}.cells[slot]=record_of(beam,{lane}u);\n"
        ));
    }
    // Unused lanes mirror the first one so they cannot extend traversal.
    for _ in count..4 {
        owners.push_str(",primary");
    }
    code.push_str(&owners);
    code.push_str(");}\n");
    code.push_str(&publish);
    code.push_str("}\n");
    code.push_str(include_str!("../../shadow_bounds.wgsl"));
    code
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct ShadowKey {
    bins: u8,
    disk: u32,
    lights: Vec<[u32; 4]>,
    exclusive: Option<u64>,
}

fn build_bounds(enc: &mut wgpu::CommandEncoder, members: &[Member], changed: bool) {
    // One merge establishes a common occupancy mask for this viewport only.
    // Color and indirect history do not affect the extent of a shadow ray.
    let mut batches = BTreeMap::<ShadowKey, Vec<&Member>>::new();
    let mut limit = 4;
    for member in members {
        let state = member.state.borrow();
        let Some(gpu) = &state.gpu else {
            continue;
        };
        let Some(link) = &gpu.linked else {
            continue;
        };
        let catalog = &state.catalog;
        let frame = &state.frame;
        if catalog.shadow_bins == 0
            || link.params.is_none()
            || !(changed || (link.relight && link.refresh_masks))
            || !catalog.use_light_grid(&frame.lights)
        {
            continue;
        }
        let key = ShadowKey {
            bins: catalog.shadow_bins,
            disk: catalog.response.light_radius.to_bits(),
            lights: frame
                .lights
                .iter()
                .map(|l| {
                    let [x, y, z] = l.position;
                    [x, y, z, l.radius].map(f32::to_bits)
                })
                .collect(),
            exclusive: (!catalog.reuse_lighting).then_some(link.version.0),
        };
        limit = limit
            .min((gpu.device.limits().max_storage_buffers_per_shader_stage / 2).max(1) as usize);
        batches.entry(key).or_default().push(member);
    }
    for (key, batch) in batches {
        for chunk in batch.chunks(limit) {
            let first = chunk[0];
            let mut state = first.state.borrow_mut();
            let Some(gpu) = &mut state.gpu else {
                continue;
            };
            let d = &gpu.device;
            let Some(link) = &mut gpu.linked else {
                continue;
            };
            let pipeline = link.bounds.entry(chunk.len()).or_insert_with(|| {
                let code = bounds_program(key.bins, chunk.len());
                let module = shader(d, "Linked point light shadow bounds", &code);
                Compute::new(d, &module, "build_shadow_bounds", &[])
            });
            let mut buffers = vec![&gpu.uniforms];
            for member in chunk {
                buffers.extend([&member.lights, &member.resolved]);
            }
            let bins = u32::from(key.bins);
            dispatch(
                enc,
                d,
                pipeline,
                &buffers,
                [(6 * bins * bins).div_ceil(64), key.lights.len() as u32, 1],
            );
            drop(state);
            for (lane, member) in chunk.iter().enumerate() {
                let mut s = member.state.borrow_mut();
                s.stats.shadow_bound_updates += 1;
                if lane != 0 {
                    s.stats.shared_shadow_bounds += 1;
                }
            }
        }
    }
}

fn dispatch(
    enc: &mut wgpu::CommandEncoder,
    device: &Device,
    compute: &Compute,
    inputs: &[&Buffer],
    groups: [u32; 3],
) {
    let bindings: Vec<_> = inputs
        .iter()
        .enumerate()
        .map(|(index, b)| wgpu::BindGroupEntry {
            binding: index as u32,
            resource: b.as_entire_binding(),
        })
        .collect();
    let set = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(compute.label),
        layout: &compute.pipeline.get_bind_group_layout(0),
        entries: &bindings,
    });
    let mut pass = crate::viewport_gpu_timing::compute_pass(
        enc,
        &wgpu::ComputePassDescriptor {
            label: Some(compute.label),
            timestamp_writes: None,
        },
    );
    pass.set_pipeline(&compute.pipeline);
    pass.set_bind_group(0, &set, &[]);
    pass.dispatch_workgroups(groups[0], groups[1], groups[2]);
}
