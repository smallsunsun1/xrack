//! Probe kernels are assembled from the same optimized instructions for
//! build-time and live MLIR. Host bindings come from Naga reflection.
use super::{Builder, Inst, Val, entry, ffi, helper, operand, reflect, ty, validate};
use naga::{
    AddressSpace, ArraySize, Barrier, BinaryOperator as Op, BuiltIn, Expression as E, Function,
    GlobalVariable, Handle, MathFunction as Math, Module, ResourceBinding, Scalar, Span,
    Statement as S, StorageAccess, Type, TypeInner,
    VectorSize::{Quad, Tri},
};
type Global = Handle<GlobalVariable>;
type Ty = Handle<Type>;
type FnId = Handle<Function>;

struct Layout {
    frame: Global,
    seed: Global,
    history: Global,
    material: Global,
    source: Global,
    dest: Global,
    solution: Global,
    tile: Global,
    cell: FnId,
    index: FnId,
    grid: FnId,
    energy: FnId,
    albedo: FnId,
    uint: Ty,
    cell_ty: Ty,
    rgb: Ty,
    rgba: Ty,
    storage: Ty,
    dims: u32,
    params: u32,
    low: u32,
    high: u32,
}

fn storage(m: &mut Module, name: &str, binding: u32, base: Ty, stride: u32, write: bool) -> Global {
    let ty = ty(
        m,
        TypeInner::Array {
            base,
            size: ArraySize::Dynamic,
            stride,
        },
    );
    let mut access = StorageAccess::LOAD;
    if write {
        access |= StorageAccess::STORE;
    }
    m.global_variables.append(
        GlobalVariable {
            name: Some(name.into()),
            ty,
            space: AddressSpace::Storage { access },
            binding: Some(ResourceBinding { group: 0, binding }),
            init: None,
            memory_decorations: Default::default(),
        },
        Span::UNDEFINED,
    )
}

impl Layout {
    fn new(m: &mut Module, aligned: bool) -> Result<Self, String> {
        let find = |binding| {
            m.global_variables
                .iter()
                .find(|(_, g)| g.binding == Some(ResourceBinding { group: 0, binding }))
                .map(|(id, _)| id)
                .ok_or_else(|| format!("missing probe binding {binding}"))
        };
        let (frame, seed, history) = (find(0)?, find(3)?, find(6)?);
        let TypeInner::Struct { members, .. } = &m.types[m.global_variables[frame].ty].inner else {
            return Err("invalid Frame type".into());
        };
        let field = |name: &str| {
            members
                .iter()
                .position(|v| v.name.as_deref() == Some(name))
                .map(|i| i as u32)
                .ok_or_else(|| format!("missing Frame.{name}"))
        };
        let (dims, params, low, high) = (
            field("dims")?,
            field("params")?,
            field("commit_low")?,
            field("commit_high")?,
        );
        let uint = ty(m, TypeInner::Scalar(Scalar::U32));
        let scalar = ty(m, TypeInner::Scalar(Scalar::F32));
        let cell_ty = ty(
            m,
            TypeInner::Vector {
                size: Tri,
                scalar: Scalar::U32,
            },
        );
        let rgb = ty(
            m,
            TypeInner::Vector {
                size: Tri,
                scalar: Scalar::F32,
            },
        );
        let rgba = ty(
            m,
            TypeInner::Vector {
                size: Quad,
                scalar: Scalar::F32,
            },
        );
        let (storage_ty, stride) = if aligned {
            (rgba, 16)
        } else {
            let members = ["r", "g", "b"]
                .into_iter()
                .enumerate()
                .map(|(i, name)| naga::StructMember {
                    name: Some(name.into()),
                    ty: scalar,
                    binding: None,
                    offset: i as u32 * 4,
                })
                .collect();
            (ty(m, TypeInner::Struct { members, span: 12 }), 12)
        };
        let tile_ty = ty(
            m,
            TypeInner::Array {
                base: rgba,
                size: ArraySize::Constant(64.try_into().map_err(|_| "invalid probe tile")?),
                stride: 16,
            },
        );
        let tile = m.global_variables.append(
            GlobalVariable {
                name: Some("xrs_tile".into()),
                space: AddressSpace::WorkGroup,
                binding: None,
                ty: tile_ty,
                init: None,
                memory_decorations: Default::default(),
            },
            Span::UNDEFINED,
        );
        Ok(Self {
            frame,
            seed,
            history,
            tile,
            material: storage(m, "xrs_material", 8, storage_ty, stride, true),
            source: storage(m, "xrs_source", 9, storage_ty, stride, false),
            dest: storage(m, "xrs_dest", 10, storage_ty, stride, true),
            solution: storage(m, "xrs_solution", 12, rgba, 16, true),
            cell: helper(m, "probe_cell")?,
            index: helper(m, "index3")?,
            grid: helper(m, "grid_offset")?,
            energy: helper(m, "probe_energy")?,
            albedo: helper(m, "material_albedo")?,
            uint,
            cell_ty,
            rgb,
            rgba,
            storage: storage_ty,
            dims,
            params,
            low,
            high,
        })
    }
    fn pack(&self, b: &Builder, rgb: Val) -> Val {
        if self.storage == self.rgba {
            b.compose(self.rgba, vec![rgb, b.f(0.)])
        } else {
            b.compose(self.storage, (0..3).map(|i| b.at(rgb, i)).collect())
        }
    }
    fn unpack(&self, b: &Builder, v: Val) -> Val {
        if self.storage == self.rgba {
            b.swizzle(Tri, v)
        } else {
            b.compose(self.rgb, (0..3).map(|i| b.at(v, i)).collect())
        }
    }
    fn field(&self, b: &Builder, index: u32) -> Val {
        b.load(b.at(b.global(self.frame), index))
    }
    fn gather(&self, b: &Builder, p: Val, seed: bool) -> Val {
        // Preserve loop-carried ordering around the reflectance FMA.
        let sum = b.local(self.rgb);
        let axis = b.local(self.uint);
        let offset = b.local(self.cell_ty);
        b.store(sum, b.expr(E::ZeroValue(self.rgb)));
        b.store(axis, b.u(0));
        let body = b.block(|| {
            let i = b.load(axis);
            b.when(b.binary(Op::GreaterEqual, i, b.u(3)), || b.push(S::Break));
            b.store(offset, b.expr(E::ZeroValue(self.cell_ty)));
            b.store(b.index(offset, i), b.u(1));
            let component = b.index(p, i);
            for plus in [false, true] {
                let test = if plus {
                    b.binary(
                        Op::Less,
                        b.add(component, b.u(1)),
                        b.index(self.field(b, self.dims), i),
                    )
                } else {
                    b.binary(Op::Greater, component, b.u(0))
                };
                b.when(test, || {
                    let delta = b.load(offset);
                    let neighbor = if plus {
                        b.add(p, delta)
                    } else {
                        b.sub(p, delta)
                    };
                    let index = b.call(self.index, vec![neighbor]);
                    let value = b
                        .load(b.index(b.global(if seed { self.seed } else { self.source }), index));
                    let rgb = if seed {
                        b.swizzle(Tri, value)
                    } else {
                        self.unpack(b, value)
                    };
                    b.store(sum, b.add(b.load(sum), rgb));
                });
            }
        });
        let continuing = b.block(|| b.store(axis, b.add(b.load(axis), b.u(1))));
        b.push(S::Loop {
            body,
            continuing,
            break_if: None,
        });
        b.load(sum)
    }

