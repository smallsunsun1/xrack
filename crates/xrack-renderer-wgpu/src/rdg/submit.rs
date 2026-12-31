//! One ordering contract for direct and worker submission. AOT schedules
//! include empty nodes because they can carry transitive dependencies.
use super::*;
use std::sync::OnceLock;

// Every occupancy mask was scheduled by the XRG pass manager offline.
// Device-specific command buffers are never part of the artifact.
const MASKS: usize = tables::MASKS.len();
fn decode(mask: u16) -> Result<SubmissionOrder, String> {
    let index = *tables::MASKS
        .get(usize::from(mask))
        .ok_or("unknown frame mask")?;
    let stages = submission_order();
    let row = tables::SUBMISSION
        .get(usize::from(index))
        .ok_or("invalid XRG stage table")?;
    let sequence = row
        .iter()
        .map(|&id| stages.get(usize::from(id)).copied().ok_or("unknown stage"))
        .collect::<Result<Vec<_>, _>>()?;
    SubmissionOrder::checked(sequence)
}

/// Immutable physical inputs available before encoding. Host-owned atlases
/// are imports. A token continues to represent unexposed host commands only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Atlas {
    pub source: Kind,
    pub target: Kind,
    pub capacity: u64,
    pub bytes: u64,
    pub load: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Attachments {
    pub canvas: Option<Kind>,
    /// An exposed final transfer, with a copy or a fullscreen draw.
    pub transfer: Option<(Kind, bool)>,
    pub display: Option<Kind>,
    pub same_target: bool,
    pub opacity: Option<Atlas>,
    pub coverage: Option<Atlas>,
}

