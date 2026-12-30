//! Dependencies for the forward view. A clean cached image is an import,
//! never a new write. The executor accepts only contiguous AO subgraphs.
use super::{Op, RenderGraph, Timing, cost::Device};
use xrack_core::forward_view::{Pass, View as ForwardView};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct View {
    pub world: bool,
    pub shadow: bool,
    pub depth: bool,
    pub evaluate: bool,
    pub soften: bool,
    pub resolve: bool,
    pub samples: u32,
    pub lights: u8,
    pub pcf: u8,
    pub single_shadow: bool,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Plan {
    pub ao_first: bool,
    pub receiver_taps: u8,
    pub single_shadow: bool,
    pub tasks: usize,
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) enum Role {
    Other,
    Atlas(u8, bool),
    Clusters(u8),
    Forward,
}
/// A measured alternative limits scheduling freedom, never resources or dependencies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ForwardChoice {
    Original,
    Receiver,
    #[default]
    Joint,
}
impl View {
    pub fn compile(self, device: Device, dump: bool) -> Result<(Plan, Timing), String> {
        self.compile_choice(device, dump, ForwardChoice::Joint)
    }
    pub fn compile_choice(
        self,
        device: Device,
        dump: bool,
        choice: ForwardChoice,
    ) -> Result<(Plan, Timing), String> {
        self.compile_geometry(device, dump, choice, false)
            .map(|(p, t, _)| (p, t))
    }

    /// A native index producer must finish before the forward pass. Its
    /// three dispatches are contiguous and consume no shading resources.
    /// An imported world can provide depth, so keep that dependency explicit.
    pub fn compile_geometry(
        self,
        device: Device,
        dump: bool,
        choice: ForwardChoice,
        geometry: bool,
    ) -> Result<(Plan, Timing, bool), String> {
        let view = ForwardView {
            geometry,
            world: self.world,
            shadow: self.shadow,
            depth: self.depth,
            evaluate: self.evaluate,
            soften: self.soften,
            indirect: Default::default(),
            resolve: self.resolve,
            samples: self.samples,
            lights: self.lights,
            pcf: self.pcf,
            single_shadow: self.single_shadow,
        };
        compile_forward(view, device, dump, choice)
    }
}

/// Lower the same producer declarations used by the native renderer. Compiler
/// roles carry the extra facts needed by shadow receiver specialization.
pub fn compile_forward(
    view: ForwardView,
    device: Device,
    dump: bool,
    choice: ForwardChoice,
) -> Result<(Plan, Timing, bool), String> {
    let mut graph = RenderGraph::default();
    let overlap = device.supports_overlap() && choice == ForwardChoice::Joint;
    let stages = view.describe(overlap, |pass, inputs, weight| {
        let label = match pass {
            Pass::Shadow => "shadow.atlas",
            Pass::Depth => "ao.depth",
            Pass::Evaluate => "ao.evaluate",
            Pass::Soften => "ao.soften",
            Pass::Clusters => "lighting.clusters",
            Pass::World => "world.pre_color",
            Pass::Classify => "geometry.classify",
            Pass::Prefix => "geometry.prefix",
            Pass::Emit => "geometry.emit",
            Pass::Forward => "view.forward",
            Pass::TraceIndirect => "ssgi.trace",
            Pass::DenoiseIndirect => "ssgi.denoise",
            Pass::BounceIndirect => "ssgi.bounce",
            Pass::CompositeIndirect => "ssgi.composite",
            Pass::Resolve => "display.resolve",
        };
        if pass.raster() {
            graph.add(label, Op::Raster, inputs)
        } else {
            graph.weighted(label, inputs, weight)
        }
    })?;
    if let Some(id) = stages.shadow {
        let taps = if choice == ForwardChoice::Original {
            0
        } else {
            view.pcf
        };
        graph.nodes[id.index()].role = Role::Atlas(taps, view.single_shadow);
    }
    if let Some(id) = stages.clusters {
        graph.nodes[id.index()].role = Role::Clusters(view.lights);
    }
    graph.nodes[stages.forward.index()].role = Role::Forward;
    graph.output(stages.output)?;
    let (schedule, timing) = graph.compile(dump)?;
    let (ao_first, geometry_first) = stages.execution_order(&schedule.order)?;
    let receiver_taps = if device.supports_overlap() {
        schedule.receiver_taps
    } else {
        0
    };
    Ok((
        Plan {
            ao_first,
            receiver_taps,
            single_shadow: receiver_taps != 0 && schedule.single_shadow,
            tasks: graph.count(),
        },
        timing,
        geometry_first,
    ))
}
/// Independent workgroups produce disjoint indirect argument and vertex
/// slices. Color submission consumes both in original scene order.
pub fn visibility_order(
    short: bool,
    long: bool,
    long_first: bool,
    dump: bool,
) -> Result<([Option<usize>; 2], Timing), String> {
    if !short && !long {
        return Err("empty visibility packet".into());
    }
    let mut graph = RenderGraph::default();
    let mut groups = Vec::new();
    for (i, enabled) in [short, long].into_iter().enumerate() {
        if enabled {
            let id = graph.weighted(
                ["instances.short", "instances.long"][i],
                &[],
                1 + u32::from((i == 1) == long_first),
            )?;
            groups.push((id, i));
        }
    }
    let deps = groups.iter().map(|&(id, _)| id).collect::<Vec<_>>();
    let tail = graph.add("instances.draw_indirect", Op::Raster, &deps)?;
    graph.output(tail)?;
    let (plan, timing) = graph.compile(dump)?;
    if plan.order.last() != Some(&tail) || plan.order.len() != groups.len() + 1 {
        return Err("incomplete visibility schedule".into());
    }
    let mut dispatches = [None; 2];
    for (slot, task) in plan.order[..groups.len()].iter().enumerate() {
        let &(_, i) = groups
            .iter()
            .find(|(id, _)| id == task)
            .ok_or("unexpected visibility dependency")?;
        dispatches[slot] = Some(i);
    }
    Ok((dispatches, timing))
}

