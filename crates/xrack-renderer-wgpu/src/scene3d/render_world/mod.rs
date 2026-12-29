//! Per-device planning for the common SceneGpu. SceneView3D owns ordinary streams;
//! streamed actors join the same viewport via its pre-color stage. Native and
//! optional MLIR scheduling are checked against the same immutable view facts.
pub(super) mod calibration;
pub(in crate::scene3d) mod triangles;
use super::shadow::ShadowAtlas;
use crate::render_graph::PassGraph;
use std::collections::VecDeque;
use xrack_runtime::scene3d::forward_view::{Pass, View};
use xrack_runtime::scene3d::{SceneLight, ShadowRadius, ShadowSamplePattern};
pub(super) mod draws;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown", not(feature = "web-3d"))))]
pub(super) mod receiver;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) struct Plan {
    pub ao_first: bool,
    pub geometry_first: bool,
    pub receiver_taps: u8,
    pub single_shadow: bool,
    pub tasks: usize,
}

// Stages::execution_order has already checked the complete dependency order,
// including the contiguous geometry, AO and indirect lighting regions.
#[cfg(any(test, all(xrg_experiment, xrg_live)))]
fn compatible(view: View, reference: Plan, proposed: Plan, reorder: bool) -> bool {
    proposed.tasks == reference.tasks
        && (!proposed.geometry_first || (reorder && view.geometry && !view.world))
        && (!proposed.ao_first || (reorder && view.shadow && (view.evaluate || view.soften)))
        && (proposed.receiver_taps == 0 && !proposed.single_shadow
            || proposed.receiver_taps == reference.receiver_taps
                && proposed.single_shadow == reference.single_shadow)
}
fn schedule(view: View, overlap: bool) -> Result<Plan, String> {
    // Keep the reference planner independent of XRG. Propagate the longest
    // producer cost and use declaration order for equal-weight branches.
    let mut graph = PassGraph::default();
    let stages = view.describe(overlap, |pass, deps: &[(Pass, u32)], weight| {
        let cost = weight + deps.iter().map(|d| d.1).max().unwrap_or_default();
        let node = (pass, cost);
        if deps.len() > 1 {
            let mut sorted = deps.to_vec();
            sorted.sort_by_key(|d| std::cmp::Reverse(d.1));
            graph.add(node, &sorted);
        } else {
            graph.add(node, deps);
        }
        Ok(node)
    })?;
    let order = graph.order(&[stages.output], |(pass, _)| u8::from(pass.raster()))?;
    let (ao_first, geometry_first) = stages.execution_order(&order)?;
    let receiver_taps = if view.shadow
        && overlap
        && (17..=128).contains(&view.lights)
        && (view.single_shadow || view.lights <= 32)
        && matches!(view.pcf, 4 | 8 | 16)
    {
        view.pcf
    } else {
        0
    };
    Ok(Plan {
        ao_first,
        receiver_taps,
        single_shadow: receiver_taps != 0 && view.single_shadow,
        geometry_first,
        tasks: order.len(),
    })
}
pub(super) struct Planner {
    reorder: bool,
    pub preload: bool,
    pub reuse: bool,
    specialize: bool,
    overlap: bool,
    trace: bool,
    #[cfg(all(xrg_experiment, xrg_live))]
    mlir: Option<xrg_plans::graph::cost::Device>,
    #[cfg(all(xrg_experiment, xrg_live))]
    features_only: bool,
    #[cfg(all(xrg_experiment, xrg_live))]
    measured: VecDeque<(View, xrg_plans::graph::view::ForwardChoice, Plan)>,
    #[cfg(all(xrg_experiment, xrg_live))]
    previous: Option<View>,
    // A plain view and an opt-in feature can have identical resolved facts.
    // Keep a previous Rust hit from bypassing the compiler for the latter.
    entries: VecDeque<(View, bool, Plan)>,
}
impl Planner {
    pub fn new(device: &wgpu::Device) -> Option<Self> {
        let mode = crate::optimization::setting("XRACK_XRG_VIEW").unwrap_or_default();
        if mode == "off" {
            return None;
        }
        let info = device.adapter_info();
        let overlap = matches!(
            info.device_type,
            wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
        ) || (info.device_type != wgpu::DeviceType::Cpu
            && info.transient_saves_memory == Some(true));
        let reuse = !matches!(mode.as_str(), "order" | "receiver" | "joint" | "rust");
        #[cfg(all(xrg_experiment, xrg_live))]
        let features_only = mode.is_empty() && std::env::var_os("XRACK_XRG").is_none();
        Some(Self {
            reorder: mode != "receiver",
            specialize: mode != "order",
            preload: reuse && overlap,
            reuse,
            overlap,
            #[cfg(all(xrg_experiment, xrg_live))]
            mlir: (features_only || use_mlir()).then(|| super::xrg_view::profile(device)),
            #[cfg(all(xrg_experiment, xrg_live))]
            features_only,
            #[cfg(all(xrg_experiment, xrg_live))]
            measured: VecDeque::new(),
            #[cfg(all(xrg_experiment, xrg_live))]
            previous: None,
            trace: std::env::var_os("XRACK_XRG_DUMP").is_some(),
            entries: VecDeque::new(),
        })
    }
    fn compile(&self, view: View, compiler: bool) -> Result<Plan, String> {
        let reference = schedule(view, self.overlap)?;
        if !compiler {
            crate::feature_profile::decision("forward", "native schedule");
            if self.trace {
                eprintln!("xrg-view Rust {view:?} {reference:?}");
            }
            return Ok(reference);
        }
        self.lower(
            view,
            reference,
            #[cfg(all(xrg_experiment, xrg_live))]
            xrg_plans::graph::view::ForwardChoice::Joint,
        )
    }
    #[cfg(all(xrg_experiment, xrg_live))]
    pub(super) fn measured(
        &mut self,
        choice: xrg_plans::graph::view::ForwardChoice,
        reference: Plan,
    ) -> Plan {
        let Some(view) = self.previous else {
            return reference;
        };
        if self.mlir.is_none()
            || choice == xrg_plans::graph::view::ForwardChoice::Joint
            || reference.tasks == 0
        {
            return reference;
        }
        if let Some((_, _, plan)) = self
            .measured
            .iter()
            .find(|(v, c, _)| *v == view && *c == choice)
        {
            return *plan;
        }
        let plan = self.lower(view, reference, choice).unwrap_or(reference);
        self.measured.truncate(31);
        self.measured.push_front((view, choice, plan));
        plan
    }
    fn lower(
        &self,
        view: View,
        reference: Plan,
        #[cfg(all(xrg_experiment, xrg_live))] choice: xrg_plans::graph::view::ForwardChoice,
    ) -> Result<Plan, String> {
        #[cfg(all(xrg_experiment, xrg_live))]
        if let Some(device) = self.mlir {
            use xrg_plans::graph::{Backend, view::compile_forward};
            match compile_forward(view, device, Backend::Mlir, self.trace, choice) {
                Ok((opt, t, geometry_first)) => {
                    let plan = Plan {
                        geometry_first,
                        ao_first: opt.ao_first,
                        receiver_taps: opt.receiver_taps,
                        single_shadow: opt.single_shadow,
                        tasks: opt.tasks,
                    };
                    let reorder = choice == xrg_plans::graph::view::ForwardChoice::Joint;
                    if compatible(view, reference, plan, reorder) {
                        crate::feature_profile::decision("forward", "MLIR schedule");
                        if self.trace {
                            eprintln!(
                                "xrg-view MLIR {view:?} {plan:?} choice={choice:?} compile_ns={}\n{}",
                                t.total_ns, t.dump
                            );
                        }
                        return Ok(plan);
                    }
                    tracing::warn!(
                        ?plan,
                        ?reference,
                        "XRG forward plan violates the execution contract"
                    );
                }
                Err(error) => tracing::warn!(%error,"XRG forward fallback"),
            }
        }
        crate::feature_profile::decision("forward", "compiler fallback");
        if self.trace {
            eprintln!("xrg-view Rust {view:?} {reference:?}");
        }
        Ok(reference)
    }

