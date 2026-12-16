//! Experimental render graph. Native MLIR is linked only with --define=xrg_live=true.
pub mod graph;
pub mod model;
mod plans;
#[cfg(xrg_live)]
mod schedule_ops;
#[cfg(xrg_live)]
#[allow(nonstandard_style, dead_code, clippy::all)]
mod xrg_ffi;
#[cfg(xrg_live)]
pub(crate) use xrg_ffi as xrs_ir;
#[cfg(xrg_live)]
pub mod xrg_ops;
#[cfg(not(xrg_live))]
#[allow(nonstandard_style, dead_code, clippy::all)]
mod xrs_ir;
#[cfg(xrg_live)]
/// Typed methods are generated from XRS.td. This positive example also
/// ensures the compile-fail tests actually have access to the generated API.
///
/// ```no_run
/// use xrg_plans::xrs_ops::Builder;
/// fn record(b:&Builder<'_, '_>)->Result<(),String> {
///     let cell=b.cell()?;
///     let rgba=b.illumination(cell)?;
///     b.store_bounce(cell,b.rgb(rgba)?)
/// }
/// ```
///
/// ```compile_fail,E0308
/// use xrg_plans::xrs_ops::Builder;
/// fn wrong_width(b:&Builder<'_, '_>)->Result<(),String> {
///     let cell=b.cell()?;
///     b.store_bounce(cell,b.illumination(cell)?)
/// }
/// ```
///
/// ```compile_fail
/// use xrg_plans::xrs_ops::Builder;
/// fn wrong_block<'a,'b>(a:&Builder<'_, 'a>,b:&Builder<'_, 'b>)->Result<(),String>{
///     let p=a.cell()?;
///     b.illumination(p)?;
///     Ok(())
/// }
/// ```
///
/// ```compile_fail,E0308
/// use xrg_plans::xrg_ops::Builder;
/// fn wrong_token(b:&Builder<'_, '_>)->Result<(),String>{
///     let grid=b.initial()?;
///     b.outputs(&[b.inject(grid)?])
/// }
/// ```
pub mod xrs_ops;
pub(crate) use plans::KERNELS;
pub use plans::{Kernel, select_kernel};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Pipeline {
    Raw,
    Copy,
    Merge,
    Both,
    Reverse,
    Repeat,
    Finish,
    Albedo,
    Fused,
    FusedReverse,
    FusedRepeat,
}

