//! Lower post-pass MLIR directly into Naga. Authored WGSL is accepted as
//! input. Only the offline exporter round-trips the resulting WGSL source.
#[cfg(xrg_live)]
mod authored;
mod builder;
#[cfg(xrg_live)]
mod effects;
#[cfg(xrg_live)]
pub(super) use authored::validate_grade;
#[cfg(all(xrs_wgsl, xrg_live))]
pub use authored::{Wgsl, write_wgsl};
#[cfg(xrg_live)]
pub use authored::{compile_wgsl, grade_library, parse_wgsl};
#[cfg(xrg_live)]
pub use effects::{
    FusedEffects, Neighborhood, NeighborhoodPath, PointEffect, TileLimit, compile_neighborhood,
    fuse_effects,
};
#[cfg(xrg_live)]
mod pixel;
mod probe;
#[cfg(xrg_live)]
mod schedule;
#[cfg(xrg_live)]
mod tile;
#[cfg(xrg_live)]
mod window;
#[cfg(xrg_live)]
pub(super) use pixel::fragments;
pub(super) use probe::probes;
#[cfg(xrg_live)]
pub use tile::{Cascade, cascade, cascade_with_output, tiles};
#[cfg(xrg_live)]
pub use window::{Window, WindowPass, specialize_window};

use crate::xrs_ir as ffi;
use builder::{Builder, Val};
use naga::{
    Function, Module, TypeInner,
    valid::{Capabilities, ModuleInfo, ValidationFlags, Validator},
};
#[cfg(xrg_live)]
use std::ffi::CStr;

#[cfg(xrg_live)]
use naga::{BinaryOperator as Bin, Expression as E, MathFunction as Math, Scalar};
type Inst = ffi::XrsInstruction;
#[cfg(xrg_live)]
pub(super) struct Code {
    candidates: [[u32; 2]; 3],
    pub(super) ops: Vec<Inst>,
    group: [u32; 2],
    steps: Vec<ffi::XrsStep>,
    shared_bytes: u32,
    taps: [u32; 2],
    pub(super) before: String,
    pub(super) after: String,
    pub(super) optimize_ns: u64,
    pub(super) verify_ns: u64,
    pub(super) emit_ns: u64,
    pub(super) build_ns: u128,
}

#[cfg(xrg_live)]
pub(super) fn lower(
    pipeline: ffi::XrsPipeline,
    dump: bool,
    declare: impl for<'ir> FnOnce(&xrack_mlir::builder::Block<'ir>) -> Result<(), String>,
) -> Result<Code, String> {
    super::native::with_session(|session| {
        let start = std::time::Instant::now();
        let mut module = session.build(declare)?;
        let build_ns = start.elapsed().as_nanos();
        let before = if dump { module.dump() } else { String::new() };
        let mut raw = std::mem::MaybeUninit::<ffi::XrsLowered>::uninit();
        // SAFETY: the compiler mutates a live Rust-owned module only after
        // construction ended. It fills all descriptor fields on success.
        let result = unsafe { ffi::xrackXrgLower(module.as_raw_mut(), pipeline, raw.as_mut_ptr()) };
        // SAFETY: these records are POD owned by thread-local C++ storage.
        // Copy them before any subsequent call, including the IR dump.
        let (raw, ops, steps) = unsafe {
            if !result.error.is_null() {
                return Err(CStr::from_ptr(result.error).to_string_lossy().into_owned());
            }
            let raw = raw.assume_init();
            let window = matches!(pipeline, ffi::XRS_WINDOW | ffi::XRS_UNROLL_WINDOW);
            let ops = if window {
                if raw.length != 0 {
                    return Err("unexpected window opcodes".into());
                }
                Vec::new()
            } else {
                if raw.instructions.is_null() || !(1..=65536).contains(&raw.length) {
                    return Err("invalid XRS instruction buffer".into());
                }
                std::slice::from_raw_parts(raw.instructions, raw.length).to_vec()
            };
            let steps = if pipeline == ffi::XRS_TILE || window {
                if raw.steps.is_null() || !(1..=65536).contains(&raw.step_count) {
                    return Err("invalid workgroup instruction count".into());
                }
                std::slice::from_raw_parts(raw.steps, raw.step_count).to_vec()
            } else {
                Vec::new()
            };
            (raw, ops, steps)
        };
        let mut candidates = [[0; 2]; 3];
        if matches!(
            pipeline,
            ffi::XRS_TILE | ffi::XRS_UNROLL_WINDOW | ffi::XRS_WINDOW
        ) {
            let words = candidates.as_flattened_mut();
            // SAFETY: the module is alive and the output capacity is in u32 words.
            unsafe {
                ffi::xrackXrgCandidateGroups(module.as_raw_mut(), words.as_mut_ptr(), words.len())
            };
        }
        Ok(Code {
            candidates,
            ops,
            group: raw.group,
            steps,
            shared_bytes: raw.shared_bytes,
            taps: raw.taps,
            before,
            after: if dump { module.dump() } else { String::new() },
            optimize_ns: result.optimize_ns,
            build_ns,
            verify_ns: result.verify_ns,
            emit_ns: result.emit_ns,
        })
    })
}

