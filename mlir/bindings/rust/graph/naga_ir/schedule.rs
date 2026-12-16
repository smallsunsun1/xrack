//! Read the structured program emitted after MLIR's workgroup and CSE passes.
//! Each record has a stable value ID. Child-scope values are invalidated at
//! region exit, including the loop induction variable.
use super::{Builder, Code, Val, ffi, tile::Layout, ty};
use crate::schedule_ops::Step;
use naga::{
    AddressSpace, ArraySize, Barrier, BinaryOperator as Op, BuiltIn, Function, GlobalVariable,
    Handle, MathFunction as Math, Module, Scalar, ScalarKind::Sint, Span, Statement as S, Type,
    TypeInner, VectorSize::Tri,
};

struct Reader<'a> {
    layout: &'a Layout,
    module: &'a mut Module,
    code: &'a [ffi::XrsStep],
    values: Vec<Option<Val>>,
    pos: usize,
    producer: Handle<Function>,
    input: [Val; 3],
    extent: Val,
    int: Handle<Type>,
    bytes: u32,
}

impl Layout {
    pub(super) fn fused(
        &self,
        m: &mut Module,
        producer: Handle<Function>,
        code: &Code,
    ) -> Result<(), String> {
        let b = Builder::default();
        let input = [
            BuiltIn::WorkGroupId,
            BuiltIn::LocalInvocationId,
            BuiltIn::GlobalInvocationId,
        ]
        .map(|builtin| b.arg(self.uint3, Some(builtin)));
        let extent = b.size(b.global(self.output));
        let int = ty(m, TypeInner::Scalar(Scalar::I32));
        let mut r = Reader {
            layout: self,
            module: m,
            code: &code.steps,
            values: vec![None; code.steps.len()],
            pos: 0,
            producer,
            input,
            extent,
            int,
            bytes: 0,
        };
        r.region(&b, 0)?;
        if r.bytes != code.shared_bytes {
            return Err("incorrect workgroup storage size".into());
        }
        self.entry(m, "xrs_fused", b);
        Ok(())
    }
}
impl Reader<'_> {
    fn region(&mut self, b: &Builder, depth: u32) -> Result<(), String> {
        if depth > 2 {
            return Err("unsupported schedule nesting".into());
        }
        let start = self.pos;
        let layout = self.layout;
        while let Some(raw) = self.code.get(self.pos) {
            let id = self.pos;
            self.pos += 1;
            let step = Step::read(raw, |ref_id| {
                self.values[..id]
                    .get(ref_id as usize)
                    .copied()
                    .flatten()
                    .ok_or_else(|| format!("invalid schedule reference {ref_id} at {id}"))
            })?;
            let axis = |value, axis| {
                if axis < 2 {
                    Ok(b.cast(b.at(value, axis), Sint))
                } else {
                    Err("invalid workgroup axis")
                }
            };
            let v = match step {
                Step::End => {
                    if depth == 0 {
                        return Err("unmatched schedule end".into());
                    }
                    self.values[start..id].fill(None);
                    return Ok(());
                }
                Step::For { start, limit, step } => {
                    let ptr = b.local(self.int);
                    b.store(ptr, start);
                    let body = b.try_block(|| {
                        let i = b.load(ptr);
                        b.when(b.binary(Op::GreaterEqual, i, limit), || b.push(S::Break));
                        self.values[id] = Some(i);
                        self.region(b, depth + 1)
                    })?;
                    self.values[id] = None;
                    let continuing = b.block(|| b.store(ptr, b.add(b.load(ptr), step)));
                    b.push(S::Loop {
                        body,
                        continuing,
                        break_if: None,
                    });
                    continue;
                }
                Step::If { condition } => {
                    let accept = b.try_block(|| self.region(b, depth + 1))?;
                    b.push(S::If {
                        condition,
                        accept,
                        reject: naga::Block::new(),
                    });
                    continue;
                }
                Step::Barrier => {
                    if depth != 0 {
                        return Err("divergent workgroup barrier".into());
                    }
                    b.push(S::ControlBarrier(Barrier::WORK_GROUP));
                    continue;
                }
                Step::Allocate { count } => {
                    let size = std::num::NonZeroU32::new(count).ok_or("empty workgroup storage")?;
                    self.bytes = self
                        .bytes
                        .checked_add(count.checked_mul(16).ok_or("oversized allocation")?)
                        .ok_or("tile allocation overflow")?;
                    let array = ty(
                        self.module,
                        TypeInner::Array {
                            base: layout.float3,
                            size: ArraySize::Constant(size),
                            stride: 16,
                        },
                    );
                    let cache = self.module.global_variables.append(
                        GlobalVariable {
                            name: Some(format!("xrs_cache_{id}")),
                            space: AddressSpace::WorkGroup,
                            binding: None,
                            ty: array,
                            init: None,
                            memory_decorations: Default::default(),
                        },
                        Span::UNDEFINED,
                    );
                    b.global(cache)
                }
                Step::Read { array, index } => b.load(b.index(array, index)),
                Step::Write {
                    array,
                    index,
                    value,
                } => {
                    b.store(b.index(array, index), value);
                    continue;
                }
                Step::Int { bits } => b.i(bits as i32),
                Step::Float { bits } => b.f(f32::from_bits(bits)),
                Step::Global { axis: i } => axis(self.input[2], i)?,
                Step::Thread { axis: i } => axis(self.input[1], i)?,
                Step::Group { axis: i } => axis(self.input[0], i)?,
                Step::Extent { axis: i } => axis(self.extent, i)?,
                Step::Add { lhs, rhs } => b.add(lhs, rhs),
                Step::Mul { lhs, rhs } => b.mul(lhs, rhs),
                Step::Sub { lhs, rhs } => b.sub(lhs, rhs),
                Step::Div { lhs, rhs } => b.binary(Op::Divide, lhs, rhs),
                Step::Rem { lhs, rhs } => b.binary(Op::Modulo, lhs, rhs),
                Step::Min { lhs, rhs } => b.math(Math::Min, lhs, Some(rhs), None),
                Step::Max { lhs, rhs } => b.math(Math::Max, lhs, Some(rhs), None),
                Step::Less { lhs, rhs } => b.binary(Op::Less, lhs, rhs),
                Step::Ge { lhs, rhs } => b.binary(Op::GreaterEqual, lhs, rhs),
                Step::And { lhs, rhs } => b.binary(Op::LogicalAnd, lhs, rhs),
                Step::Splat { value } => b.splat(Tri, value),
                Step::Producer { x, y } => {
                    b.call(self.producer, vec![b.compose(layout.int2, vec![x, y])])
                }
                Step::StoreHalf { value } => b.call(layout.store_half, vec![value]),
                Step::ReadHalf { value } => b.call(layout.sample_half, vec![value]),
                Step::Highlight { value } => b.call(layout.highlight, vec![value]),
                Step::Mix {
                    a,
                    b: other,
                    factor,
                } => b.math(Math::Mix, a, Some(other), Some(factor)),
                Step::SaveMid { x, y, value } => {
                    layout.store(
                        b,
                        b.global(layout.mid),
                        b.compose(layout.int2, vec![x, y]),
                        value,
                    );
                    continue;
                }
                Step::SaveEnd { x, y, value } => {
                    layout.store(
                        b,
                        b.global(layout.output),
                        b.compose(layout.int2, vec![x, y]),
                        value,
                    );
                    continue;
                }
                _ => return Err("unexpected window opcode in a tile schedule".into()),
            };
            self.values[id] = Some(v);
        }
        if depth != 0 {
            return Err("unterminated schedule region".into());
        }
        Ok(())
    }
}
