//! Joint XRG/XRS planning. Model each image version explicitly, including
//! reads of old contents by the reconstruction blend.
use super::{
    Backend, Id, Op, RenderGraph,
    tiles::{Chain, Program},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pyramid {
    pub levels: usize,
    /// Bit n means that expansion to n reads the original image at n.
    pub blend_mask: u8,
    pub keep_first: bool,
    pub max_depth: usize,
}

impl Pyramid {
    pub fn schedule(backend: Backend, levels: usize, mask: u8) -> Result<Self, String> {
        if !(2..=7).contains(&levels) {
            return Err("expected 2 to 7 bloom levels".into());
        }
        let mut graph = RenderGraph::default();
        let first = graph.add("extract", Op::Filter, &[])?;
        let mut levels_in = vec![first];
        let mut last = first;
        for n in 1..levels {
            last = graph.add(format!("reduce{n}"), Op::Filter, &[last])?;
            levels_in.push(last);
        }
        let mut expansion: Vec<(usize, Id)> = Vec::new();
        for n in (0..levels - 1).rev() {
            let inputs = [last, levels_in[n]];
            let count = 1 + usize::from(mask & (1 << n) != 0);
            last = graph.add(format!("expand{n}"), Op::Raster, &inputs[..count])?;
            expansion.push((n, last));
        }
        graph.output(last)?;
        let (schedule, _) = graph.compile(backend, false)?;
        // Reject any interleaving that cannot be executed by the multi-stage
        // shader and the existing in-place reconstruction loop.
        let expected = levels_in
            .iter()
            .copied()
            .chain(expansion.iter().map(|&(_, id)| id));
        if schedule.order.iter().copied().ne(expected) {
            return Err("unsupported bloom pass order".into());
        }
        let mut blend_mask = 0;
        for (n, id) in expansion {
            if graph.nodes[id.index()].inputs.contains(&levels_in[n]) {
                blend_mask |= 1 << n;
            }
        }
        let run = schedule
            .filters
            .first()
            .filter(|r| r.start == 0)
            .ok_or("missing bloom prefix")?;
        Ok(Self {
            levels,
            blend_mask,
            keep_first: run.keep_first,
            max_depth: run.depth,
        })
    }

    pub fn filters(self, high: bool) -> Chain {
        Chain::bloom(high, self.keep_first)
    }

    /// XRG proves which intermediate values have no external uses. XRS can
    /// write the first and last images, never a live interior image. Partial
    /// dyadic reductions keep their normalized raster sampling.
    pub fn fusion_depth(self, size: [u32; 2]) -> usize {
        (2..=self.levels.min(self.max_depth).min(4))
            .rev()
            .find(|&n| {
                let interior = ((1u8 << (n - 1)) - 1) & !1;
                self.blend_mask & interior == 0
                    && size.iter().all(|&v| v != 0 && v.is_multiple_of(1 << n))
            })
            .unwrap_or(1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Path {
    Raster,
    Split,
    Tile,
}

impl Path {
    pub const ALL: [Self; 3] = [Self::Raster, Self::Split, Self::Tile];
    pub fn passes(self) -> usize {
        if self == Self::Tile { 1 } else { 2 }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Estimate {
    /// Relative scores seed the selector. These are not measured durations.
    pub scores: [f64; 3],
    pub halo_pixels: u64,
    pub write_bytes_saved: u64,
}
impl Estimate {
    pub fn best(self) -> Path {
        let mut best = Path::Raster;
        for path in Path::ALL {
            if self.scores[path as usize] < self.scores[best as usize] {
                best = path;
            }
        }
        best
    }

    /// Coefficients fit the M1 Max observations for the first two levels.
    /// Include partially filled edge groups and the cost of repeated halo
    /// evaluation. A static score is only a starting point for other devices.
    pub fn prefix(chain: Chain, program: &Program, size: [u32; 2]) -> Option<Self> {
        let [mid, out] = chain.extents(size)?;
        let area = |s: [u32; 2]| u64::from(s[0]) * u64::from(s[1]);
        let groups = area(program.dispatch(out));
        let samples = if program.shared_bytes == 0 {
            area(mid)
        } else {
            groups.checked_mul(u64::from(program.shared_bytes / 16))?
        };
        let first = area(mid);
        let halo_pixels = samples.checked_sub(first)?;
        let a = first as f64 * f64::from(program.taps[0]) / 4.;
        let b = area(out) as f64 * f64::from(program.taps[1]);
        let replay = samples as f64 * f64::from(program.taps[0]) / 4.;
        let store = if chain.keep { first as f64 * 0.015 } else { 0. };
        let scores = [
            70000. + a * 0.095 + b * 0.012,
            9000. + a * 0.120 + b * 0.019,
            9000. + replay * 0.116 + b * 0.006 + store,
        ];
        Some(Self {
            scores,
            halo_pixels,
            write_bytes_saved: if chain.keep { 0 } else { first.checked_mul(8)? },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn graph_liveness_includes_sparse_reconstruction() {
        for n in 2..=7 {
            for mask in 0..(1 << n) {
                let plan = Pyramid::schedule(Backend::Rust, n, mask).unwrap();
                assert_eq!(plan.keep_first, mask & 1 != 0);
                let stop = (1..n - 1)
                    .find(|i| mask & (1 << i) != 0)
                    .map_or(n, |i| i + 1);
                assert_eq!(plan.max_depth, stop);
                assert_eq!(plan.fusion_depth([1280, 720]), stop.min(4));
                assert_eq!(plan.fusion_depth([1920, 1080]), stop.min(3));
                assert_eq!(plan.fusion_depth([644, 364]), 2);
                assert_eq!(plan.fusion_depth([639, 359]), 1);
                assert_eq!(plan.blend_mask, mask & ((1 << (n - 1)) - 1));
                #[cfg(xrg_live)]
                assert_eq!(plan, Pyramid::schedule(Backend::Mlir, n, mask).unwrap());
            }
        }
    }
}