fn operand(values: &[Val], index: u32) -> Result<Val, String> {
    values
        .get(index as usize)
        .copied()
        .ok_or_else(|| format!("invalid XRS value {index}"))
}

fn validate(module: &Module) -> Result<ModuleInfo, String> {
    Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(module)
        .map_err(|e| format!("Naga validation failed: {e:?}"))
}

#[cfg(xrg_live)]
pub struct Functions {
    code: Code,
    signatures: Vec<(String, u32)>,
}
#[cfg(xrg_live)]
pub type Material = Functions;
#[cfg(xrg_live)]
pub fn material(dump: bool) -> Result<Material, String> {
    lower(ffi::XRS_FUNCTIONS, dump, super::material::declare).map(|code| Functions {
        code,
        signatures: vec![("fresnel_edge".into(), 1), ("ggx_scale".into(), 5)],
    })
}
#[cfg(xrg_live)]
impl Functions {
    pub fn before(&self) -> &str {
        &self.code.before
    }
    pub fn after(&self) -> &str {
        &self.code.after
    }
    pub fn optimize_ns(&self) -> u64 {
        self.code.optimize_ns
    }

    /// Replace function bodies by symbol and signature, retaining their
    /// handles and all callers in the original module's function arena.
    pub fn link(&self, mut module: Module) -> Result<Module, String> {
        let mut ops = self.code.ops.iter();
        for (slot, (name, arity)) in self.signatures.iter().enumerate() {
            let (name, arity) = (name.as_str(), *arity);
            let header = ops.next().ok_or("missing scalar function")?;
            if header.op != ffi::XRS_FUNCTION || header.a as usize != slot || header.b != arity {
                return Err(format!("bad signature for {name}"));
            }
            let (_, f) = module
                .functions
                .iter_mut()
                .find(|(_, v)| v.name.as_deref() == Some(name))
                .ok_or_else(|| format!("missing function {name}"))?;
            let scalar = |ty| matches!(module.types[ty].inner, TypeInner::Scalar(Scalar::F32));
            if f.arguments.len() != arity as usize
                || !f.arguments.iter().all(|v| scalar(v.ty))
                || !f.result.as_ref().is_some_and(|v| scalar(v.ty))
            {
                return Err(format!("incompatible signature for {name}"));
            }
            let b = Builder::new(Function {
                name: f.name.clone(),
                arguments: f.arguments.clone(),
                result: f.result.clone(),
                ..Default::default()
            });
            let mut values: Vec<_> = (0..arity).map(|i| b.expr(E::FunctionArgument(i))).collect();
            loop {
                let inst = ops.next().ok_or("unterminated scalar program")?;
                let a = || operand(&values, inst.a);
                let rhs = || operand(&values, inst.b);
                let v = match inst.op {
                    ffi::XRS_RETURN => {
                        b.ret(a()?);
                        break;
                    }
                    ffi::XRS_CONSTANT => b.f(f32::from_bits(inst.a)),
                    ffi::XRS_ADD => b.binary(Bin::Add, a()?, rhs()?),
                    ffi::XRS_SUB => b.binary(Bin::Subtract, a()?, rhs()?),
                    ffi::XRS_MUL => b.binary(Bin::Multiply, a()?, rhs()?),
                    ffi::XRS_DIV => b.binary(Bin::Divide, a()?, rhs()?),
                    ffi::XRS_MAX => b.math(Math::Max, a()?, Some(rhs()?), None),
                    ffi::XRS_MIN => b.math(Math::Min, a()?, Some(rhs()?), None),
                    ffi::XRS_POW => b.math(Math::Pow, a()?, Some(rhs()?), None),
                    ffi::XRS_ABS => b.math(Math::Abs, a()?, None, None),
                    ffi::XRS_NEG => b.expr(E::Unary {
                        op: naga::UnaryOperator::Negate,
                        expr: a()?,
                    }),
                    ffi::XRS_SQRT => b.math(Math::Sqrt, a()?, None, None),
                    _ => return Err("invalid scalar opcode".into()),
                };
                values.push(v);
            }
            *f = b.finish();
        }
        if ops.next().is_some() {
            return Err("trailing scalar instructions".into());
        }
        validate(&module)?;
        Ok(module)
    }
}

