//! A viewport barrier after all local voxel repairs, before any raster pass.
//! Never feed merged data back into the sparse source grids.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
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
    version: (u64, u64),
    seen: Signature,
    params: Option<Buffer>,
    relight: bool,
    refresh_masks: bool,
    shifted: u8,
    shadow_grid: Option<Compute>,
    history: Option<Rc<()>>,
}
impl Link {
    pub fn new(d: &Device, bytes: u64) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let module = shader(d, "World light links", include_str!("../link.wgsl"));
        Self {
            combined: d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Resolved viewport occupancy"),
                size: bytes,
                usage: Use::STORAGE | Use::COPY_SRC | Use::COPY_DST,
                mapped_at_creation: false,
            }),
            merge: Compute::new(d, &module, "merge_occupants", &[]),
            restore: Compute::new(d, &module, "restore_owners", &[]),
            version: (NEXT.fetch_add(1, Ordering::Relaxed), 0),
            seen: Rc::default(),
            params: None,
            relight: true,
            refresh_masks: true,
            shifted: 0,
            shadow_grid: None,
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
                let mask = link.shadow_grid.get_or_insert_with(|| {
                    Compute::new(
                        &gpu.device,
                        &shader(
                            &gpu.device,
                            "Probe light visibility",
                            concat!(
                                include_str!("../visibility.wgsl"),
                                "\n",
                                include_str!("../light_grid.wgsl")
                            ),
                        ),
                        "cache_light_shadows",
                        &[&[(0, &gpu.uniforms), (1, &gpu.lights), (11, &link.combined)]],
                    )
                });
                mask.dispatch(enc, 0, batch.volume.size.map(|v| v.div_ceil(4)));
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
    let s = first.state.borrow();
    let Some(gpu) = s.gpu.as_ref() else { return };
    let Some(link) = gpu.linked.as_ref() else {
        return;
    };
    let groups = (size / 4).div_ceil(64) as u32;
    let run = |enc: &mut wgpu::CommandEncoder, compute: &Compute, inputs: &[&Buffer]| {
        let bindings: Vec<_> = inputs
            .iter()
            .enumerate()
            .map(|(index, b)| wgpu::BindGroupEntry {
                binding: index as u32,
                resource: b.as_entire_binding(),
            })
            .collect();
        let set = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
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
        pass.dispatch_workgroups(groups.min(256), groups.div_ceil(256), 1);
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