    fn uses_compiler(&self, registered: bool) -> bool {
        #[cfg(all(xrg_experiment, xrg_live))]
        {
            self.mlir.is_some() && (!self.features_only || registered)
        }
        #[cfg(not(all(xrg_experiment, xrg_live)))]
        {
            let _ = registered;
            false
        }
    }
    pub fn schedules_geometry(&self, groups: crate::render_feature::NativeGroups) -> bool {
        self.reorder && (groups.geometry_path().is_some() || self.uses_compiler(groups.selected()))
    }
    pub fn plan(&mut self, lights: &[SceneLight], mut view: View, registered: bool) -> Plan {
        view.lights = lights.len().min(128) as u8;
        view.single_shadow = one_sun(lights, |i| lights[i].casts_shadow);
        view.pcf = taps(lights, |i| lights[i].casts_shadow);
        let compiler = self.uses_compiler(registered);
        if crate::rdg::capturing() {
            use crate::rdg::{Access, FrameGraph, Kind, Pipe, Resource};
            let mut frame = FrameGraph::default();
            if let Ok(stages) = view.describe(self.overlap, |p, inputs: &[Resource], _| {
                let name = format!("{p:?}");
                let out = frame.resource(&name, Kind::Token, false);
                let deps = inputs
                    .iter()
                    .map(|id| id.all(Access::Read))
                    .chain([out.all(Access::Write)]);
                let pipe = if matches!(
                    p,
                    Pass::Clusters | Pass::Classify | Pass::Prefix | Pass::Emit
                ) {
                    Pipe::Compute
                } else {
                    Pipe::Graphics
                };
                frame.pass(name, pipe, deps, false);
                Ok(out)
            }) && let Ok(plan) = frame
                .export(stages.output)
                .and_then(|()| frame.compile(false))
            {
                crate::rdg::observe("forward dependencies", &plan);
            }
        }
        #[cfg(all(xrg_experiment, xrg_live))]
        {
            self.previous = compiler.then_some(view);
        }
        if let Some((_, _, plan)) = self
            .entries
            .iter()
            .find(|(k, c, _)| k == &view && *c == compiler)
        {
            crate::feature_profile::decision("forward", "cached schedule");
            return *plan;
        }
        let mut plan = self.compile(view, compiler).unwrap_or_default();
        plan.ao_first &= self.reorder;
        if !self.specialize {
            plan.receiver_taps = 0;
            plan.single_shadow = false;
        }
        self.entries.push_front((view, compiler, plan));
        self.entries.truncate(32);
        plan
    }
}
fn one_sun(lights: &[SceneLight], active: impl Fn(usize) -> bool) -> bool {
    use xrack_runtime::scene3d::SceneLightSource;
    let mut casters = lights.iter().enumerate().filter(|(i, _)| active(*i));
    matches!(
        casters.next(),
        Some((
            _,
            SceneLight {
                source: SceneLightSource::Directional { .. },
                ..
            }
        ))
    ) && casters.next().is_none()
}