#[cfg(xrg_live)]
#[test]
fn material_link_preserves_calls_and_rejects_wrong_types() {
    let p = material(true).unwrap();
    for op in ["func.func", "arith.mulf", "math.sqrt"] {
        assert!(p.after().contains(op), "{}", p.after());
    }
    assert!(!p.after().contains("xrs.fmul"));
    let source = "fn fresnel_edge(x:f32)->f32{return x;}
        fn ggx_scale(a:f32,b:f32,c:f32,d:f32,e:f32)->f32{return a;}
        fn other(x:f32)->f32{return fresnel_edge(x);}";
    let parse = |s: &str| naga::front::wgsl::parse_str(s).unwrap();
    let m = p.link(parse(source)).unwrap();
    assert_eq!(m.functions.len(), 3);
    assert!(
        p.link(parse(
            &source
                .replace("a:f32", "a:u32")
                .replace("return a;", "return b;")
        ))
        .is_err()
    );
    assert!(p.link(parse("")).is_err());
}

fn ty(module: &mut Module, inner: TypeInner) -> naga::Handle<naga::Type> {
    module
        .types
        .insert(naga::Type { name: None, inner }, naga::Span::UNDEFINED)
}

fn helper(m: &Module, name: &str) -> Result<naga::Handle<Function>, String> {
    m.functions
        .iter()
        .find(|(_, f)| f.name.as_deref() == Some(name))
        .map(|(h, _)| h)
        .ok_or_else(|| format!("missing shader library function {name}"))
}

fn entry(
    module: &mut Module,
    name: &str,
    function: Function,
    stage: naga::ShaderStage,
    group: [u32; 3],
) {
    module.entry_points.push(naga::EntryPoint {
        name: name.to_owned(),
        stage,
        early_depth_test: None,
        workgroup_size: group,
        workgroup_size_overrides: None,
        function,
        mesh_info: None,
        task_payload: None,
        incoming_ray_payload: None,
    });
}

fn reflect(m: &Module, info: &ModuleInfo, index: usize) -> Result<u32, String> {
    let mut mask = 0;
    let entry = info.get_entry_point(index);
    for (h, var) in m.global_variables.iter() {
        if let Some(slot) = &var.binding
            && !entry[h].is_empty()
        {
            if slot.group != 0 || slot.binding >= 32 {
                return Err("unsupported XRS resource binding".into());
            }
            mask |= 1u32 << slot.binding;
        }
    }
    Ok(mask)
}
