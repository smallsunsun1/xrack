//! Offline and live GI share one SSA encoding and one Naga builder.
use super::naga_ir;
use crate::{KERNELS, Kernel};

pub struct Program {
    pub module: naga::Module,
    entries: Vec<(&'static str, Vec<u32>)>,
}
impl Program {
    pub fn resolve(
        &self,
        kind: Kernel,
        first: bool,
        cached: bool,
    ) -> Option<(&'static str, &[u32])> {
        let i = crate::select_kernel(kind, first, cached)?;
        let (name, roles) = self.entries.get(i)?;
        Some((*name, roles))
    }
    pub fn entries(&self) -> impl Iterator<Item = (&'static str, &[u32])> {
        self.entries
            .iter()
            .map(|&(name, ref roles)| (name, roles.as_slice()))
    }
}

pub fn compile(library: &str, aligned: bool, live: bool) -> Result<Program, String> {
    #[cfg(xrg_live)]
    if live {
        let start = std::time::Instant::now();
        let compiled = lower::compile()?;
        let kernels = compiled
            .kernels
            .iter()
            .map(Vec::as_slice)
            .collect::<Vec<_>>();
        let target = std::time::Instant::now();
        let mut module =
            naga::front::wgsl::parse_str(library).map_err(|e| e.emit_to_string(library))?;
        let entries = naga_ir::probes(&mut module, aligned, &kernels)?;
        if std::env::var_os("XRACK_XRG_TRACE").is_some() {
            let [build, verify, optimize, export] = compiled.timings;
            eprintln!(
                "xrg-shader,{build},{verify},{optimize},{},{}",
                export + target.elapsed().as_nanos(),
                start.elapsed().as_nanos()
            );
        }
        return Ok(Program { module, entries });
    }
    #[cfg(not(xrg_live))]
    if live {
        return Err("live MLIR requires --define=xrg_live=true".into());
    }
    let mut module =
        naga::front::wgsl::parse_str(library).map_err(|e| e.emit_to_string(library))?;
    let frozen = KERNELS.iter().map(|&(_, ops)| ops).collect::<Vec<_>>();
    let entries = naga_ir::probes(&mut module, aligned, &frozen)?;
    Ok(Program { module, entries })
}

#[cfg(xrg_live)]
mod lower {
    use super::*;
    use crate::xrs_ir as ffi;
    use crate::xrs_ops::Builder;
    struct Entry {
        kernel: Kernel,
        first: bool,
        cached: bool,
    }

    fn declare(b: Builder<'_, '_>, s: &Entry) -> Result<(), String> {
        let p = b.cell()?;
        if s.kernel == Kernel::Seed {
            let light = b.illumination(p)?;
            b.store_seed(p, light)?;
            if s.cached {
                let material = b.material(p)?;
                b.store_material(p, material)?;
            }
            return Ok(());
        }
        let signal = if s.kernel == Kernel::Replay {
            b.load_solution(p)?
        } else {
            let seed = b.load_seed(p)?;
            let material = if s.cached {
                b.load_material(p)?
            } else {
                b.material(p)?
            };
            let neighbors = b.gather6(p, s.first)?;
            let alpha = b.alpha(seed)?;
            let rgb = b.rgb(seed)?;
            let mask = b.scale(alpha, material)?;
            let incoming = b.mul(mask, neighbors)?;
            let bounced = b.reflect(incoming)?;
            let next = b.add(rgb, bounced)?;
            if s.kernel == Kernel::Step {
                return b.store_bounce(p, next);
            }
            let packed = b.pack(next, alpha)?;
            let rounded = b.round_workgroup(packed)?;
            let seed = b.load_seed(p)?;
            let indirect = b.indirect(rounded, seed)?;
            if s.kernel == Kernel::Record {
                b.store_solution(p, indirect)?;
            }
            indirect
        };
        let history = b.load_history(p)?;
        let blended = b.blend(signal, history)?;
        b.store_history(p, blended)
    }

    pub(super) struct Compiled {
        pub(super) kernels: Vec<Vec<ffi::XrsInstruction>>,
        pub(super) timings: [u128; 4],
    }
    pub(super) fn compile() -> Result<Compiled, String> {
        let dump = std::env::var_os("XRACK_XRG_DUMP").is_some();
        let code = naga_ir::lower(ffi::XRS_PROBES, dump, |root| {
            for kernel in [
                Kernel::Seed,
                Kernel::Step,
                Kernel::Finish,
                Kernel::Record,
                Kernel::Replay,
            ] {
                for first in [false, true] {
                    for cached in [false, true] {
                        if let Some(slot) = crate::select_kernel(kernel, first, cached) {
                            root.nested("xrs.kernel", KERNELS[slot].0, |block| {
                                declare(
                                    Builder(block),
                                    &Entry {
                                        kernel,
                                        first,
                                        cached,
                                    },
                                )
                            })?;
                        }
                    }
                }
            }
            Ok(())
        })?;
        if dump {
            eprintln!(
                "// XRS probes before\n{}\n// after\n{}",
                code.before, code.after
            );
        }
        let mut result: Vec<Vec<ffi::XrsInstruction>> = Vec::new();
        for op in code.ops {
            if op.op == ffi::XRS_KERNEL {
                if op.a as usize != result.len() {
                    return Err("invalid XRS kernel order".into());
                }
                result.push(vec![]);
            } else {
                result
                    .last_mut()
                    .ok_or("missing XRS kernel header")?
                    .push(op);
            }
        }
        Ok(Compiled {
            kernels: result,
            timings: [
                code.build_ns,
                code.verify_ns.into(),
                code.optimize_ns.into(),
                code.emit_ns.into(),
            ],
        })
    }
    #[test]
    fn offline_and_live_probes_match() {
        let actual = compile().unwrap().kernels;
        assert_eq!(actual.len(), 15);
        for (ops, &(name, expected)) in actual.iter().zip(KERNELS) {
            let words = |op: &ffi::XrsInstruction| [op.op as u32, op.a, op.b, op.c];
            assert!(
                ops.iter().map(words).eq(expected.iter().map(words)),
                "{name}"
            );
        }
    }
}