#[cfg(all(test, xrg_live))]
mod tests {
    #[test]
    fn render_feature_indirect_stays_between_forward_and_display() -> Result<(), String> {
        use xrack_core::forward_view::Indirect;
        let device = Device {
            memory: Memory::Tile,
            shared: 16384,
            lanes: 256,
            wave: 0,
        };
        for (indirect, extra) in [
            (Indirect::Off, 0),
            (Indirect::Filtered, 3),
            (Indirect::Bounce, 4),
        ] {
            for resolve in [false, true] {
                let view = ForwardView {
                    indirect,
                    resolve,
                    shadow: true,
                    depth: true,
                    evaluate: true,
                    samples: 8,
                    lights: 20,
                    pcf: 8,
                    single_shadow: true,
                    ..Default::default()
                };
                {
                    let (plan, _, early) =
                        compile_forward(view, device, false, ForwardChoice::Joint)?;
                    assert_eq!(plan.tasks, 5 + extra + usize::from(resolve));
                    assert!(plan.ao_first && plan.single_shadow && !early);
                    assert_eq!(plan.receiver_taps, 8);
                }
            }
        }
        Ok(())
    }

    #[test]
    fn shared_shadow_images_cannot_be_assumed_private() -> Result<(), String> {
        for (shared, exported) in [(true, false), (false, true), (false, false)] {
            let mut graph = RenderGraph::default();
            let atlas = graph.add("atlas", Op::Task, &[])?;
            graph.nodes[atlas.index()].role = Role::Atlas(16, true);
            let mask = graph.add("mask", Op::Task, &[])?;
            graph.nodes[mask.index()].role = Role::Clusters(30);
            let color = graph.add("forward", Op::Raster, &[atlas, mask])?;
            graph.nodes[color.index()].role = Role::Forward;
            graph.output(color)?;
            if shared {
                let consumer = graph.add("debug", Op::Raster, &[atlas])?;
                graph.output(consumer)?;
            }
            if exported {
                graph.output(atlas)?;
            }
            {
                let (plan, _) = graph.compile(false)?;
                assert_eq!(plan.receiver_taps, 16);
                assert_eq!(plan.single_shadow, !shared && !exported);
            }
        }
        Ok(())
    }