/// One immutable description for light upload, shader selection, preloading
/// and the draw pipeline key. No caller can select a shader by taps alone.
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub(super) struct Receiver {
    pub taps: u8,
    pub global: bool,
    pub single: bool,
}
impl Plan {
    pub fn bind(self, lights: &[SceneLight], atlas: &ShadowAtlas, reuse: bool) -> Receiver {
        // The unrolled fixed-layer PCF kernel cannot translate individual
        // taps across virtual pages. Keep the page-aware receiver in that case.
        if atlas.paged {
            return Receiver::default();
        }
        let taps = certified(self.receiver_taps, lights, &atlas.slots);
        if taps == 0 {
            return Receiver::default();
        }
        let single =
            self.single_shadow && atlas.single_layer && one_sun(lights, |i| atlas.slots[i] != 0);
        // The general atlas variant uses a single mask word. A candidate
        // rejected by the allocator cannot publish a wide light list to it.
        if !single && lights.len() > 32 {
            return Receiver::default();
        }
        Receiver {
            taps,
            global: reuse && lights.iter().all(|l| l.scope.packed() == 0),
            single,
        }
    }
}
// Check the actual atlas bindings again after cache reuse and light selection.
pub(super) fn certified(requested: u8, lights: &[SceneLight], slots: &[u8]) -> u8 {
    if requested != 0
        && (17..=128).contains(&lights.len())
        && slots.len() >= lights.len()
        && taps(lights, |i| slots[i] != 0) == requested
    {
        requested
    } else {
        0
    }
}

