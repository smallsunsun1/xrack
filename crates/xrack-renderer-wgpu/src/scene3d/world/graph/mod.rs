//! Logical resource dependencies. The compiler starts at frame outputs,
//! drops unused work and rejects missing producers, cycles and backwards
//! edges across the boundary of SceneView3D's opaque render pass.
use crate::render_graph::PassGraph;
/// Scratch is initialized and consumed inside its producer. The Compact
/// pass finishes scatter before either Occluders or MeshletCull starts.
/// Only their private masks alias. Draw indices and counters remain live.
pub(super) fn visibility_scratch(capacity: u32, ranges: usize, cluster_stride: u32) -> u64 {
    let rows = u64::from(capacity);
    let clusters = rows * u64::from(cluster_stride);
    let actor_blocks = if capacity >= super::PARALLEL_ROWS {
        rows.div_ceil(32) * ranges as u64
    } else {
        0
    };
    let meshlet_blocks = if clusters >= u64::from(super::PARALLEL_CLUSTERS) {
        clusters.div_ceil(32)
    } else {
        0
    };
    actor_blocks.max(meshlet_blocks) * 8
}

#[test]
fn visibility_work_uses_the_larger_live_mask() {
    assert_eq!(visibility_scratch(1, 32, 1), 0);
    assert_eq!(visibility_scratch(16_385, 3, 0), 513 * 3 * 8);
    assert_eq!(visibility_scratch(16_385, 3, 8), 4097 * 8);
}

#[cfg(xrg_experiment)]
mod live;

#[cfg(xrg_experiment)]
#[derive(Debug, PartialEq, Eq)]
pub(super) struct LightProgram {
    pub commands: Vec<xrg_plans::Command>,
    pub slots: Option<Vec<usize>>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WorldPass {
    BuildLightGrid,
    Classify,
    Animate,
    Compact,
    Assemble,
    Occluders,
    DepthPyramid,
    MeshletCull,
    ProbeGrid(u8),
    ClearVoxels,
    Voxelize,
    ViewGeometry,
    MergeVoxels,
    ShareProbes,
    Inject,
    Bounce(u32),
    Accumulate,
    Particles,
    Feedback,
    ClearDemand,
    Opaque,
    ParticleDraw,
}
impl WorldPass {
    fn raster(self) -> bool {
        matches!(self, Self::Opaque | Self::ParticleDraw)
    }
}
#[derive(Default)]
struct Graph(PassGraph<WorldPass>);
#[derive(Debug)]
pub(super) struct Plan {
    pub commands: Vec<WorldPass>,
    pub raster: Vec<WorldPass>,
    #[cfg(xrg_experiment)]
    pub xrg: Option<LightProgram>,
}
impl Graph {
    fn add(&mut self, key: WorldPass, inputs: &[WorldPass]) {
        self.0.add(key, inputs)
    }
    fn compile(&self, output: WorldPass) -> Result<Plan, String> {
        let mut commands = self.0.order(&[output], |p| u8::from(p.raster()))?;
        let raster = commands.split_off(commands.partition_point(|p| !p.raster()));
        Ok(Plan {
            commands,
            raster,
            #[cfg(xrg_experiment)]
            xrg: None,
        })
    }
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Work {
    pub meshlets: bool,
    pub hiz: bool,
    pub light_grid: bool,
    pub classify: bool,
    pub pose: bool,
    pub rig: bool,
    pub voxels: bool,
    pub view: bool,
    pub bounces: u32,
    pub levels: u8,
    pub particles: bool,
    pub simulate: bool,
    pub feedback: bool,
}
impl Work {
    fn describe(self, mut record: impl FnMut(WorldPass, &[WorldPass])) -> WorldPass {
        use WorldPass::*;
        let classify = self.classify.then_some(Classify);
        let pose = self
            .pose
            .then_some(if self.rig { Assemble } else { Animate });
        let voxels = self
            .voxels
            .then_some(if self.view { ViewGeometry } else { Voxelize });
        let gi = (self.bounces > 0).then_some(Accumulate);
        let integration = self.simulate.then_some(Particles);
        let feedback = self.feedback.then_some(Feedback);
        // Inputs produced in an earlier frame are resident on the device.
        let mut add = |k, deps: &[Option<WorldPass>]| {
            record(k, &deps.iter().copied().flatten().collect::<Vec<_>>())
        };
        add(BuildLightGrid, &[]);
        add(Classify, &[]);
        add(Animate, &[classify]);
        add(Assemble, &[Some(Animate)]);
        add(Compact, &[Some(Classify)]);
        let visibility = self.meshlets.then_some(MeshletCull);
        add(Occluders, &[pose, classify.map(|_| Compact)]);
        add(DepthPyramid, &[Some(Occluders)]);
        add(
            MeshletCull,
            &[
                pose,
                classify.map(|_| Compact),
                self.hiz.then_some(DepthPyramid),
            ],
        );
        add(ClearVoxels, &[]);
        add(Voxelize, &[pose, Some(ClearVoxels)]);
        add(ViewGeometry, &[Some(Voxelize)]);
        add(Inject, &[voxels, self.light_grid.then_some(BuildLightGrid)]);
        let mut last = Inject;
        for i in 0..self.bounces {
            add(Bounce(i), &[Some(last)]);
            last = Bounce(i);
        }
        add(Accumulate, &[Some(last)]);
        add(Particles, &[voxels]);
        add(
            Feedback,
            &[classify.map(|_| Compact), visibility, voxels, integration],
        );
        add(ClearDemand, &[feedback]);
        add(
            Opaque,
            &[
                classify.map(|_| Compact),
                pose,
                visibility,
                gi,
                voxels,
                Some(ClearDemand),
                self.light_grid.then_some(BuildLightGrid),
            ],
        );
        add(ParticleDraw, &[Some(Opaque), integration]);
        if self.particles { ParticleDraw } else { Opaque }
    }