    fn region(
        &self,
        b: &Builder,
        p: Val,
        ops: &[Inst],
        values: &mut Vec<Val>,
    ) -> Result<(), String> {
        let idx = b.call(self.index, vec![p]);
        let addr = |buffer, index| b.index(b.global(buffer), index);
        let layer = || b.add(b.call(self.grid, vec![]), idx);
        for op in ops {
            let arg = |i| operand(values, i);
            let a = || arg(op.a);
            let rhs = || arg(op.b);
            let value = match op.op {
                ffi::XRS_ILLUMINATION => b.call(self.energy, vec![a()?]),
                ffi::XRS_MATERIAL => b.call(self.albedo, vec![a()?]),
                ffi::XRS_SEED => b.load(addr(self.seed, idx)),
                ffi::XRS_ALBEDO => self.unpack(b, b.load(addr(self.material, idx))),
                ffi::XRS_GATHER => self.gather(b, a()?, op.b != 0),
                ffi::XRS_RGB => b.swizzle(Tri, a()?),
                ffi::XRS_ALPHA => b.at(a()?, 3),
                ffi::XRS_SCALE | ffi::XRS_MUL => b.mul(a()?, rhs()?),
                ffi::XRS_ADD => b.add(a()?, rhs()?),
                ffi::XRS_FMA => b.math(Math::Fma, a()?, Some(rhs()?), Some(arg(op.c)?)),
                ffi::XRS_REFLECT => b.mul(
                    a()?,
                    b.binary(Op::Divide, b.at(self.field(b, self.params), 2), b.f(6.)),
                ),
                ffi::XRS_PACK => b.compose(self.rgba, vec![a()?, rhs()?]),
                ffi::XRS_INDIRECT => {
                    let alpha = b.at(a()?, 3);
                    let color = b.sub(b.swizzle(Tri, a()?), b.mul(b.swizzle(Tri, rhs()?), alpha));
                    let light =
                        b.math(Math::Max, b.expr(E::ZeroValue(self.rgb)), Some(color), None);
                    b.compose(self.rgba, vec![light, alpha])
                }
                ffi::XRS_HISTORY => b.load(addr(self.history, layer())),
                ffi::XRS_SOLUTION => b.load(addr(self.solution, layer())),
                ffi::XRS_BLEND => {
                    let alpha = b.at(a()?, 3);
                    let condition = b.binary(Op::Equal, b.at(rhs()?, 3), alpha);
                    let weight = b.expr(E::Select {
                        condition,
                        accept: b.at(self.field(b, self.params), 1),
                        reject: b.f(0.),
                    });
                    let rgb = b.math(
                        Math::Mix,
                        b.swizzle(Tri, a()?),
                        Some(b.swizzle(Tri, rhs()?)),
                        Some(weight),
                    );
                    b.compose(self.rgba, vec![rgb, alpha])
                }
                ffi::XRS_SAVE_SEED | ffi::XRS_SAVE_BOUNCE | ffi::XRS_SAVE_ALBEDO => {
                    let (buffer, data) = match op.op {
                        ffi::XRS_SAVE_SEED => (self.seed, rhs()?),
                        ffi::XRS_SAVE_ALBEDO => (self.material, self.pack(b, rhs()?)),
                        _ => (self.dest, self.pack(b, rhs()?)),
                    };
                    b.store(addr(buffer, idx), data);
                    continue;
                }
                ffi::XRS_SAVE_HISTORY | ffi::XRS_SAVE_SOLUTION => {
                    let target = if op.op == ffi::XRS_SAVE_HISTORY {
                        self.history
                    } else {
                        self.solution
                    };
                    let low = b.all(b.binary(
                        Op::GreaterEqual,
                        a()?,
                        b.swizzle(Tri, self.field(b, self.low)),
                    ));
                    let high =
                        b.all(b.binary(Op::Less, a()?, b.swizzle(Tri, self.field(b, self.high))));
                    let data = rhs()?;
                    b.when(b.binary(Op::LogicalAnd, low, high), || {
                        b.store(addr(target, layer()), data)
                    });
                    continue;
                }
                _ => return Err(format!("invalid XRS probe instruction {}", op.op)),
            };
            b.name(value, format!("v{}", values.len()));
            values.push(value);
        }
        Ok(())
    }