impl Attachments {
    fn declare(self, graph: &mut FrameGraph, mask: u16) -> BTreeMap<Stage, Vec<Use>> {
        let mut edges = BTreeMap::<Stage, Vec<Use>>::new();
        let occupied = |stage: Stage| mask & (1 << stage as usize) != 0;
        let mut add = |stage, access| edges.entry(stage).or_default().push(access);
        for (draw, consumer, atlas) in [
            (Stage::OpacitySource, Stage::Opacity, self.opacity),
            (Stage::Coverage, Stage::Canvas, self.coverage),
        ] {
            let Some(atlas) = atlas.filter(|_| occupied(draw)) else {
                continue;
            };
            let source = graph.resource(format!("{draw:?} input"), atlas.source, true);
            let target = graph.resource(format!("{draw:?} atlas"), atlas.target, true);
            let vertices = graph.resource(
                format!("{draw:?} instances"),
                Kind::Buffer {
                    bytes: atlas.capacity,
                },
                true,
            );
            // wgpu stages queue writes before the command buffers.
            add(Stage::Upload, vertices.at(0..atlas.bytes, Access::CopyDst));
            add(draw, vertices.at(0..atlas.bytes, Access::Vertex));
            add(draw, source.all(Access::Sample));
            add(
                draw,
                target.all(if atlas.load {
                    Access::ColorLoad
                } else {
                    Access::Color
                }),
            );
            if occupied(consumer) {
                add(consumer, target.all(Access::Sample));
            }
        }
        let display = self.display.filter(|_| occupied(Stage::Scene)).map(|kind| {
            let id = graph.resource("deferred display", kind, true);
            add(Stage::Scene, id.all(Access::Color));
            id
        });
        if let Some(kind) = self.canvas.filter(|_| occupied(Stage::Canvas)) {
            let id = display
                .filter(|_| self.same_target)
                .unwrap_or_else(|| graph.resource("canvas output", kind, true));
            if let Some(sampled) = display.filter(|_| !self.same_target) {
                // A viewport that cannot replace the background is a sampled
                // image in the painter. Preserve its real producer edge.
                add(Stage::Canvas, sampled.all(Access::Sample));
            }
            add(Stage::Canvas, id.all(Access::ColorLoad));
            if let Some((kind, copy)) = self.transfer.filter(|_| occupied(Stage::Transfer)) {
                let dest = graph.resource("presentation target", kind, true);
                add(
                    Stage::Transfer,
                    id.all(if copy {
                        Access::CopySrc
                    } else {
                        Access::Sample
                    }),
                );
                add(
                    Stage::Transfer,
                    dest.all(if copy { Access::CopyDst } else { Access::Color }),
                );
            }
        }
        edges
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Key {
    window: Option<window::WindowShape>,
    mask: u16,
    attachments: Attachments,
    worker: bool,
}

struct Compiled {
    #[cfg(not(target_family = "wasm"))]
    window: Option<window::WindowOrder>,
    plan: Plan,
    order: SubmissionOrder,
    #[cfg(not(target_family = "wasm"))]
    recording: Option<std::sync::Arc<workers::Costs>>,
}

/// Only descriptors and compiled orders are cached. Never retain a view,
/// a per-frame buffer, a timing ticket or a command encoder here.
#[derive(Default)]
pub(crate) struct Submissions(std::collections::VecDeque<(Key, std::sync::Arc<Compiled>)>);

#[derive(Default)]
pub(crate) struct PreparedSubmission {
    pub mask: u16,
    stages: Option<&'static SubmissionOrder>,
    layout: Option<std::sync::Arc<Compiled>>,
    #[cfg(not(target_family = "wasm"))]
    pub(super) execution: scene_queue::Execution,
}
impl Submissions {
    pub fn prepare(
        &mut self,
        stages: &[(Stage, bool)],
        attachments: Attachments,
        worker: bool,
        window: Option<window::WindowShape>,
    ) -> PreparedSubmission {
        let mask = stages.iter().fold(0u16, |m, &(stage, yes)| {
            m | (u16::from(yes) << stage as usize)
        });
        let mut result = PreparedSubmission {
            mask,
            stages: schedule(mask),
            layout: None,
            #[cfg(not(target_family = "wasm"))]
            execution: Default::default(),
        };
        if window.is_none()
            && attachments.coverage.is_none()
            && attachments.opacity.is_none()
            && attachments.display.is_none()
            && !inspect::active()
        {
            // No additional physical dependencies. Keep the precompiled
            // mask-only path allocation free for ordinary 2D frames.
            return result;
        }
        let key = Key {
            window,
            mask,
            attachments,
            worker,
        };
        let deferred_jobs = key.window.as_ref().map_or(0, window::WindowShape::len);
        let hit = self.0.iter().position(|(old, _)| *old == key);
        let layout = if let Some(index) = hit {
            self.0[index].1.clone()
        } else {
            let stages = result
                .stages
                .map_or_else(|| submission_order(), SubmissionOrder::stages);
            let build = || -> Result<Compiled, String> {
                let Expanded {
                    plan,
                    markers,
                    jobs,
                    links,
                } = expand(stages, mask, attachments, key.window.as_ref())?;
                let order = SubmissionOrder::checked(
                    plan.passes
                        .iter()
                        .filter_map(|p| markers.get(&p.index).copied())
                        .collect(),
                )?;
                #[cfg(not(target_family = "wasm"))]
                let window = window::WindowOrder::new(
                    &plan,
                    &jobs,
                    key.window.as_ref().map_or(0, |w| w.scene_count),
                    links,
                )?;
                #[cfg(target_family = "wasm")]
                let _ = (jobs, links);
                #[cfg(not(target_family = "wasm"))]
                let recording = if attachments.coverage.is_some() {
                    let coverage = plan
                        .passes
                        .iter()
                        .find(|p| markers.get(&p.index) == Some(&Stage::Coverage));
                    let ready = coverage.is_some_and(|pass| {
                        pass.dependencies
                            .iter()
                            .all(|&id| markers.get(&id) == Some(&Stage::Upload))
                    });
                    ready.then(|| std::sync::Arc::new(workers::Costs::new(2)))
                } else {
                    None
                };
                Ok(Compiled {
                    #[cfg(not(target_family = "wasm"))]
                    window,
                    plan,
                    order,
                    #[cfg(not(target_family = "wasm"))]
                    recording,
                })
            };
            let layout = match build() {
                Ok(layout) => std::sync::Arc::new(layout),
                Err(e) => {
                    event(|| serde_json::json!({"type":"submission_error","reason":e}));
                    tracing::warn!(%e, "submission resources failed validation");
                    return result;
                }
            };
            self.0.truncate(15);
            self.0.push_front((key, layout.clone()));
            layout
        };
        observe("planned submission", &layout.plan);
        event(|| {
            serde_json::json!({"type":"submission_plan","cached": hit.is_some(),
            "mask":mask,"worker":worker,"coverage":attachments.coverage.is_some(),
            "deferred_jobs":deferred_jobs})
        });
        result.layout = Some(layout);
        result
    }
}
impl PreparedSubmission {
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn planned(&self) -> Option<&Plan> {
        self.layout.as_ref().map(|v| &v.plan)
    }
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn window_order(&self) -> Option<&window::WindowOrder> {
        self.layout.as_ref()?.window.as_ref()
    }
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn recording(&self) -> Option<std::sync::Arc<workers::Costs>> {
        self.layout
            .as_ref()
            .and_then(|layout| layout.recording.clone())
    }

    pub fn order(&self, actual: u16) -> Option<&SubmissionOrder> {
        self.stage_order(actual, true)
    }

    pub(super) fn stage_order(&self, actual: u16, publish: bool) -> Option<&SubmissionOrder> {
        // A canvas packet may encode to no commands. The actual occupancy
        // always wins, including empty stages carrying transitive edges.
        if actual == self.mask
            && let Some(layout) = &self.layout
        {
            if publish {
                observe("submission", &layout.plan);
            }
            return Some(&layout.order);
        }
        if actual == self.mask && !inspect::active() {
            self.stages
        } else {
            order(actual)
        }
    }
}

pub(super) fn frame(order: &[Stage], mask: u16) -> Result<Plan, String> {
    materialize(order, mask, Attachments::default())
}
fn materialize(order: &[Stage], mask: u16, resources: Attachments) -> Result<Plan, String> {
    Ok(expand(order, mask, resources, None)?.plan)
}
struct Expanded {
    plan: Plan,
    markers: BTreeMap<usize, Stage>,
    jobs: Vec<window::WindowJob>,
    links: Vec<(usize, usize)>,
}
fn expand(
    order: &[Stage],
    mask: u16,
    resources: Attachments,
    scene: Option<&window::WindowShape>,
) -> Result<Expanded, String> {
    let mut markers = BTreeMap::new();
    let mut jobs = Vec::new();
    let mut links = Vec::new();
    let mut graph = FrameGraph::default();
    let mut physical = resources.declare(&mut graph, mask);
    let mut ids = if let Some(scope) = scene {
        scope.resources(&mut graph, &physical)?
    } else {
        Vec::new()
    };
    let mut handles = BTreeMap::<Stage, Resource>::new();
    for &stage in order {
        let mut uses = physical.remove(&stage).unwrap_or_default();
        for parent in stage.inputs() {
            uses.push(
                handles
                    .get(parent)
                    .ok_or("unresolved frame input")?
                    .all(Access::Read),
            );
        }
        let occupied = mask & (1 << stage as usize) != 0;
        let name = if occupied {
            format!("{stage:?}")
        } else {
            format!("{stage:?} (edge)")
        };
        let mut packet = Vec::new();
        if occupied && let Some(scope) = scene {
            if stage == Stage::Scene {
                jobs = scope.append(&mut graph, &mut uses, &mut ids, &mut links)?;
            } else {
                packet = scope.paint(&mut graph, stage, &ids, &mut uses)?;
            }
        }
        let result = graph.resource(format!("{stage:?}"), Kind::Token, false);
        uses.push(result.all(Access::Write));
        let pipe = match stage {
            Stage::Transfer if resources.transfer.is_some_and(|(_, copy)| !copy) => Pipe::Graphics,
            Stage::Upload | Stage::Transfer | Stage::Readback => Pipe::Copy,
            _ => Pipe::Graphics,
        };
        let marker = graph.pass(name, pipe, uses, false);
        for step in packet {
            graph.depends_on(marker, step)?;
        }
        if stage == Stage::Scene {
            for job in &jobs {
                if graph.tasks[job.pass].keep {
                    graph.depends_on(marker, job.pass)?;
                }
            }
        }
        markers.insert(marker, stage);
        handles.insert(stage, result);
    }
    graph.export(*handles.get(&Stage::Readback).ok_or("missing output")?)?;
    let mut plan = if scene.is_some() {
        let movable = jobs
            .iter()
            .filter_map(|job| job.movable.then_some(job.pass))
            .collect::<Vec<_>>();
        graph.compile_bound("window", &movable, &jobs)?
    } else {
        graph.compile(false)?
    };
    let mut counts = BTreeMap::new();
    let mut owners = BTreeMap::new();
    for &(packet, id) in &links {
        *counts.entry(packet).or_insert(0usize) += 1;
        owners.insert(id, packet);
    }
    for p in &mut plan.passes {
        if p.recorded {
            continue;
        }
        let job = jobs
            .binary_search_by_key(&p.index, |j| j.pass)
            .ok()
            .map(|i| &jobs[i]);
        p.order = if markers.contains_key(&p.index) {
            PassOrder::Stage
        } else if owners
            .get(&p.index)
            .is_some_and(|packet| counts[packet] > 1)
        {
            PassOrder::PacketGroup
        } else if let Some(job) = job {
            if !job.movable {
                PassOrder::Attachment
            } else if crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native {
                PassOrder::Movable
            } else {
                PassOrder::Declared
            }
        } else if owners.contains_key(&p.index) {
            PassOrder::EncoderBoundary
        } else {
            p.order
        };
    }
    Ok(Expanded {
        plan,
        markers,
        jobs,
        links,
    })
}
fn schedule(mask: u16) -> Option<&'static SubmissionOrder> {
    static AOT: [OnceLock<Option<SubmissionOrder>>; MASKS] = [const { OnceLock::new() }; MASKS];
    if crate::RenderOptimizer::configured() == crate::RenderOptimizer::Native {
        None
    } else {
        AOT.get(usize::from(mask))?
            .get_or_init(|| decode(mask).ok())
            .as_ref()
    }
}
pub(crate) fn order(mask: u16) -> Option<&'static SubmissionOrder> {
    let plan = schedule(mask);
    if inspect::active()
        && let Ok(graph) = frame(
            plan.map_or_else(|| submission_order(), SubmissionOrder::stages),
            mask,
        )
    {
        observe("submission", &graph);
    }
    plan
}

