//! Full-screen pixel programs. Masks are per fragment entry, in draw order.
//! Stage i writes the texture at binding 9+i, except for the final display
//! attachment. All intermediate images have the output extent and RGBA32F.
#[derive(Debug)]
pub struct Program {
    pub module: naga::Module,
    pub bindings: Vec<u32>,
    pub before: String,
    pub after: String,
    pub optimize_ns: u64,
}

impl Program {
    /// The renderer expects exactly one draw and the original bind group.
    pub fn validate_display(&self, mode: usize) -> Result<(), String> {
        let mut mask = (1 << 0) | (1 << 1) | (1 << 6);
        for (flag, bindings) in [(1, 0b1100), (2, 0b110000), (4, 0b10000000)] {
            if mode & flag != 0 {
                mask |= bindings;
            }
        }
        if mode >= 8 || self.bindings != [mask] {
            return Err("incompatible display shader bindings or draw count".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pipeline {
    Separate,
    Fuse,
}

/// Bits match the renderer's display pipeline slots, excluding alpha.
/// The feature switches are constants. Exposure, strengths, grade, etc.
/// remain uniforms so animation never triggers recompilation.
pub fn tone_map(
    library: &naga::Module,
    mode: usize,
    pipeline: Pipeline,
    dump: bool,
) -> Result<Program, String> {
    if mode >= 8 {
        return Err("invalid tone map feature mask".into());
    }
    #[cfg(not(xrg_live))]
    {
        let _ = (pipeline, dump, library);
        Err("pixel compilation requires --define=xrg_live=true".into())
    }
    #[cfg(xrg_live)]
    {
        let grade = library
            .functions
            .iter()
            .any(|(_, f)| f.name.as_deref() == Some("xrs_grade"));
        if grade {
            super::naga_ir::validate_grade(library)?;
        }
        compile(library, pipeline, dump, |b| {
            let scene = b.materialize(b.scene()?, false)?;
            let glow = b.materialize(b.bloom()?, false)?;
            let flare = b.materialize(b.flare()?, false)?;
            let light = b.choose(mode & 4 != 0, flare, b.black()?)?;
            let display = b.choose(
                mode & 1 != 0,
                b.display_bloom(scene, glow, light)?,
                b.display(scene, light)?,
            )?;
            let mapped = b.materialize(display, false)?;
            let graded = b.materialize(b.lut(mapped)?, false)?;
            let color = b.choose(mode & 2 != 0, graded, mapped)?;
            let color = if grade { b.grade(color)? } else { color };
            b.present(b.encode(color)?)
        })
    }
}

/// Lower an arbitrary well-typed pixel graph, with no fixed list of kernels.
/// A fresh block lifetime prevents capturing SSA values from another program.
#[cfg(xrg_live)]
pub fn compile(
    library: &naga::Module,
    pipeline: Pipeline,
    dump: bool,
    declare: impl for<'b, 'ir> FnOnce(crate::xrs_ops::Builder<'b, 'ir>) -> Result<(), String>,
) -> Result<Program, String> {
    use super::naga_ir;
    let kind = if pipeline == Pipeline::Fuse {
        crate::xrs_ir::XRS_FUSE
    } else {
        crate::xrs_ir::XRS_SEPARATE
    };
    let code = naga_ir::lower(kind, dump, |block| declare(crate::xrs_ops::Builder(block)))?;
    let (module, bindings) = naga_ir::fragments(library, &code.ops)?;
    Ok(Program {
        module,
        bindings,
        before: code.before,
        after: code.after,
        optimize_ns: code.optimize_ns,
    })
}