    pub fn compile(self) -> Result<Plan, String> {
        if crate::rdg::capturing() {
            use crate::rdg::{Access, FrameGraph, Kind, Pipe, Resource};
            let mut frame = FrameGraph::default();
            let mut ids = std::collections::BTreeMap::<WorldPass, Resource>::new();
            let root = self.describe(|key, inputs| {
                let name = format!("{key:?}");
                let out = frame.resource(&name, Kind::Token, false);
                let reads = inputs
                    .iter()
                    .filter_map(|i| ids.get(i))
                    .map(|r| r.all(Access::Read));
                frame.pass(
                    name,
                    if key.raster() {
                        Pipe::Graphics
                    } else {
                        Pipe::Compute
                    },
                    reads.chain([out.all(Access::Write)]),
                    false,
                );
                ids.insert(key, out);
            });
            if let Some(&output) = ids.get(&root)
                && let Ok(plan) = frame.export(output).and_then(|()| frame.compile(false))
            {
                crate::rdg::observe("world dependencies", &plan);
            }
        }
        #[cfg(xrg_experiment)]
        if let Some(backend) = crate::optimization::world_backend() {
            return live::compile(self, backend).or_else(|error| {
                if std::env::var_os("XRACK_XRG").is_some() {
                    return Err(error);
                }
                tracing::warn!(%error, "using Rust world schedule");
                live::compile(self, xrg_plans::graph::Backend::Rust)
            });
        }
        #[cfg(all(xrg_experiment, xrg_live))]
        if super::super::render_world::use_mlir() {
            match live::compile(self, xrg_plans::graph::Backend::Mlir) {
                Ok(plan) => return Ok(plan),
                Err(error) => tracing::warn!(%error,"using native GPU scene graph"),
            }
        }
        self.original()
    }

    fn original(self) -> Result<Plan, String> {
        use WorldPass::*;
        let mut g = Graph::default();
        let output = self.describe(|key, deps| g.add(key, deps));
        let mut plan = g.compile(output)?;
        // Replay the same validated subgraph against the dirty levels.
        // A single pair of diffusion buffers is reused in command order.
        if self.levels != 0 && self.bounces > 0 {
            let begin = Inject;
            let Some(i) = plan.commands.iter().position(|p| *p == begin) else {
                return Err("missing light input".into());
            };
            let Some(j) = plan.commands.iter().position(|p| *p == Accumulate) else {
                return Err("missing light output".into());
            };
            let chain = plan.commands[i..=j].to_vec();
            let mut passes = vec![];
            for level in 0..4 {
                if self.levels & (1 << level) != 0 {
                    passes.push(ProbeGrid(level));
                    passes.extend_from_slice(&chain);
                }
            }
            #[cfg(xrg_experiment)]
            {
                plan.xrg = super::gpu::xrg::compile(self, &passes)?.map(|commands| LightProgram {
                    commands,
                    slots: None,
                });
            }
            plan.commands.splice(i..=j, passes);
        }
        Ok(plan)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use WorldPass::*;
    #[test]
    fn graph_checks_cycles_and_prunes_unchanged_volume() {
        let mut graph = Graph::default();
        graph.add(Inject, &[Voxelize]);
        assert!(graph.compile(Inject).is_err());
        graph.add(Voxelize, &[Inject]);
        assert!(graph.compile(Inject).is_err());
        graph.add(Voxelize, &[Opaque]);
        assert!(graph.compile(Inject).is_err());
        let idle = Work::default().compile().unwrap();
        assert_eq!(idle.commands, [ClearDemand]);
        assert_eq!(idle.raster, [Opaque]);
        let full = Work {
            meshlets: true,
            hiz: true,
            light_grid: true,
            classify: true,
            pose: true,
            rig: true,
            voxels: true,
            view: true,
            bounces: 3,
            levels: 0b101,
            particles: true,
            simulate: true,
            feedback: true,
        }
        .compile()
        .unwrap();
        for (a, b) in [
            (Assemble, Voxelize),
            (Compact, Occluders),
            (Occluders, DepthPyramid),
            (DepthPyramid, MeshletCull),
            (MeshletCull, Feedback),
            (Voxelize, Inject),
            (BuildLightGrid, Inject),
            (Inject, Bounce(0)),
            (Bounce(2), Accumulate),
            (Voxelize, Particles),
            (Particles, Feedback),
            (Feedback, ClearDemand),
        ] {
            assert!(
                full.commands.iter().position(|&p| p == a).unwrap()
                    < full.commands.iter().position(|&p| p == b).unwrap()
            );
        }
        assert_eq!(full.raster, [Opaque, ParticleDraw]);
        assert_eq!(full.commands.iter().filter(|&&p| p == Voxelize).count(), 1);
        assert_eq!(
            full.commands
                .iter()
                .filter(|p| matches!(p, ProbeGrid(_)))
                .copied()
                .collect::<Vec<_>>(),
            [ProbeGrid(0), ProbeGrid(2)]
        );
        assert_eq!(
            full.commands.iter().filter(|&&p| p == Accumulate).count(),
            2
        );
    }
}
