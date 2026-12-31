//! Lower the selected world schedule against its resident device buffers.
//! This happens once per Work key after native/XRG dead-code elimination.
//! The outer tasks include composite operations (for example pose election
//! plus indirect sampling), so use conservative read/write access there.
use super::*;
use crate::rdg::{Access, FrameGraph, Kind, Pipe, Resource};

struct Storage {
    graph: FrameGraph,
    ids: BTreeMap<&'static str, Resource>,
}
impl Storage {
    fn buffer(&mut self, name: &'static str, size: u64) -> Resource {
        *self.ids.entry(name).or_insert_with(|| {
            self.graph
                .resource(name, Kind::Buffer { bytes: size }, true)
        })
    }
}

impl Resources {
    pub(super) fn bind_plan(&self, work: Work, mut plan: Plan) -> Result<Plan> {
        let mut storage = Storage {
            graph: FrameGraph::default(),
            ids: BTreeMap::new(),
        };
        let mut edges = BTreeMap::new();
        work.describe(|pass, inputs| {
            edges.insert(pass, inputs.to_vec());
        });
        let mut previous = BTreeMap::new();
        let order = plan
            .commands
            .iter()
            .chain(&plan.raster)
            .copied()
            .collect::<Vec<_>>();
        let depth = if work.hiz && order.contains(&DepthPyramid) {
            let (kind, capacity, bytes, _) = self
                .meshlets
                .as_ref()
                .and_then(|m| m.depth_layout())
                .ok_or("missing resident depth geometry")?;
            Some((
                storage.graph.resource("occluder depth", kind, true),
                storage.buffer("Hi-Z intervals", capacity),
                bytes,
            ))
        } else {
            None
        };
        let mut grid = None;
        let mut level = 0u8;
        for &op in &order {
            use Access::{
                CopyDst, CopySrc, Indirect, StorageRead as Read, StorageReadWrite as Update,
                StorageWrite as Write, Uniform,
            };
            let mut uses = Vec::new();
            let mut add = |name: &'static str, b: &Buffer, access: Access| {
                uses.push(storage.buffer(name, b.size()).all(access));
            };
            let pipe = match op {
                Opaque | ParticleDraw | Occluders => Pipe::Graphics,
                ClearDemand | ProbeGrid(_) => Pipe::Copy,
                _ => Pipe::Compute,
            };
            if pipe != Pipe::Copy {
                add("world uniforms", &self.uniforms, Uniform);
            }
            match op {
                BuildLightGrid => {
                    let base = 128 * 32;
                    let lights = storage.buffer("world lights", self.lights.size());
                    uses.push(lights.at(0..base, Read));
                    uses.push(lights.at(base..base + LIGHT_GRID_BYTES, Write));
                }
                Classify => {
                    add("actors", &self.actors, Read);
                    add("ranges", &self.ranges, Read);
                    add("visibility flags", &self.flags, Write);
                    add("pose owners", &self.pose_map, Write);
                }
                Animate | Assemble => {
                    add("actors", &self.actors, Read);
                    add("pose owners", &self.pose_map, Update);
                    add("poses", &self.poses, Update);
                    add("visibility flags", &self.flags, Read);
                }
                Compact => {
                    add("visibility flags", &self.flags, Read);
                    add("ranges", &self.ranges, Read);
                    add("visible actors", &self.visible, Write);
                    add("draw counters", &self.indirect, Update);
                }
                Occluders | MeshletCull => {
                    add("actors", &self.actors, Read);
                    add("mesh", &self.mesh, Read);
                    add("pose owners", &self.pose_map, Read);
                    add("poses", &self.poses, Read);
                    add("ranges", &self.ranges, Read);
                    add("visible actors", &self.visible, Read);
                    if op == Occluders {
                        add("draw counters", &self.indirect, Indirect);
                    }
                    if op == MeshletCull
                        && let Some(m) = &self.meshlets
                    {
                        add("clusters", &m.clusters, Update);
                        add("cluster order", &m.order, Write);
                        add("cluster draws", &m.args, Update);
                    }
                }
                DepthPyramid => {}
                ClearVoxels => {
                    add("occupancy", &self.voxels, Update);
                    add("draw counters", &self.indirect, Update);
                    add("dirty mask", &self.damage_mask, Uniform);
                    add("dirty jobs", &self.damage_jobs, Read);
                }
                Voxelize | ViewGeometry => {
                    add("actors", &self.actors, Read);
                    add("mesh", &self.mesh, Read);
                    add("poses", &self.poses, Read);
                    add("visibility flags", &self.flags, Read);
                    add("occupancy", &self.voxels, Update);
                }
                ProbeGrid(next) => {
                    level = next;
                    // Level zero can already be selected by upload_frame.
                    // The graph always carries this uniform value boundary.
                    let size = lighting::PARAMS as u64;
                    uses.push(
                        storage
                            .buffer("world uniforms", self.uniforms.size())
                            .at(0..size, CopyDst),
                    );
                }
                Inject => {
                    add("world lights", &self.lights, Read);
                    add("solids", &self.solids, Read);
                    add("actors", &self.actors, Read);
                    let (name, occupancy) = self
                        .linked
                        .as_ref()
                        .map_or(("occupancy", &self.voxels), |l| {
                            ("merged occupancy", &l.combined)
                        });
                    add(name, occupancy, Read);
                    uses.push(
                        storage
                            .buffer("probe injection", self.probe_sizes[0])
                            .all(Write),
                    );
                    uses.push(storage.buffer("radiance A", self.probe_sizes[1]).all(Write));
                }
                Bounce(i) => {
                    add("solids", &self.solids, Read);
                    uses.push(
                        storage
                            .buffer("probe injection", self.probe_sizes[0])
                            .all(Read),
                    );
                    let even = i % 2 == 0;
                    uses.push(
                        storage
                            .buffer("radiance A", self.probe_sizes[1])
                            .all(if even { Read } else { Write }),
                    );
                    uses.push(
                        storage
                            .buffer("radiance B", self.probe_sizes[2])
                            .all(if even { Write } else { Read }),
                    );
                }
                Accumulate => {
                    uses.push(
                        storage
                            .buffer("probe injection", self.probe_sizes[0])
                            .all(Read),
                    );
                    let (name, n) = if work.bounces % 2 == 0 {
                        ("radiance A", 1)
                    } else {
                        ("radiance B", 2)
                    };
                    uses.push(storage.buffer(name, self.probe_sizes[n]).all(Read));
                    uses.push(
                        storage
                            .buffer("probe history", self.history.size())
                            .all(Update),
                    );
                }
                Particles | ParticleDraw => {
                    let particles = self.particles.as_ref().ok_or("no particle storage")?;
                    if op == Particles {
                        add("occupancy", &self.voxels, Read);
                        add("solids", &self.solids, Read);
                        add("particle forces", &particles.force_table, Read);
                        add("draw counters", &self.indirect, Update);
                    }
                    add(
                        "particle state",
                        &particles.state,
                        if op == Particles { Update } else { Read },
                    );
                    add(
                        "live particles",
                        &particles.alive,
                        if op == Particles { Write } else { Read },
                    );
                    add(
                        "particle draws",
                        &particles.indirect,
                        if op == Particles { Write } else { Indirect },
                    );
                }
                Feedback => {
                    add("page demand", &self.demand, Read);
                    add("page table", &self.table, Read);
                    add("page slots", &self.slots, Read);
                    add("page list", &self.transfer.list, Write);
                    add("draw counters", &self.indirect, Update);
                    add("pose owners", &self.pose_map, CopySrc);
                    if let Some(m) = &self.meshlets {
                        add("cluster draws", &m.args, CopySrc);
                    }
                    add("world staging", &self.transfer.staging, CopyDst);
                }
                ClearDemand => add("page demand", &self.demand, CopyDst),
                Opaque => {
                    add("actors", &self.actors, Read);
                    add("mesh", &self.mesh, Read);
                    add("poses", &self.poses, Read);
                    add("pose owners", &self.pose_map, Read);
                    add("world lights", &self.lights, Read);
                    add("solids", &self.solids, Read);
                    add("probe history", &self.history, Read);
                    add("surfaces", &self.surfaces, Read);
                    add("material ids", &self.material_ids, Read);
                    if self.virtual_pages {
                        add("page table", &self.table, Read);
                        add("page demand", &self.demand, Update);
                    }
                    if let Some(m) = &self.meshlets {
                        add("clusters", &m.clusters, Read);
                        add("cluster order", &m.order, Read);
                        add("cluster draws", &m.args, Indirect);
                    } else {
                        add("visible actors", &self.visible, Read);
                        add("draw counters", &self.indirect, Indirect);
                    }
                }
                MergeVoxels | ShareProbes => {
                    return Err("cross-world operation inside a world plan".into());
                }
            }
            if let Some((image, levels, bytes)) = depth {
                match op {
                    Occluders => uses.push(image.all(Access::DepthWrite)),
                    DepthPyramid => {
                        uses.push(image.all(Access::Sample));
                        uses.push(levels.at(0..bytes, Write));
                    }
                    MeshletCull => uses.push(levels.at(0..bytes, Read)),
                    _ => {}
                }
            }
            let name = if matches!(op, Inject | Bounce(_) | Accumulate) {
                format!("{op:?} L{level}")
            } else {
                format!("{op:?}")
            };
            let pass = storage.graph.pass(name, pipe, uses, true);
            for dep in edges.get(&op).into_iter().flatten() {
                let source = previous
                    .get(dep)
                    .copied()
                    .ok_or_else(|| format!("missing {dep:?} before {op:?}"))?;
                storage.graph.depends_on(pass, source)?;
            }
            if matches!(op, ProbeGrid(_)) {
                if let Some(&last) = previous.get(&Accumulate) {
                    storage.graph.depends_on(pass, last)?;
                }
                grid = Some(pass);
            } else if op == Inject
                && let Some(grid) = grid
            {
                storage.graph.depends_on(pass, grid)?;
            }
            previous.insert(op, pass);
        }
        let region = storage.graph.compile_recording("GpuWorld", &[])?;
        if region.passes.len() != order.len() {
            return Err("incomplete world execution plan".into());
        }
        let mut commands = region
            .passes
            .iter()
            .map(|p| order[p.index])
            .collect::<Vec<_>>();
        plan.raster = commands.split_off(plan.commands.len());
        plan.commands = commands;
        plan.region = region.into();
        Ok(plan)
    }
}