#[test]
fn rdg_submission_plans_real_atlas_ranges_before_recording() -> Result<(), String> {
    let mut cache = Submissions::default();
    let target = Kind::Attachment {
        size: [640, 360],
        format: wgpu::TextureFormat::Rgba8Unorm,
        samples: 1,
    };
    let coverage = Atlas {
        source: Kind::Image {
            size: [512, 512],
            mips: 1,
            layers: 1,
            format: wgpu::TextureFormat::Rgba8Unorm,
        },
        target,
        capacity: 10 * 92,
        bytes: 3 * 92,
        load: true,
    };
    let mut inputs = Attachments {
        canvas: Some(target),
        transfer: Some((target, true)),
        display: Some(target),
        same_target: true,
        coverage: Some(coverage),
        opacity: None,
    };
    let stages = [
        (Stage::Scene, true),
        (Stage::Coverage, true),
        (Stage::Canvas, true),
        (Stage::Transfer, true),
    ];
    let packet = cache.prepare(&stages, inputs, true, None);
    let layout = packet.layout.as_ref().ok_or("missing layout")?;
    let pass = |stage| {
        layout
            .plan
            .passes
            .iter()
            .find(|p| layout.order.stages()[p.index] == stage)
            .ok_or("missing stage")
    };
    let upload = pass(Stage::Upload)?;
    let draw = pass(Stage::Coverage)?;
    let scene = pass(Stage::Scene)?;
    let canvas = pass(Stage::Canvas)?;
    assert_eq!(draw.dependencies, [upload.index]);
    assert!(
        canvas.dependencies.contains(&draw.index) && canvas.dependencies.contains(&scene.index)
    );
    assert!(layout.plan.allocated_bytes == 0);
    let find = |p: &Scheduled, access| {
        p.uses
            .iter()
            .find(|u| u.access == access)
            .cloned()
            .ok_or("missing physical access")
    };
    let transfer = pass(Stage::Transfer)?;
    assert_eq!(
        find(transfer, Access::CopySrc)?.resource,
        find(canvas, Access::ColorLoad)?.resource
    );
    assert_eq!(transfer.pipe, Pipe::Copy);
    let blit = cache.prepare(
        &stages,
        Attachments {
            transfer: Some((target, false)),
            ..inputs
        },
        true,
        None,
    );
    let blit = blit.layout.as_ref().ok_or("missing blit plan")?;
    let draw_transfer = blit
        .plan
        .passes
        .iter()
        .find(|p| blit.order.stages()[p.index] == Stage::Transfer)
        .ok_or("missing final draw")?;
    assert_eq!(draw_transfer.pipe, Pipe::Graphics);
    find(draw_transfer, Access::Sample)?;
    find(draw_transfer, Access::Color)?;
    let vertices = find(draw, Access::Vertex)?;
    assert_eq!(vertices.range, 0..276);
    assert_eq!(vertices.resource, find(upload, Access::CopyDst)?.resource);
    assert_eq!(
        find(draw, Access::ColorLoad)?.resource,
        find(canvas, Access::Sample)?.resource
    );
    assert_eq!(
        find(scene, Access::Color)?.resource,
        find(canvas, Access::ColorLoad)?.resource
    );
    #[cfg(not(target_family = "wasm"))]
    assert!(packet.recording().is_some());
    let repeat = cache.prepare(&stages, inputs, true, None);
    assert!(std::sync::Arc::ptr_eq(
        layout,
        repeat.layout.as_ref().unwrap()
    ));
    inputs.coverage.as_mut().unwrap().bytes -= 92;
    let changed = cache.prepare(&stages, inputs, true, None);
    assert!(!std::sync::Arc::ptr_eq(
        layout,
        changed.layout.as_ref().unwrap()
    ));
    let actual = packet.mask & !(1 << Stage::Canvas as usize);
    assert_eq!(
        packet.order(actual).map(SubmissionOrder::stages),
        schedule(actual).map(SubmissionOrder::stages)
    );
    for n in 1..=25 {
        inputs.coverage.as_mut().unwrap().capacity = 92 * (n + 10);
        cache.prepare(&stages, inputs, false, None);
    }
    assert_eq!(cache.0.len(), 16);
    assert!(packet.order(packet.mask).is_some());
    inputs.coverage.as_mut().unwrap().bytes = u64::from(u32::MAX);
    let bad = cache.prepare(&stages, inputs, false, None);
    assert!(bad.layout.is_none());
    Ok(())
}