/// Reuse geometry already resident after the shadow and depth producers.
/// No new asset or material uploads. Compile only supported, built-in draws.
pub(super) fn prepare_resident(
    device: &wgpu::Device,
    meshes: &super::MeshCache,
    pipelines: &mut super::Pipelines,
    draws: &super::MeshColorDraws<'_>,
    output: super::ColorOutput<'_>,
) {
    use super::{ColorOutput, Deformation, Mesh3D, mesh_color_surface};
    use std::sync::Arc;
    let mut keys = Vec::new();
    let animated = draws.geometry.deformations.iter().any(Option::is_some);
    for (i, obj) in draws.objects.iter().enumerate().take(4096) {
        let Mesh3D::Imported(asset) = &obj.mesh else {
            continue;
        };
        if !asset.capture_sources().is_empty()
            || asset.uses_item_textures()
            || obj.mesh.model_blend().is_some()
        {
            continue;
        }
        let Some(entry) = meshes.imported.get(&(Arc::as_ptr(asset) as usize, false)) else {
            continue;
        };
        let mesh = &entry.buffer;
        let mode = draws
            .geometry
            .deformation_for(i as u32, output.raster)
            .map_or_else(
                || {
                    if obj.mesh.influences().is_some() {
                        Deformation::Skin
                    } else {
                        Deformation::Rigid
                    }
                },
                |b| b.mode,
            );
        for part in mesh.parts.iter() {
            if !part.visible
                || part.surface.transmission
                || part.surface.blend
                || part.material.program(false).is_some()
            {
                continue;
            }
            let out = ColorOutput {
                reverse_winding: output.reverse_winding ^ obj.is_reflected(),
                ..output
            };
            // A material may first be visible on a rigid object and later
            // on an animated instance. Prime the compatible layout as well.
            for mode in [
                Some(mode),
                (mode == Deformation::Rigid && animated).then_some(Deformation::Skin),
            ]
            .into_iter()
            .flatten()
            {
                let surface = mesh_color_surface(mesh, part.surface, mode, out);
                let alternate =
                    if mode == Deformation::Skin && !surface.texture_maps && !surface.alpha_mask {
                        use xrack_runtime::scene3d::MeshCullMode;
                        Some(super::Surface {
                            cull: if surface.cull == MeshCullMode::None {
                                MeshCullMode::Back
                            } else {
                                MeshCullMode::None
                            },
                            ..surface
                        })
                    } else {
                        None
                    };
                for surface in [Some(surface), alternate].into_iter().flatten() {
                    let key = (surface, mode, out.reverse_winding);
                    if !keys.contains(&key) {
                        keys.push(key);
                        let _ = pipelines.get(device, surface, out, mode, None);
                        if keys.len() == 16 {
                            return;
                        }
                    }
                }
            }
        }
    }
}

