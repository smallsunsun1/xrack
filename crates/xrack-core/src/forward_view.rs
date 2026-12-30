//! Device-independent forward-view dependencies shared by the renderer and XRG.
//! A cached input has no producer in this frame. Only the executor owns GPU handles.

/// The screen-space indirect lighting route after the opaque pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Indirect {
    #[default]
    Off,
    Filtered,
    Bounce,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct View {
    pub geometry: bool,
    pub world: bool,
    pub shadow: bool,
    pub depth: bool,
    pub evaluate: bool,
    pub soften: bool,
    pub indirect: Indirect,
    pub resolve: bool,
    pub samples: u32,
    pub lights: u8,
    pub pcf: u8,
    pub single_shadow: bool,
}

#[derive(Clone, Copy, Debug, Ord, PartialOrd, Eq, PartialEq)]
pub enum Pass {
    Shadow,
    Depth,
    Evaluate,
    Soften,
    Clusters,
    World,
    Classify,
    Prefix,
    Emit,
    Forward,
    TraceIndirect,
    DenoiseIndirect,
    BounceIndirect,
    CompositeIndirect,
    Resolve,
}

impl Pass {
    pub fn raster(self) -> bool {
        matches!(
            self,
            Self::Forward
                | Self::TraceIndirect
                | Self::DenoiseIndirect
                | Self::BounceIndirect
                | Self::CompositeIndirect
                | Self::Resolve
        )
    }
}

/// Handles into the caller's graph for validating the execution boundaries.
pub struct Stages<T> {
    pub shadow: Option<T>,
    ao: [Option<T>; 3],
    pub clusters: Option<T>,
    pub world: Option<T>,
    pub geometry: Option<[T; 3]>,
    pub forward: T,
    indirect: [Option<T>; 4],
    pub output: T,
}

impl View {
    /// The suffix after Forward has no independent producers. All decisions
    /// before Forward depend on these declarations and the AO cost.
    pub fn schedule_key(self, overlap: bool) -> (usize, u32) {
        let bits = [
            self.geometry,
            self.world,
            self.shadow,
            self.depth,
            self.evaluate,
            self.soften,
            self.clustered(),
        ];
        let mask = bits
            .into_iter()
            .enumerate()
            .fold(0, |m, (i, yes)| m | (usize::from(yes) << i));
        (mask, self.ao_cost(overlap) - 1)
    }
    fn ao_cost(self, overlap: bool) -> u32 {
        if overlap {
            self.samples.clamp(2, 32)
        } else {
            1
        }
    }
    fn clustered(self) -> bool {
        self.lights > 16
    }

    /// Emit producers before consumers. Edge order breaks equal-cost ties.
    /// Weights guide independent work and never remove a dependency.
    pub fn describe<T: Copy>(
        self,
        overlap: bool,
        mut add: impl FnMut(Pass, &[T], u32) -> Result<T, String>,
    ) -> Result<Stages<T>, String> {
        use Pass::*;
        if self.depth && !self.evaluate {
            return Err("a new AO depth must be evaluated".into());
        }
        let shadow = self.shadow.then(|| add(Shadow, &[], 4)).transpose()?;
        let depth = self.depth.then(|| add(Depth, &[], 1)).transpose()?;
        let evaluate = self
            .evaluate
            .then(|| {
                let cost = self.ao_cost(overlap);
                add(Evaluate, depth.as_slice(), cost)
            })
            .transpose()?;
        let soften = self
            .soften
            .then(|| add(Soften, evaluate.as_slice(), 1))
            .transpose()?;
        let ao = soften.or(evaluate);
        let clusters = self
            .clustered()
            .then(|| add(Clusters, &[], 0))
            .transpose()?;
        let world = self.world.then(|| add(World, &[], 0)).transpose()?;
        let geometry = if self.geometry {
            // A world may produce depth. Only independent selection can precede
            // the full AO chain (depth + at most 32 samples + filter).
            let early = overlap && !self.world && (self.shadow || ao.is_some());
            let classify = add(Classify, world.as_slice(), if early { 35 } else { 0 })?;
            let prefix = add(Prefix, &[classify], 0)?;
            let emit = add(Emit, &[prefix], 0)?;
            Some([classify, prefix, emit])
        } else {
            None
        };
        let inputs = [shadow, ao, clusters, world, geometry.map(|chain| chain[2])]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        let forward = add(Forward, &inputs, 0)?;
        // The trace writes both radiance and a guide. The filter replaces
        // radiance only. The composite still reads the guide and scene depth.
        let mut indirect = [None; 4];
        let mut color = forward;
        if self.indirect != Indirect::Off {
            let trace = add(TraceIndirect, &[forward], 0)?;
            let filtered = add(DenoiseIndirect, &[trace], 0)?;
            let bounce = (self.indirect == Indirect::Bounce)
                .then(|| add(BounceIndirect, &[forward, trace, filtered], 0))
                .transpose()?;
            color = match bounce {
                Some(b) => add(CompositeIndirect, &[forward, trace, filtered, b], 0)?,
                None => add(CompositeIndirect, &[forward, trace, filtered], 0)?,
            };
            indirect = [Some(trace), Some(filtered), bounce, Some(color)];
        }
        let output = if self.resolve {
            add(Resolve, &[color], 0)?
        } else {
            color
        };
        Ok(Stages {
            shadow,
            ao: [depth, evaluate, soften],
            clusters,
            world,
            geometry,
            forward,
            indirect,
            output,
        })
    }
}