    #[test]
    fn disjoint_visibility_dispatches_do_not_reorder_draws() -> Result<(), String> {
        for (short, long, prioritize_long, expected) in [
            (true, false, false, [Some(0), None]),
            (false, true, false, [Some(1), None]),
            (true, true, true, [Some(1), Some(0)]),
            (true, true, false, [Some(0), Some(1)]),
        ] {
            {
                assert_eq!(
                    visibility_order(short, long, prioritize_long, false)?.0,
                    expected
                );
            }
        }
        assert!(visibility_order(false, false, false, false).is_err());
        Ok(())
    }
    use super::super::cost::Memory;
    use super::*;
    #[test]
    fn specialize_only_matching_live_inputs() -> Result<(), String> {
        let device = Device {
            memory: Memory::Tile,
            shared: 16384,
            lanes: 256,
            wave: 0,
        };
        for lights in [0, 16, 17, 32, 33, 128] {
            for pcf in [0, 1, 4, 8, 16, 32, 64] {
                let view = View {
                    world: true,
                    shadow: true,
                    depth: false,
                    evaluate: false,
                    soften: false,
                    samples: 0,
                    lights,
                    pcf,
                    single_shadow: true,
                    resolve: true,
                };
                let (plan, t) = view.compile(device, true)?;
                let supported = (17..=128).contains(&lights) && matches!(pcf, 4 | 8 | 16);
                assert_eq!(plan.receiver_taps, if supported { pcf } else { 0 });
                assert_eq!(plan.single_shadow, supported);
                #[cfg(xrg_live)]
                {
                    assert_eq!(t.dump.contains("xrg.receiver_taps"), supported);
                    assert_eq!(t.dump.contains("xrg.single_shadow"), supported);
                }
            }
        }
        Ok(())
    }
    #[test]
    fn resident_index_schedule_obeys_world_depth() -> Result<(), String> {
        let device = Device {
            memory: Memory::Tile,
            shared: 16384,
            lanes: 256,
            wave: 0,
        };
        for world in [false, true] {
            let view = View {
                world,
                shadow: true,
                depth: true,
                evaluate: true,
                soften: true,
                resolve: true,
                lights: 24,
                pcf: 16,
                single_shadow: true,
                samples: 32,
            };
            let simple = View {
                depth: false,
                evaluate: false,
                soften: false,
                shadow: false,
                ..view
            };
            let (simple_plan, _, early) =
                simple.compile_geometry(device, false, ForwardChoice::Joint, true)?;
            assert!(!early);
            assert_eq!(
                simple_plan.tasks,
                simple.compile(device, false)?.0.tasks + 3
            );
            for choice in [
                ForwardChoice::Original,
                ForwardChoice::Receiver,
                ForwardChoice::Joint,
            ] {
                let (plan, _, early) = view.compile_geometry(device, false, choice, true)?;
                assert_eq!(early, !world && choice == ForwardChoice::Joint);
                assert_eq!(
                    plan.tasks,
                    view.compile_choice(device, false, choice)?.0.tasks + 3
                );
            }
        }
        Ok(())
    }

    #[test]
    fn view_imports_and_weighted_branches_agree() {
        for memory in [
            Memory::Tile,
            Memory::Software,
            Memory::Discrete,
            Memory::Unknown,
            Memory::Unified,
        ] {
            let device = Device {
                memory,
                shared: 16384,
                lanes: 256,
                wave: 0,
            };
            for mask in 0..64 {
                let view = View {
                    world: true,
                    shadow: mask & 1 != 0,
                    depth: mask & 2 != 0,
                    evaluate: mask & 4 != 0,
                    soften: mask & 8 != 0,
                    resolve: mask & 16 != 0,
                    lights: if mask & 32 != 0 { 22 } else { 8 },
                    pcf: 16,
                    single_shadow: mask & 8 == 0,
                    samples: 16,
                };
                let a = view.compile(device, false).map(|v| v.0);
                if let Ok(a) = a {
                    assert_eq!(
                        a.ao_first,
                        device.supports_overlap() && view.shadow && view.evaluate
                    );
                    assert_eq!(
                        a.receiver_taps != 0,
                        device.supports_overlap() && view.shadow && (view.lights > 16)
                    );
                } else {
                    assert!(view.depth && !view.evaluate);
                }
            }
        }
    }
}
