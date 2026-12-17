//! Dependencies for the forward view. A clean cached image is an import,
//! never a new write. The executor accepts only contiguous AO subgraphs.
use super::{Backend, Op, RenderGraph, Timing, cost::Device};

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
impl RenderGraph {
    pub(super) fn single_shadow(&self, order: &[super::Id]) -> bool {
        if self.receiver_taps(order) == 0 {
            return false;
        }
        let Some(receiver) = order
            .iter()
            .map(|id| &self.nodes[id.index()])
            .find(|n| n.role == Role::Forward)
        else {
            return false;
        };
        let mut single = false;
        for input in &receiver.inputs {
            match self.nodes[input.index()].role {
                Role::Atlas(_, one) => single = one,
                Role::Clusters(_) => {}
                _ => continue,
            }
            if self.outputs.contains(input)
                || order
                    .iter()
                    .filter(|id| self.nodes[id.index()].inputs.contains(input))
                    .count()
                    != 1
            {
                return false;
            }
        }
        single
    }
    pub(super) fn receiver_taps(&self, order: &[super::Id]) -> u8 {
        let mut receivers = order
            .iter()
            .map(|id| &self.nodes[id.index()])
            .filter(|n| n.role == Role::Forward);
        let Some(receiver) = receivers.next() else {
            return 0;
        };
        if receivers.next().is_some() {
            return 0;
        }
        let mut atlas = None;
        let mut clusters = None;
        for dep in &receiver.inputs {
            match self.nodes[dep.index()].role {
                Role::Atlas(n, single) if atlas.is_none() => atlas = Some((n, single)),
                Role::Clusters(n) if clusters.is_none() => clusters = Some(n),
                Role::Other => {}
                _ => return 0,
            }
        }
        match (atlas, clusters) {
            (Some((n @ (4 | 8 | 16), _)), Some(17..=32)) => n,
            (Some((n @ (4 | 8 | 16), true)), Some(33..=128)) => n,
            _ => 0,
        }
    }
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
    pub fn compile(
        self,
        device: Device,
        backend: Backend,
        dump: bool,
    ) -> Result<(Plan, Timing), String> {
        self.compile_choice(device, backend, dump, ForwardChoice::Joint)
    }
    pub fn compile_choice(
        self,
        device: Device,
        backend: Backend,
        dump: bool,
        choice: ForwardChoice,
    ) -> Result<(Plan, Timing), String> {
        self.compile_geometry(device, backend, dump, choice, false)
            .map(|(p, t, _)| (p, t))
    }