fn taps(lights: &[SceneLight], active: impl Fn(usize) -> bool) -> u8 {
    let mut taps = 0;
    for (_, light) in lights.iter().enumerate().filter(|(i, _)| active(*i)) {
        let s = light.shadow;
        let n = s.filter.taps() as u8;
        // The specialized PCF receiver has a fixed radius and no blocker search.
        if s.filter == xrack_runtime::scene3d::ShadowFilter::Pcss
            || !matches!(n, 4 | 8 | 16)
            || (taps != 0 && n != taps)
            || s.pattern != ShadowSamplePattern::Fixed
            || !matches!(s.radius,ShadowRadius::Texels(r) if r.is_finite() && r>0.)
        {
            return 0;
        }
        taps = n;
    }
    taps
}

#[cfg(all(xrg_experiment, xrg_live))]
pub(super) fn use_mlir() -> bool {
    match crate::optimization::setting("XRACK_XRG_VIEW").as_deref() {
        Ok("off" | "rust") => false,
        Ok("order" | "receiver" | "joint" | "prepared" | "auto" | "tune" | "mlir") => true,
        _ => crate::optimization::setting("XRACK_XRG").as_deref() == Ok("live-mlir"),
    }
}

/// A short and a long kernel write disjoint ranges. Keep the Rust schedule
/// when native MLIR support is not linked or rejects this device's plan.
pub(super) fn visibility_order(
    small: bool,
    large: bool,
    long_first: bool,
) -> Option<[Option<usize>; 2]> {
    let native = match (small, large, long_first) {
        (false, false, _) => return None,
        (true, false, _) => [Some(0), None],
        (false, true, _) => [Some(1), None],
        (true, true, true) => [Some(1), Some(0)],
        (true, true, false) => [Some(0), Some(1)],
    };
    #[cfg(all(xrg_experiment, xrg_live))]
    if use_mlir() {
        let dump = std::env::var_os("XRACK_XRG_DUMP").is_some();
        if let Ok((order, t)) = xrg_plans::graph::view::visibility_order(
            small,
            large,
            long_first,
            xrg_plans::graph::Backend::Mlir,
            dump,
        ) && (order == native || (small && large && order == [native[1], native[0]]))
        {
            if dump {
                eprintln!("xrg-visibility {order:?}\n{}", t.dump);
            }
            return Some(order);
        }
    }
    Some(native)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_plan_accepts_legal_reordering_and_rejects_wrong_resources() {
        let mut view = View {
            shadow: true,
            geometry: true,
            evaluate: true,
            ..Default::default()
        };
        let reference = schedule(view, false).unwrap();
        let alternative = Plan {
            ao_first: true,
            geometry_first: true,
            ..reference
        };
        assert!(compatible(view, reference, alternative, true));
        assert!(!compatible(view, reference, alternative, false));
        assert!(!compatible(
            view,
            reference,
            Plan {
                receiver_taps: 16,
                ..alternative
            },
            true
        ));
        assert!(!compatible(
            view,
            reference,
            Plan {
                tasks: 0,
                ..alternative
            },
            true
        ));
        view.world = true;
        assert!(!compatible(view, reference, alternative, true));
    }

    #[test]
    fn forward_view_preserves_ties_and_world_dependencies() -> Result<(), String> {
        // Depth and softening each add one unit. A tie with the atlas keeps
        // shadow first, even if geometry runs ahead of both branches.
        for world in [false, true] {
            for overlap in [false, true] {
                for samples in [2, 3, 32] {
                    let view = View {
                        geometry: true,
                        world,
                        shadow: true,
                        depth: true,
                        evaluate: true,
                        soften: true,
                        samples,
                        lights: 17,
                        pcf: 8,
                        ..View::default()
                    };
                    let native = schedule(view, overlap)?;
                    assert_eq!(native.geometry_first, overlap && !world);
                    assert_eq!(native.ao_first, overlap && samples > 2);
                    assert_eq!(native.tasks, 9 + usize::from(world));
                    #[cfg(xrg_experiment)]
                    {
                        use xrg_plans::graph::{
                            Backend,
                            cost::{Device, Memory},
                            view::{ForwardChoice, compile_forward},
                        };
                        let device = Device {
                            memory: if overlap {
                                Memory::Discrete
                            } else {
                                Memory::Software
                            },
                            shared: 16384,
                            lanes: 256,
                            wave: 0,
                        };
                        for backend in [Backend::Rust, Backend::Mlir]
                            .into_iter()
                            .filter(|b| b.available())
                        {
                            let (plan, _, geometry_first) = compile_forward(
                                view,
                                device,
                                backend,
                                false,
                                ForwardChoice::Joint,
                            )?;
                            assert_eq!(geometry_first, native.geometry_first);
                            assert_eq!(plan.ao_first, native.ao_first);
                            assert_eq!(plan.tasks, native.tasks);
                            assert_eq!(plan.receiver_taps, native.receiver_taps);
                            assert_eq!(plan.single_shadow, native.single_shadow);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn cached_imports_and_world_preserve_the_forward_boundary() -> Result<(), String> {
        let mut view = View {
            geometry: false,
            world: false,
            depth: true,
            evaluate: true,
            soften: false,
            indirect: Default::default(),
            shadow: true,
            resolve: true,
            samples: 16,
            lights: 30,
            pcf: 16,
            single_shadow: true,
        };
        for overlap in [false, true] {
            for world in [false, true] {
                for (depth, evaluate, soften) in [
                    (true, true, true),
                    (true, true, false),
                    (false, true, false),
                    (false, false, true),
                    (false, false, false),
                ] {
                    view.world = world;
                    view.depth = depth;
                    view.evaluate = evaluate;
                    view.soften = soften;
                    let plan = schedule(view, overlap)?;
                    assert_eq!(
                        plan.tasks,
                        4 + [world, depth, evaluate, soften]
                            .into_iter()
                            .filter(|b| *b)
                            .count()
                    );
                    assert_eq!(plan.ao_first, overlap && evaluate);
                    assert_eq!(plan.receiver_taps, if overlap { 16 } else { 0 });
                    #[cfg(all(xrg_experiment, xrg_live))]
                    {
                        use xrg_plans::graph::{
                            Backend,
                            cost::{Device, Memory},
                            view::{ForwardChoice, compile_forward},
                        };
                        let device = Device {
                            memory: if overlap {
                                Memory::Tile
                            } else {
                                Memory::Software
                            },
                            shared: 16384,
                            lanes: 256,
                            wave: 0,
                        };
                        let compile =
                            |choice| compile_forward(view, device, Backend::Mlir, false, choice);
                        let (other, _, early) = compile(ForwardChoice::Joint)?;
                        assert_eq!(early, plan.geometry_first);
                        for variant in [ForwardChoice::Original, ForwardChoice::Receiver] {
                            let (specialized, _, early) = compile(variant)?;
                            assert!(!early);
                            assert!(!specialized.ao_first);
                            assert_eq!(specialized.tasks, plan.tasks);
                            let allow = variant == ForwardChoice::Receiver;
                            assert_eq!(
                                specialized.receiver_taps,
                                if allow { plan.receiver_taps } else { 0 }
                            );
                            assert_eq!(specialized.single_shadow, allow && plan.single_shadow);
                        }
                        assert_eq!(plan.single_shadow, other.single_shadow);
                        assert_eq!(
                            (plan.ao_first, plan.tasks, plan.receiver_taps),
                            (other.ao_first, other.tasks, other.receiver_taps)
                        );
                    }
                }
            }
        }
        view.depth = true;
        assert!(schedule(view, true).is_err());
        view.depth = false;
        view.lights = 128;
        assert!(schedule(view, true)?.single_shadow);
        view.single_shadow = false;
        for (lights, pcf) in [(16, 16), (33, 16), (18, 32), (17, 0)] {
            view.lights = lights;
            view.pcf = pcf;
            assert_eq!(schedule(view, true)?.receiver_taps, 0);
        }
        Ok(())
    }
}