impl<T: Copy + Eq> Stages<T> {
    /// Return (AO before shadows, geometry before auxiliary work). Both
    /// executors record each AO or geometry chain as one indivisible region.
    pub fn execution_order(&self, order: &[T]) -> Result<(bool, bool), String> {
        let rank = |id| {
            order
                .iter()
                .position(|&v| v == id)
                .ok_or("missing scheduled producer")
        };
        let forward = rank(self.forward)?;
        let mut color = self.forward;
        let mut end = forward;
        for &stage in self.indirect.iter().flatten() {
            end += 1;
            if order.get(end) != Some(&stage) {
                return Err("split indirect lighting region".into());
            }
            color = stage;
        }
        let resolve = usize::from(self.output != color);
        if order.last() != Some(&self.output) || end + 1 + resolve != order.len() {
            return Err("invalid forward output".into());
        }
        let shadow = self.shadow.map(rank).transpose()?;
        let world = self.world.map(rank).transpose()?;
        let clusters = self.clusters.map(rank).transpose()?;
        let mut count = [shadow, world, clusters].into_iter().flatten().count();
        let mut ao_end = None;
        for &stage in self.ao.iter().flatten() {
            let i = rank(stage)?;
            if ao_end.is_some_and(|last| last + 1 != i) {
                return Err("split depth region".into());
            }
            ao_end = Some(i);
            count += 1;
        }
        let ao_first = ao_end.zip(shadow).is_some_and(|(a, s)| a < s);
        let mut geometry_first = false;
        if let Some([a, b, c]) = self.geometry {
            let start = rank(a)?;
            if rank(b)? != start + 1 || rank(c)? != start + 2 || world.is_some_and(|w| w >= start) {
                return Err("invalid native index schedule".into());
            }
            geometry_first = start == 0 && (shadow.is_some() || ao_end.is_some());
            if !geometry_first && start + 3 != forward {
                return Err("split auxiliary region".into());
            }
            count += 3;
        }
        if count != forward {
            return Err("invalid forward producer count".into());
        }
        Ok((ao_first, geometry_first))
    }
}

#[cfg(test)]
mod tests {
    use super::{Pass::*, *};

    #[test]
    fn indirect_lighting_preserves_guides_and_cannot_cross_display_resolve() -> Result<(), String> {
        for indirect in [Indirect::Off, Indirect::Filtered, Indirect::Bounce] {
            for resolve in [false, true] {
                let view = View {
                    indirect,
                    resolve,
                    ..View::default()
                };
                let mut order = Vec::new();
                let stages = view.describe(false, |pass, inputs, _| {
                    assert!(pass.raster());
                    assert!(inputs.iter().all(|v| order.contains(v)));
                    if pass == CompositeIndirect {
                        assert!(
                            inputs.contains(&TraceIndirect) && inputs.contains(&DenoiseIndirect)
                        );
                        assert_eq!(
                            inputs.contains(&BounceIndirect),
                            indirect == Indirect::Bounce
                        );
                    }
                    order.push(pass);
                    Ok(pass)
                })?;
                assert_eq!(stages.execution_order(&order)?, (false, false));
                assert_eq!(order.contains(&TraceIndirect), indirect != Indirect::Off);
                assert_eq!(order.contains(&Resolve), resolve);
                if indirect != Indirect::Off {
                    order.swap(1, 2);
                    assert!(stages.execution_order(&order).is_err());
                }
            }
        }
        Ok(())
    }

    #[test]
    fn producers_are_shared_and_cached_inputs_are_imports() -> Result<(), String> {
        let view = View {
            geometry: true,
            world: true,
            shadow: true,
            soften: true,
            resolve: true,
            lights: 17,
            ..View::default()
        };
        let mut edges = Vec::new();
        let stages = view.describe(true, |pass, deps, weight| {
            edges.push((pass, deps.to_vec(), weight));
            Ok(pass)
        })?;
        assert_eq!(
            edges,
            [
                (Shadow, vec![], 4),
                (Soften, vec![], 1),
                (Clusters, vec![], 0),
                (World, vec![], 0),
                (Classify, vec![World], 0),
                (Prefix, vec![Classify], 0),
                (Emit, vec![Prefix], 0),
                (Forward, vec![Shadow, Soften, Clusters, World, Emit], 0),
                (Resolve, vec![Forward], 0),
            ]
        );
        let mut order: Vec<_> = edges.iter().map(|e| e.0).collect();
        assert_eq!(stages.execution_order(&order)?, (false, false));
        order[3..7].rotate_left(1);
        assert!(stages.execution_order(&order).is_err());
        Ok(())
    }

    #[test]
    fn reject_missing_split_or_duplicated_work() -> Result<(), String> {
        let view = View {
            geometry: true,
            shadow: true,
            evaluate: true,
            soften: true,
            ..View::default()
        };
        let stages = view.describe(true, |pass, _, _| Ok(pass))?;
        let order = [Classify, Prefix, Emit, Evaluate, Soften, Shadow, Forward];
        assert_eq!(stages.execution_order(&order)?, (true, true));
        assert!(stages.execution_order(&order[..6]).is_err());
        for (a, b) in [(1, 2), (4, 5), (5, 6)] {
            let mut invalid = order;
            invalid.swap(a, b);
            assert!(stages.execution_order(&invalid).is_err());
        }
        let mut duplicate = order;
        duplicate[4] = Evaluate;
        assert!(stages.execution_order(&duplicate).is_err());
        Ok(())
    }
}