    /// A native index producer must finish before the forward pass. Its
    /// three dispatches are contiguous and consume no shading resources.
    /// An imported world can provide depth, so keep that dependency explicit.
    pub fn compile_geometry(
        self,
        device: Device,
        backend: Backend,
        dump: bool,
        choice: ForwardChoice,
        geometry: bool,
    ) -> Result<(Plan, Timing, bool), String> {
        if self.depth && !self.evaluate {
            return Err("a new AO depth must be evaluated".into());
        }
        let mut g = RenderGraph::default();
        let shadow = self
            .shadow
            .then(|| g.weighted("shadow.atlas", &[], 4))
            .transpose()?;
        let depth = self
            .depth
            .then(|| g.weighted("ao.depth", &[], 1))
            .transpose()?;
        let mut ao = depth;
        if self.evaluate {
            // An early dispatch can overlap the independent shadow raster.
            // Without known overlap keep the original branch order.
            let cost = if device.supports_overlap() && choice == ForwardChoice::Joint {
                self.samples.clamp(2, 32)
            } else {
                1
            };
            ao = Some(g.weighted("ao.evaluate", ao.as_slice(), cost)?);
        }
        if self.soften {
            ao = Some(g.weighted("ao.soften", ao.as_slice(), 1)?);
        }
        let cluster = (self.lights > 16)
            .then(|| g.weighted("lighting.clusters", &[], 0))
            .transpose()?;
        // The external resource token represents the completed resident
        // batch subgraph. Its internal passes have their own cache.
        let world = self
            .world
            .then(|| g.weighted("world.pre_color", &[], 0))
            .transpose()?;
        let geometry_chain = if geometry {
            // 1,024 blocks (32,768 triangles) is the large-mesh threshold.
            // Only the joint variant may move independent selection ahead
            // of the entire AO region (maximum branch cost 34).
            let weight = if device.supports_overlap()
                && choice == ForwardChoice::Joint
                && !self.world
                && (self.shadow || self.evaluate || self.soften)
            {
                35
            } else {
                0
            };
            let classify = g.weighted("geometry.classify", world.as_slice(), weight)?;
            let prefix = g.weighted("geometry.prefix", &[classify], 0)?;
            let emit = g.weighted("geometry.emit", &[prefix], 0)?;
            Some((classify, prefix, emit))
        } else {
            None
        };
        let inputs = [shadow, ao, cluster, world, geometry_chain.map(|v| v.2)]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        let opaque = g.add("view.forward", Op::Raster, &inputs)?;
        if let Some(id) = shadow {
            g.nodes[id.index()].role = Role::Atlas(
                if choice == ForwardChoice::Original {
                    0
                } else {
                    self.pcf
                },
                self.single_shadow,
            );
        }
        if let Some(id) = cluster {
            g.nodes[id.index()].role = Role::Clusters(self.lights);
        }
        g.nodes[opaque.index()].role = Role::Forward;
        let output = if self.resolve {
            g.add("display.resolve", Op::Raster, &[opaque])?
        } else {
            opaque
        };
        g.output(output)?;
        let (schedule, t) = g.compile(backend, dump)?;
        let rank = |id| {
            schedule
                .order
                .iter()
                .position(|&v| v == id)
                .ok_or("missing scheduled producer")
        };
        if schedule.order.last() != Some(&output) || schedule.order.len() != g.count() {
            return Err("invalid frame plan".into());
        }
        let geometry_first = if let Some((a, b, c)) = geometry_chain {
            let begin = rank(a)?;
            if rank(b)? != begin + 1
                || rank(c)? != begin + 2
                || rank(c)? >= rank(opaque)?
                || world.is_some_and(|w| rank(w).is_ok_and(|v| v >= begin))
            {
                return Err("invalid native index schedule".into());
            }
            let first = begin == 0 && !self.world && (self.shadow || self.evaluate || self.soften);
            if !first && rank(c)? + 1 != rank(opaque)? {
                return Err("split auxiliary region".into());
            }
            first
        } else {
            false
        };
        let ao_first = if let (Some(a), Some(s)) = (ao, shadow) {
            let before = rank(a)? < rank(s)?;
            if let Some(d) = depth
                && (rank(d)? < rank(s)?) != before
            {
                return Err("split depth region".into());
            }
            before
        } else {
            false
        };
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
                tasks: g.count(),
            },
            t,
            geometry_first,
        ))
    }
}
/// Independent workgroups produce disjoint indirect argument and vertex
/// slices. Color submission consumes both in original scene order.
pub fn visibility_order(
    short: bool,
    long: bool,
    long_first: bool,
    backend: Backend,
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
    let (plan, timing) = graph.compile(backend, dump)?;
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

#[cfg(test)]
mod tests {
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
            for backend in [Backend::Rust, Backend::Mlir]
                .into_iter()
                .filter(|b| b.available())
            {
                let (plan, _) = graph.compile(backend, false)?;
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
            for backend in [Backend::Rust, Backend::Mlir]
                .into_iter()
                .filter(|b| b.available())
            {
                assert_eq!(
                    visibility_order(short, long, prioritize_long, backend, false)?.0,
                    expected
                );
            }
        }
        assert!(visibility_order(false, false, false, Backend::Rust, false).is_err());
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
                let (plan, _) = view.compile(device, Backend::Rust, false)?;
                let supported = (17..=128).contains(&lights) && matches!(pcf, 4 | 8 | 16);
                assert_eq!(plan.receiver_taps, if supported { pcf } else { 0 });
                assert_eq!(plan.single_shadow, supported);
                #[cfg(xrg_live)]
                {
                    let (native, t) = view.compile(device, Backend::Mlir, true)?;
                    assert_eq!(plan, native);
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
            let (simple_plan, _, early) = simple.compile_geometry(
                device,
                Backend::Rust,
                false,
                ForwardChoice::Joint,
                true,
            )?;
            assert!(!early);
            #[cfg(xrg_live)]
            {
                let (actual, _, early) = simple.compile_geometry(
                    device,
                    Backend::Mlir,
                    false,
                    ForwardChoice::Joint,
                    true,
                )?;
                assert_eq!(actual, simple_plan);
                assert!(!early);
            }
            assert_eq!(
                simple_plan.tasks,
                simple.compile(device, Backend::Rust, false)?.0.tasks + 3
            );
            for choice in [
                ForwardChoice::Original,
                ForwardChoice::Receiver,
                ForwardChoice::Joint,
            ] {
                let (plan, _, early) =
                    view.compile_geometry(device, Backend::Rust, false, choice, true)?;
                assert_eq!(early, !world && choice == ForwardChoice::Joint);
                assert_eq!(
                    plan.tasks,
                    view.compile_choice(device, Backend::Rust, false, choice)?
                        .0
                        .tasks
                        + 3
                );
                #[cfg(xrg_live)]
                {
                    let (actual, _, order) =
                        view.compile_geometry(device, Backend::Mlir, true, choice, true)?;
                    assert_eq!((actual, order), (plan, early));
                }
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
                let a = view.compile(device, Backend::Rust, false).map(|v| v.0);
                #[cfg(xrg_live)]
                assert_eq!(a, view.compile(device, Backend::Mlir, false).map(|v| v.0));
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