impl Pipeline {
    pub const ALL: [Self; 11] = [
        Self::Raw,
        Self::Copy,
        Self::Merge,
        Self::Both,
        Self::Reverse,
        Self::Repeat,
        Self::Finish,
        Self::Albedo,
        Self::Fused,
        Self::FusedReverse,
        Self::FusedRepeat,
    ];

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "raw" => Some(Self::Raw),
            "copy" => Some(Self::Copy),
            "merge" => Some(Self::Merge),
            "both" => Some(Self::Both),
            "reverse" => Some(Self::Reverse),
            "repeat" => Some(Self::Repeat),
            "finish" => Some(Self::Finish),
            "albedo" => Some(Self::Albedo),
            "fused" => Some(Self::Fused),
            "fused-reverse" => Some(Self::FusedReverse),
            "fused-repeat" => Some(Self::FusedRepeat),
            _ => None,
        }
    }

    fn fuse(self) -> bool {
        matches!(
            self,
            Self::Finish | Self::Fused | Self::FusedReverse | Self::FusedRepeat
        )
    }

    fn cache(self) -> bool {
        matches!(
            self,
            Self::Albedo | Self::Fused | Self::FusedReverse | Self::FusedRepeat
        )
    }

    fn copies(self) -> bool {
        !matches!(self, Self::Raw | Self::Merge)
    }

    fn merges(self) -> bool {
        !matches!(self, Self::Raw | Self::Copy)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Copy(u8),
    // 0 = inject, 1..=bounces = propagate, bounces + 1 = accumulate.
    Compute {
        level: u8,
        first: u32,
        last: u32,
        // Material is produced by injection and read only by this grid.
        albedo: bool,
        // Store history directly from the final propagation invocation.
        finish: bool,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct Shape {
    mask: u8,
    bounces: u32,
}

impl Shape {
    pub fn new(mask: u8, bounces: u32) -> Result<Self, &'static str> {
        if mask > 15 || !(1..=12).contains(&bounces) {
            return Err("invalid XRG grid mask or bounce count");
        }
        Ok(Self { mask, bounces })
    }

    pub fn aot(self, pipeline: Pipeline) -> &'static [u8] {
        plans::TABLE[(pipeline as usize * 16 + self.mask as usize) * 12 + self.bounces as usize - 1]
    }

    // Independent, direct Rust implementation of the same optimizations.
    pub fn rust(self, pipeline: Pipeline) -> Vec<Command> {
        let mut plan = Vec::new();
        for level in 0..4 {
            if self.mask & (1 << level) == 0 {
                continue;
            }
            if level != 0 {
                plan.push(Command::Copy(level));
            }
            if pipeline.merges() {
                plan.push(Command::Compute {
                    level,
                    first: 0,
                    last: self.bounces + u32::from(!pipeline.fuse()),
                    albedo: self.bounces > 1 && pipeline.cache(),
                    finish: pipeline.fuse(),
                });
            } else {
                for step in 0..=self.bounces + 1 {
                    plan.push(Command::Compute {
                        level,
                        first: step,
                        last: step,
                        albedo: false,
                        finish: false,
                    });
                }
            }
            if level != 0 && (!pipeline.copies() || self.mask >> (level + 1) == 0) {
                plan.push(Command::Copy(0));
            }
        }
        plan
    }

    // Decode once per Work cache miss. Fail closed on a stale table, an
    // interrupted dispatch group, incorrect ping-pong parity, or a dirty exit.
    pub fn mlir(self, pipeline: Pipeline) -> Result<Vec<Command>, &'static str> {
        self.decode(self.aot(pipeline))
    }

    fn decode(self, code: &[u8]) -> Result<Vec<Command>, &'static str> {
        let mut plan = Vec::new();
        let mut pending = self.mask;
        let mut level = 0;
        let mut step = 0;
        let mut cached = false;
        for &byte in code {
            if byte < 4 {
                if step != 0 || (byte != 0 && u32::from(byte) != pending.trailing_zeros()) {
                    return Err("invalid grid switch");
                }
                level = byte;
                plan.push(Command::Copy(level));
                continue;
            }
            let opcode = if step == 0 {
                4
            } else if step <= self.bounces {
                step as u8 + 5
            } else {
                5
            };
            let finish = byte & 32 != 0;
            let material = byte & 64 != 0;
            if step == 0 {
                cached = material;
            }
            if byte & 31 != opcode
                || u32::from(level) != pending.trailing_zeros()
                || (finish && step != self.bounces)
                || material != (cached && step <= self.bounces)
                || (cached && self.bounces == 1)
            {
                return Err("invalid GI command order");
            }
            if byte & 128 == 0 {
                plan.push(Command::Compute {
                    level,
                    first: step,
                    last: step,
                    albedo: material,
                    finish,
                });
            } else if let Some(Command::Compute {
                last,
                finish: fused,
                ..
            }) = plan.last_mut()
                && step != 0
            {
                *last = step;
                *fused = finish;
            } else {
                return Err("continuation outside a compute pass");
            }
            step += 1;
            if finish || step == self.bounces + 2 {
                pending &= !(1 << level);
                step = 0;
            }
        }
        if pending != 0 || level != 0 || step != 0 {
            return Err("incomplete GI plan");
        }
        Ok(plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_plan_matches_rust_including_sparse_and_empty_masks() {
        assert_eq!(plans::TABLE.len(), 16 * 12 * Pipeline::ALL.len());
        for mask in 0..16 {
            for n in 1..=12 {
                let shape = Shape::new(mask, n).unwrap();
                for p in Pipeline::ALL {
                    assert_eq!(shape.mlir(p).unwrap(), shape.rust(p), "{mask} {n} {p:?}");
                }
                assert_eq!(shape.aot(Pipeline::Both), shape.aot(Pipeline::Reverse));
                assert_eq!(shape.aot(Pipeline::Both), shape.aot(Pipeline::Repeat));
                assert_eq!(
                    shape.aot(Pipeline::Fused),
                    shape.aot(Pipeline::FusedReverse)
                );
                assert_eq!(shape.aot(Pipeline::Fused), shape.aot(Pipeline::FusedRepeat));
            }
        }
    }

    #[test]
    fn copies_and_merges_are_independent() {
        let shape = Shape::new(15, 5).unwrap();
        for (p, copies, passes) in [
            (Pipeline::Raw, 6, 28),
            (Pipeline::Copy, 4, 28),
            (Pipeline::Merge, 6, 4),
            (Pipeline::Both, 4, 4),
        ] {
            let plan = shape.mlir(p).unwrap();
            let count = plan
                .iter()
                .filter(|c| matches!(c, Command::Copy(_)))
                .count();
            assert_eq!((count, plan.len() - count), (copies, passes));
        }
    }

    #[test]
    fn fusion_retires_one_dispatch_per_active_level() {
        for n in [1, 2, 5, 12] {
            let shape = Shape::new(0b1101, n).unwrap();
            for p in [
                Pipeline::Both,
                Pipeline::Finish,
                Pipeline::Albedo,
                Pipeline::Fused,
            ] {
                let mut count = 0;
                for op in shape.mlir(p).unwrap() {
                    if let Command::Compute {
                        first,
                        last,
                        albedo,
                        finish,
                        ..
                    } = op
                    {
                        assert_eq!(albedo, p.cache() && n > 1);
                        assert_eq!(finish, p.fuse());
                        count += last - first + 1;
                    }
                }
                assert_eq!(count, 3 * (n + 2 - u32::from(p.fuse())));
            }
        }
        let shape = Shape::new(1, 2).unwrap();
        for bad in [
            &[4, 38, 7][..],
            &[68, 6, 7, 5],
            &[4, 70, 7, 5],
            &[4, 6, 7, 37],
        ] {
            assert!(shape.decode(bad).is_err());
        }
    }

    #[test]
    fn reject_corrupt_or_incompatible_plan() {
        for (mask, n) in [(16, 1), (0, 13), (15, 0)] {
            assert!(Shape::new(mask, n).is_err());
        }
        let s = Shape::new(2, 1).unwrap();
        for bad in [
            &[1, 4, 6, 5][..],
            &[1, 132, 6, 5, 0],
            &[1, 4, 7, 5, 0],
            &[1, 4, 0, 6, 5, 0],
            &[2, 4, 6, 5, 0],
            &[1, 4, 6, 0],
            &[],
        ] {
            assert!(s.decode(bad).is_err());
        }
    }
}