#[test]
fn checked_frame_order_uses_actual_dependencies() -> Result<(), String> {
    let expected = submission_order();
    assert_eq!(MASKS, 1 << expected.len());
    let mut bad = expected.to_vec();
    bad.swap(0, 1);
    assert!(SubmissionOrder::checked(bad).is_err());
    assert!(SubmissionOrder::checked(vec![Stage::Upload; expected.len()]).is_err());
    assert!(SubmissionOrder::checked(expected[1..].to_vec()).is_err());
    assert!(decode(u16::MAX).is_err());
    for mask in 0..MASKS as u16 {
        let plan = decode(mask)?;
        assert_eq!(plan.stages().last(), Some(&Stage::Readback));
        let pos = |stage| plan.stages().iter().position(|s| *s == stage).unwrap();
        assert!(pos(Stage::Opacity) < pos(Stage::Canvas));
        assert!(pos(Stage::Canvas) < pos(Stage::Transfer));
        if usize::from(mask) == MASKS - 1 {
            assert!(pos(Stage::Coverage) < pos(Stage::Scene));
        }
        #[cfg(xrg_live)]
        {
            let mut ids = BTreeMap::new();
            let mut graph = xrg_plans::graph::RenderGraph::default();
            for &stage in expected {
                let inputs = stage.inputs().iter().map(|i| ids[i]).collect::<Vec<_>>();
                ids.insert(
                    stage,
                    graph.weighted(&format!("frame.{stage:?}"), &inputs, stage.weight(mask))?,
                );
            }
            graph.output(ids[&Stage::Readback])?;
            let (live, _) = graph.compile(false)?;
            assert!(
                live.order
                    .iter()
                    .map(|id| expected[id.index()])
                    .eq(plan.stages().iter().copied()),
                "stale precompiled XRG mask {mask}"
            );
        }
    }
    Ok(())
}
