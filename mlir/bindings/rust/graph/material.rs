//! PBR declarations shared by the standard and compact mesh shaders.
pub(super) fn declare(root: &xrack_mlir::builder::Block<'_>) -> Result<(), String> {
    use crate::xrs_ops::Builder;

    root.nested("xrs.function", "fresnel_edge", |block| {
        let b = Builder(block);
        b.signature(1)?;
        let edge = b.fsub(b.float_bits(1f32.to_bits())?, b.parameter(0)?)?;
        let square = b.fmul(edge, edge)?;
        b.surface(b.fmul(b.fmul(square, square)?, edge)?)
    })?;
    root.nested("xrs.function", "ggx_scale", |block| {
        let b = Builder(block);
        b.signature(5)?;
        let (nl, nv, nh, alpha2, smith_v) = (
            b.parameter(0)?,
            b.parameter(1)?,
            b.parameter(2)?,
            b.parameter(3)?,
            b.parameter(4)?,
        );
        let lit = |v: f32| b.float_bits(v.to_bits());
        let d = b.fadd(
            b.fmul(b.fmul(nh, nh)?, b.fsub(alpha2, lit(1.)?)?)?,
            lit(1.)?,
        )?;
        let distribution = b.fdiv(alpha2, b.fmul(b.fmul(lit(std::f32::consts::PI)?, d)?, d)?)?;
        let smith_l =
            b.fsqrt(b.fadd(b.fmul(b.fmul(nl, nl)?, b.fsub(lit(1.)?, alpha2)?)?, alpha2)?)?;
        let denom = b.fadd(b.fmul(nl, smith_v)?, b.fmul(nv, smith_l)?)?;
        let visibility = b.fdiv(lit(0.5)?, b.fmax(denom, lit(0.00001)?)?)?;
        b.surface(b.fmul(distribution, visibility)?)
    })
}