    fn kernel(&self, m: &mut Module, name: &str, ops: &[Inst]) -> Result<(), String> {
        let (cell, ops) = ops.split_first().ok_or("empty XRS kernel")?;
        if cell.op != ffi::XRS_CELL {
            return Err("missing probe cell".into());
        }
        let b = Builder::default();
        let gid = b.arg(self.cell_ty, Some(BuiltIn::GlobalInvocationId));
        let lane = b.arg(self.uint, Some(BuiltIn::LocalInvocationIndex));
        let p = b.call(self.cell, vec![gid]);
        let valid = b.all(b.binary(Op::Less, p, b.swizzle(Tri, self.field(&b, self.dims))));
        let mut values = vec![p];
        let rest = if let Some(n) = ops.iter().position(|op| op.op == ffi::XRS_ROUND) {
            let tile = b.index(b.global(self.tile), lane);
            let accept = b.try_block(|| {
                self.region(&b, p, &ops[..n], &mut values)?;
                b.store(tile, operand(&values, ops[n].a)?);
                Ok(())
            })?;
            b.push(S::If {
                condition: valid,
                accept,
                reject: naga::Block::new(),
            });
            b.push(S::ControlBarrier(Barrier::WORK_GROUP));
            b.when(
                b.expr(E::Unary {
                    op: naga::UnaryOperator::LogicalNot,
                    expr: valid,
                }),
                || b.push(S::Return { value: None }),
            );
            values.push(b.load(tile));
            &ops[n + 1..]
        } else {
            b.when(
                b.expr(E::Unary {
                    op: naga::UnaryOperator::LogicalNot,
                    expr: valid,
                }),
                || b.push(S::Return { value: None }),
            );
            ops
        };
        self.region(&b, p, rest, &mut values)?;
        b.push(S::Return { value: None });
        entry(m, name, b.finish(), naga::ShaderStage::Compute, [4, 4, 4]);
        Ok(())
    }
}

pub(in crate::graph) fn probes(
    m: &mut Module,
    aligned: bool,
    ops: &[&[Inst]],
) -> Result<Vec<(&'static str, Vec<u32>)>, String> {
    if ops.len() != crate::KERNELS.len() {
        return Err("incomplete probe program".into());
    }
    m.entry_points.clear();
    let layout = Layout::new(m, aligned)?;
    for (&(name, _), &kernel) in crate::KERNELS.iter().zip(ops) {
        layout.kernel(m, name, kernel)?;
    }
    let info = validate(m)?;
    crate::KERNELS
        .iter()
        .enumerate()
        .map(|(n, &(name, _))| {
            let mask = reflect(m, &info, n)?;
            Ok((name, (0..32).filter(|i| mask & (1u32 << i) != 0).collect()))
        })
        .collect()
}
