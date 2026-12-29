//! Structured 2-D filters. The pipeline derives the workgroup shape and
//! sample window from SSA. Specialize only the filters, never the viewport.

pub(super) const TRUNCATE_STORE: &str = "XRS_TRUNCATE_STORE";
pub(super) const METAL_SAMPLE: &str = "XRS_METAL_SAMPLE";

/// Match RGBA16Float intermediate images when a fused stage uses shared
/// memory. The Vulkan llvmpipe and NVIDIA paths truncate intermediate
/// stores while retaining full precision for sampling.
pub fn half_constants(backend: &str, driver: &str) -> [(&'static str, f64); 2] {
    let metal = backend == "metal";
    let truncate = metal || (backend == "vulkan" && matches!(driver, "llvmpipe" | "NVIDIA"));
    [
        (TRUNCATE_STORE, f64::from(truncate)),
        (METAL_SAMPLE, f64::from(metal)),
    ]
}

#[test]
fn storage_and_filtering_precision_are_independent() {
    let modes = |backend, driver| half_constants(backend, driver).map(|(_, v)| v);
    assert_eq!(modes("metal", ""), [1., 1.]);
    assert_eq!(modes("vulkan", "llvmpipe"), [1., 0.]);
    assert_eq!(modes("vulkan", "NVIDIA"), [1., 0.]);
    assert_eq!(modes("dx12", "NVIDIA"), [0., 0.]);
    assert_eq!(modes("vulkan", "radv"), [0., 0.]);
    assert_eq!(modes("dx12", ""), [0., 0.]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Extract,
    Highlight,
    Reduce,
    ReduceHigh,
    BlurX,
    BlurY,
}

impl Filter {
    pub(crate) fn stride(self) -> u32 {
        match self {
            Self::BlurX | Self::BlurY | Self::Highlight => 1,
            _ => 2,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Chain {
    pub first: Filter,
    pub second: Filter,
    /// Another consumer (e.g. bloom reconstruction) requires level one.
    pub keep: bool,
}

impl Chain {
    pub fn bloom(quality: bool, keep: bool) -> Self {
        Self {
            first: Filter::Extract,
            second: if quality {
                Filter::ReduceHigh
            } else {
                Filter::Reduce
            },
            keep,
        }
    }

    /// The affine pixel-center map is exact only for integer reductions.
    /// For other shapes the renderer retains its normalized UV pipeline.
    pub fn extents(self, size: [u32; 2]) -> Option<[[u32; 2]; 2]> {
        let a = self.first.stride();
        let b = self.second.stride();
        if size.iter().any(|&n| n == 0 || !n.is_multiple_of(a * b)) {
            return None;
        }
        Some([size.map(|n| n / a), size.map(|n| n / (a * b))])
    }
}

#[derive(Debug)]
pub struct Program {
    /// Legal workgroups emitted by the MLIR footprint and memory analysis.
    /// Zero pairs mark unused slots.
    pub candidates: [[u32; 2]; 3],
    pub shader: naga::Module,
    pub group: [u32; 2],
    /// Fingerprint of optimized operations and workgroup instructions.
    pub fingerprint: u64,
    pub shared_bytes: u32,
    /// Unique texture taps per phase, counted after MLIR CSE.
    pub taps: [u32; 2],
    /// Input/image masks of xrs_first, xrs_second, xrs_fused respectively.
    pub bindings: [u32; 3],
    pub before: String,
    pub after: String,
    pub optimize_ns: u64,
}

impl Program {
    pub fn dispatch(&self, size: [u32; 2]) -> [u32; 2] {
        std::array::from_fn(|i| size[i].div_ceil(self.group[i]))
    }
}

#[cfg(xrg_live)]
pub(super) fn declare(
    b: crate::xrs_ops::Builder<'_, '_>,
    chain: Chain,
    lanes: u32,
    bytes: u32,
) -> Result<(), String> {
    let source = b.image_in(lanes, bytes)?;
    let first = lower::filter(&b, source, chain.first, chain.keep)?;
    lower::filter(&b, first, chain.second, true)?;
    Ok(())
}

#[cfg(xrg_live)]
pub(super) fn sequence(
    b: crate::xrs_ops::Builder<'_, '_>,
    filters: &[Filter],
    keep_first: bool,
    lanes: u32,
    bytes: u32,
) -> Result<(), String> {
    let mut image = b.image_in(lanes, bytes)?;
    for (index, &filter) in filters.iter().enumerate() {
        image = lower::filter(
            &b,
            image,
            filter,
            index + 1 == filters.len() || (index == 0 && keep_first),
        )?;
    }
    Ok(())
}

#[cfg(xrg_live)]
mod lower {
    use super::*;
    use crate::xrs_ops::Builder;
    use xrack_mlir::builder::Value;

    // Tap positions are quarter texels, coefficients are multiples of 1/256.
    // Preserve the original WGSL reduction order and nonlinear highlight.
    pub(super) fn filter<'a>(
        b: &Builder<'_, 'a>,
        image: Value<'a, i64>,
        kind: Filter,
        keep: bool,
    ) -> Result<Value<'a, i64>, String> {
        let sample = |x: i32, y: i32| {
            let rgb = b.tap(image, x as u32, y as u32)?;
            if kind == Filter::Extract {
                b.highlight(rgb)
            } else {
                Ok(rgb)
            }
        };
        let corners = |d: i32| {
            let c = b.add(sample(-d, -d)?, sample(d, d)?)?;
            let c = b.add(c, sample(d, -d)?)?;
            b.add(c, sample(-d, d)?)
        };
        let value = match kind {
            Filter::Highlight => b.highlight(sample(0, 0)?)?,
            Filter::Extract => b.gain(corners(2)?, 64)?,
            Filter::Reduce => b.add(b.gain(corners(3)?, 48)?, b.gain(sample(0, 0)?, 64)?)?,
            Filter::ReduceHigh => {
                let corners_far = corners(6)?;
                let edges = b.add(sample(-6, 0)?, sample(6, 0)?)?;
                let edges = b.add(edges, sample(0, -6)?)?;
                let edges = b.add(edges, sample(0, 6)?)?;
                let outer = b.add(b.gain(corners_far, 8)?, b.gain(edges, 16)?)?;
                let inner = b.add(corners(3)?, sample(0, 0)?)?;
                b.add(outer, b.gain(inner, 32)?)?
            }
            Filter::BlurX | Filter::BlurY => {
                let axis = |i| {
                    if kind == Filter::BlurX {
                        sample(i, 0)
                    } else {
                        sample(0, i)
                    }
                };
                let near = b.add(axis(-4)?, axis(4)?)?;
                let far = b.add(axis(-8)?, axis(8)?)?;
                let center = b.gain(axis(0)?, 96)?;
                b.add(center, b.add(b.gain(near, 64)?, b.gain(far, 16)?)?)?
            }
        };
        b.filter(value, kind.stride(), keep)
    }
}

#[cfg(all(test, xrg_live))]
mod tests {
    #[test]
    fn reject_unsafe_filter_graphs() {
        for (stride, offset, skip) in [(3, 0, false), (1, 65, false), (1, 0, true)] {
            assert!(
                super::super::naga_ir::lower(crate::xrs_ir::XRS_TILE, false, |block| {
                    let b = crate::xrs_ops::Builder(block);
                    let source = b.image_in(128, 16384)?;
                    let value = b.tap(source, offset, 0)?;
                    let image = b.filter(value, stride, false)?;
                    let color = if skip { value } else { b.tap(image, 0, 0)? };
                    b.filter(color, 1, true)?;
                    Ok(())
                })
                .is_err()
            );
        }
    }
}
