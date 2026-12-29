//! Specialize a pair of signed, inclusive WGSL window loops. Match the
//! structured Naga IR, never source text. The original loops remain available
//! if the dynamic radius differs from the hint.
use super::builder::operands;
use super::{Bin, Builder, E, Math, Module, Scalar, TypeInner, Val, ffi, lower, ty, validate};
use crate::{schedule_ops::Step, xrs_ops};
use naga::{Block, Function, Handle, Literal, LocalVariable, Statement as S, UnaryOperator};
use xrack_mlir::builder::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowPass {
    /// Bounded SCF loops with a dynamic fallback.
    Fixed,
    /// Fully expand both loops without removing per-tap guards.
    Unroll,
    /// Require a proven 2-D bounds check, use the fallback on the perimeter.
    Interior,
    /// Also lower safe conditional updates to selects of local f32 values.
    Predicate,
}

pub struct Window {
    pub candidates: [[u32; 2]; 3],
    pub module: Module,
    pub before: String,
    pub after: String,
    pub optimize_ns: u64,
    pub steps: usize,
    entry_index: usize,
}

impl Window {
    /// Change only the launch geometry of the specialized compute entry.
    /// The caller must guarantee independent output pixels and an extent
    /// guard for partial groups. Reject other workgroup-dependent inputs,
    /// synchronization or calls whose effects have not been analyzed.
    pub fn workgroup_variant(&self, [x, y]: [u32; 2]) -> Result<Module, String> {
        let original = self
            .module
            .entry_points
            .get(self.entry_index)
            .ok_or("missing window entry")?;
        if x == 0 || y == 0 || x.checked_mul(y).is_none() {
            return Err("invalid 2-D workgroup".into());
        }
        if original.workgroup_size == [x, y, 1] {
            return Ok(self.module.clone());
        }
        fn independent(block: &Block) -> bool {
            block.iter().all(|s| match s {
                S::Emit(_) | S::Return { .. } | S::Store { .. } | S::Break | S::Continue => true,
                S::Block(body) => independent(body),
                S::If { accept, reject, .. } => independent(accept) && independent(reject),
                S::Loop {
                    body, continuing, ..
                } => independent(body) && independent(continuing),
                _ => false,
            })
        }
        let f = &original.function;
        if original.stage!=naga::ShaderStage::Compute || original.workgroup_size[2]!=1 ||
            original.workgroup_size_overrides.is_some() || f.arguments.len()!=1 ||
            !matches!(f.arguments[0].binding,Some(naga::Binding::BuiltIn(naga::BuiltIn::GlobalInvocationId))) ||
            f.expressions.iter().any(|(_,e)| matches!(*e,E::GlobalVariable(h) if self.module.global_variables[h].space==naga::AddressSpace::WorkGroup)) ||
            !independent(&f.body) {
            return Err("window depends on its original workgroup".into());
        }
        let mut variant = self.module.clone();
        variant.entry_points[self.entry_index].workgroup_size = [x, y, 1];
        validate(&variant)?;
        Ok(variant)
    }
}

struct Axis<'a> {
    var: Handle<LocalVariable>,
    bound: Val,
    pointer: Val,
    body: &'a Block,
}

fn axis<'a>(f: &'a Function, prefix: &[S], stmt: &'a S) -> Result<Axis<'a>, String> {
    let Some(S::Store { pointer, value }) = prefix.last() else {
        return Err("missing induction initializer".into());
    };
    let E::LocalVariable(var) = f.expressions[*pointer] else {
        return Err("expected a local counter".into());
    };
    let E::Unary {
        op: UnaryOperator::Negate,
        expr: bound,
    } = f.expressions[*value]
    else {
        return Err("expected -radius initializer".into());
    };
    let S::Loop {
        body,
        continuing,
        break_if: None,
    } = stmt
    else {
        return Err("expected a for loop".into());
    };
    let [
        S::Emit(_),
        S::If {
            condition,
            accept,
            reject,
        },
        S::Block(iteration),
    ] = &body[..]
    else {
        return Err("expected a pre-tested window loop".into());
    };
    let E::Binary {
        op: Bin::LessEqual,
        left,
        right,
    } = f.expressions[*condition]
    else {
        return Err("expected an inclusive upper bound".into());
    };
    let reads_counter = |id| matches!(f.expressions[id],E::Load{pointer:p} if matches!(f.expressions[p],E::LocalVariable(v) if v==var));
    if !reads_counter(left)
        || right != bound
        || !accept.is_empty()
        || !matches!(&reject[..], [S::Break])
    {
        return Err("inconsistent window test".into());
    }
    let Some((
        S::Store {
            pointer: p,
            value: v,
        },
        setup,
    )) = continuing.split_last()
    else {
        return Err("missing loop increment".into());
    };
    if !setup.iter().all(|s| matches!(s, S::Emit(_)))
        || !matches!(f.expressions[*p],E::LocalVariable(a) if a==var)
        || !matches!(f.expressions[*v],E::Binary{op:Bin::Add,left,right} if reads_counter(left) && matches!(f.expressions[right],E::Literal(Literal::I32(1))))
    {
        return Err("expected unit increment".into());
    }
    Ok(Axis {
        var,
        bound,
        pointer: *pointer,
        body: iteration,
    })
}

// Naga short-circuits "any(tap < 0) || any(vec2u(tap) >= extent)"
// through a temporary. Only match the exact address expression, the same
// temporary and a dominating extent. No instruction is identified by name.
struct Bounds {
    at: usize,
    base: Val,
    extent: Val,
}
fn bounds(f: &Function, outer: usize, x: &Axis<'_>, y: &Axis<'_>) -> Option<Bounds> {
    use naga::{RelationalFunction::Any, ScalarKind, SwizzleComponent as Lane, VectorSize::Bi};
    let e = &f.expressions;
    let at = x.body.iter().position(|s| !matches!(s, S::Emit(_)))?;
    let [
        S::If {
            condition,
            accept,
            reject,
        },
        S::Emit(load),
        S::If {
            condition: skip,
            accept: exit,
            reject: other,
        },
        ..,
    ] = &x.body[at..]
    else {
        return None;
    };
    if !matches!(&exit[..], [S::Continue]) || !other.is_empty() || load.clone().ne([*skip]) {
        return None;
    }
    let [
        S::Emit(compute),
        S::Store {
            pointer,
            value: upper,
        },
    ] = &accept[..]
    else {
        return None;
    };
    let [
        S::Store {
            pointer: alt,
            value: yes,
        },
    ] = &reject[..]
    else {
        return None;
    };
    let E::LocalVariable(tmp) = e[*pointer] else {
        return None;
    };
    let E::Load { pointer: p } = e[*skip] else {
        return None;
    };
    if f.local_variables[tmp].name.is_some() || pointer!=alt || !matches!(e[*yes],E::Literal(Literal::Bool(true)))
        || !matches!(e[p],E::LocalVariable(id) if id==tmp) ||
        f.expressions.iter().any(|(h,expr)|h!=*skip && matches!(*expr,E::Load{pointer:q} if matches!(e[q],E::LocalVariable(id) if id==tmp))) {return None;}
    let E::Unary {
        op: UnaryOperator::LogicalNot,
        expr: lower,
    } = e[*condition]
    else {
        return None;
    };
    let E::Relational {
        fun: Any,
        argument: negative,
    } = e[lower]
    else {
        return None;
    };
    let E::Binary {
        op: Bin::Less,
        left: tap,
        right: z,
    } = e[negative]
    else {
        return None;
    };
    let E::Splat {
        size: Bi,
        value: zero,
    } = e[z]
    else {
        return None;
    };
    if !matches!(e[zero], E::Literal(Literal::I32(0))) {
        return None;
    }
    let E::Relational {
        fun: Any,
        argument: overflow,
    } = e[*upper]
    else {
        return None;
    };
    let E::Binary {
        op: Bin::GreaterEqual,
        left: cast,
        right: extent,
    } = e[overflow]
    else {
        return None;
    };
    let E::As {
        expr: again,
        kind: ScalarKind::Uint,
        convert: Some(4),
    } = e[cast]
    else {
        return None;
    };
    if again != tap
        || compute.clone().ne([cast, overflow, *upper])
        || !f.body[..outer]
            .iter()
            .any(|s| matches!(s,S::Emit(r) if r.clone().any(|h|h==extent)))
    {
        return None;
    }
    let E::Binary {
        op: Bin::Add,
        left: origin,
        right: offset,
    } = e[tap]
    else {
        return None;
    };
    let E::As {
        expr: xy,
        kind: ScalarKind::Sint,
        convert: Some(4),
    } = e[origin]
    else {
        return None;
    };
    let E::Swizzle {
        vector: base,
        size: Bi,
        pattern: [Lane::X, Lane::Y, ..],
    } = e[xy]
    else {
        return None;
    };
    let E::FunctionArgument(index) = e[base] else {
        return None;
    };
    if !matches!(
        f.arguments.get(index as usize)?.binding,
        Some(naga::Binding::BuiltIn(naga::BuiltIn::GlobalInvocationId))
    ) {
        return None;
    }
    let E::Compose { ref components, .. } = e[offset] else {
        return None;
    };
    let [dx, dy] = components[..] else {
        return None;
    };
    for (v, counter) in [(dx, x.var), (dy, y.var)] {
        let E::Load { pointer } = e[v] else {
            return None;
        };
        if !matches!(e[pointer],E::LocalVariable(id) if id==counter) {
            return None;
        }
    }
    Some(Bounds { at, base, extent })
}

struct Import<'a, 'ir> {
    b: xrs_ops::Builder<'a, 'ir>,
    f: &'a Function,
    types: &'a naga::UniqueArena<naga::Type>,
    info: &'a naga::valid::FunctionInfo,
    axes: [Handle<LocalVariable>; 2],
    ids: Vec<Option<Value<'ir, i32>>>,
}

impl<'ir> Import<'_, 'ir> {
    fn axis(&self, p: Val) -> Option<usize> {
        let E::LocalVariable(id) = self.f.expressions[p] else {
            return None;
        };
        self.axes.iter().position(|a| a == &id)
    }
    fn value(&mut self, h: Val) -> Result<Value<'ir, i32>, String> {
        if let Some(v) = self.ids[h.index()] {
            return Ok(v);
        }
        let input = if let E::LocalVariable(id) = self.f.expressions[h]
            && matches!(
                self.types[self.f.local_variables[id].ty].inner,
                TypeInner::Scalar(Scalar::F32)
            ) {
            self.b.local_f32(h.index() as u32)?
        } else {
            self.b.capture(h.index() as u32)?
        };
        self.ids[h.index()] = Some(input);
        Ok(input)
    }
    fn expression(&mut self, h: Val) -> Result<Value<'ir, i32>, String> {
        let mut e = self.f.expressions[h].clone();
        if let E::Load { pointer } = e {
            if let Some(axis) = self.axis(pointer) {
                return self.b.axis(axis as u32);
            }
            let p = self.value(pointer)?;
            return self.b.read_value(p);
        }
        if let E::Math {
            fun: Math::Abs,
            arg,
            ..
        } = e
            && let E::Load { pointer } = self.f.expressions[arg]
            && self.axis(pointer).is_some()
        {
            let v = self.value(arg)?;
            return self.b.abs_index(v);
        }
        let mut args = Vec::new();
        let mut kind = operands(&mut e, |v| args.push(*v))?;
        if matches!(
            self.info[h].ty.inner_with(self.types),
            TypeInner::Scalar(Scalar::F32)
        ) && matches!(
            e,
            E::Binary {
                op: Bin::Add | Bin::Subtract | Bin::Multiply,
                ..
            } | E::Math {
                fun: Math::Abs | Math::SmoothStep,
                ..
            } | E::As {
                kind: naga::ScalarKind::Float,
                ..
            } | E::AccessIndex { .. }
        ) {
            kind = "safe_fp";
        }
        if args.len() > 8 {
            return Err("oversized window operation".into());
        }
        let values = args
            .into_iter()
            .map(|arg| self.value(arg))
            .collect::<Result<Vec<_>, _>>()?;
        self.b.eval(&values, h.index() as u32, kind)
    }
    fn block(&mut self, body: &[S], depth: u32, allow_continue: bool) -> Result<(), String> {
        if depth > 12 {
            return Err("deeply nested window".into());
        }
        for (n, stmt) in body.iter().enumerate() {
            match stmt {
                S::Emit(range) => {
                    for h in range.clone() {
                        self.ids[h.index()] = Some(self.expression(h)?);
                    }
                }
                S::Store { pointer, value } => {
                    if self.axis(*pointer).is_some() {
                        return Err("mutated induction variable".into());
                    }
                    let p = self.value(*pointer)?;
                    let v = self.value(*value)?;
                    self.b.assign(p, v)?;
                }
                S::If {
                    condition,
                    accept,
                    reject,
                } => {
                    let test = self.value(*condition)?;
                    self.b.begin_if(test)?;
                    if matches!(&accept[..], [S::Continue]) && reject.is_empty() && allow_continue {
                        // Predicate the remaining operations. The only Continue
                        // we move is a top-level early exit from the inner loop.
                        self.b.otherwise()?;
                        self.block(&body[n + 1..], depth + 1, true)?;
                        self.b.end_if()?;
                        return Ok(());
                    }
                    self.block(accept, depth + 1, false)?;
                    self.b.otherwise()?;
                    self.block(reject, depth + 1, false)?;
                    self.b.end_if()?;
                }
                _ => return Err(format!("unsupported statement in window: {stmt:?}")),
            }
        }
        Ok(())
    }
}

struct Reader<'a> {
    source: &'a Function,
    original: Vec<Val>,
    values: Vec<Option<Val>>,
    steps: &'a [ffi::XrsStep],
    int: Handle<naga::Type>,
    pos: usize,
}
impl Reader<'_> {
    // true denotes a following else block.
    fn region(&mut self, b: &Builder, depth: usize) -> Result<bool, String> {
        if depth > 16 {
            return Err("window nesting limit".into());
        }
        let start = self.pos;
        let mut args = Vec::new();
        while let Some(raw) = self.steps.get(self.pos) {
            let at = self.pos;
            self.pos += 1;
            let step = Step::read(raw, |id| {
                self.values[..at]
                    .get(id as usize)
                    .copied()
                    .flatten()
                    .ok_or("invalid window operand".to_string())
            })?;
            if !args.is_empty() && !matches!(step, Step::Argument { .. } | Step::Eval { .. }) {
                return Err("orphaned window operands".into());
            }
            let result = match step {
                Step::Int { bits } => b.i(bits as i32),
                Step::Capture { slot } => {
                    *self.original.get(slot as usize).ok_or("unknown capture")?
                }
                Step::Argument { value } => {
                    args.push(value);
                    continue;
                }
                Step::Eval { recipe, count } => {
                    let original = *self.original.get(recipe as usize).ok_or("missing recipe")?;
                    let mut expr = self.source.expressions[original].clone();
                    let mut n = 0;
                    operands(&mut expr, |arg| {
                        if let Some(&value) = args.get(n) {
                            *arg = value;
                        }
                        n += 1;
                    })?;
                    if n != args.len() || n != count as usize {
                        return Err("invalid expression arity".into());
                    }
                    args.clear();
                    b.expr(expr)
                }
                Step::Choose { condition, yes, no } => b.expr(E::Select {
                    condition,
                    accept: yes,
                    reject: no,
                }),
                Step::Load { pointer } => b.load(pointer),
                Step::Store { pointer, value } => {
                    b.store(pointer, value);
                    continue;
                }
                Step::AbsIndex { value } => b.math(Math::Abs, value, None, None),
                Step::If { condition } => {
                    let mut has_else = false;
                    let accept = b.try_block(|| {
                        has_else = self.region(b, depth + 1)?;
                        Ok(())
                    })?;
                    let reject = if has_else {
                        b.try_block(|| self.end(b, depth + 1))?
                    } else {
                        Block::new()
                    };
                    b.push(S::If {
                        condition,
                        accept,
                        reject,
                    });
                    continue;
                }
                Step::For { start, limit, step } => {
                    let index = b.local(self.int);
                    b.store(index, start);
                    let body = b.try_block(|| {
                        let v = b.load(index);
                        b.when(b.binary(Bin::GreaterEqual, v, limit), || b.push(S::Break));
                        self.values[at] = Some(v);
                        self.end(b, depth + 1)
                    })?;
                    self.values[at] = None;
                    let continuing = b.block(|| b.store(index, b.add(b.load(index), step)));
                    b.push(S::Loop {
                        body,
                        continuing,
                        break_if: None,
                    });
                    continue;
                }
                Step::Else | Step::End => {
                    if depth == 0 {
                        return Err("unexpected end of window".into());
                    }
                    self.values[start..at].fill(None);
                    return Ok(matches!(step, Step::Else));
                }
                _ => return Err("invalid opcode for window".into()),
            };
            self.values[at] = Some(result);
        }
        if depth != 0 || !args.is_empty() {
            return Err("truncated window".into());
        }
        Ok(false)
    }
    fn end(&mut self, b: &Builder, depth: usize) -> Result<(), String> {
        if self.region(b, depth)? {
            return Err("unexpected else in window".into());
        }
        Ok(())
    }
}

/// Optimize one top-level, square 2-D window with a proven -r..=r traversal.
/// The runtime radius guard keeps the original body for other inputs.
pub fn specialize_window(
    original: &Module,
    entry: &str,
    radius: u32,
    pass: WindowPass,
    dump: bool,
) -> Result<Window, String> {
    if !(1..=3).contains(&radius) {
        return Err("window radius must be 1..=3".into());
    }
    let info = validate(original)?;
    let index = original
        .entry_points
        .iter()
        .position(|e| e.name == entry && e.stage == naga::ShaderStage::Compute)
        .ok_or("missing compute entry")?;
    let f = &original.entry_points[index].function;
    if f.expressions.len() > 65536 || f.body.len() > 65536 {
        return Err("window entry is too large".into());
    }
    let mut loops = f
        .body
        .iter()
        .enumerate()
        .filter(|(_, s)| matches!(s, S::Loop { .. }));
    let (at, stmt) = loops.next().ok_or("missing window loop")?;
    if loops.next().is_some() {
        return Err("ambiguous outer loop".into());
    }
    let y = axis(f, &f.body[..at], stmt)?;
    let Some((inner, setup)) = y.body.split_last() else {
        return Err("empty outer loop".into());
    };
    if !matches!(setup, [S::Emit(_), S::Store { .. }]) {
        return Err("unsupported outer loop body".into());
    }
    let x = axis(f, setup, inner)?;
    if x.var == y.var
        || x.bound != y.bound
        || !matches!(
            original.types[f.local_variables[x.var].ty].inner,
            TypeInner::Scalar(Scalar::I32)
        )
    {
        return Err("expected independent signed loops with the same radius".into());
    }
    let pipeline = match pass {
        WindowPass::Fixed => ffi::XRS_WINDOW,
        WindowPass::Unroll | WindowPass::Interior | WindowPass::Predicate => ffi::XRS_UNROLL_WINDOW,
    };
    let code = lower(pipeline, dump, |root| {
        let b = xrs_ops::Builder(root);
        b.window(radius, pass == WindowPass::Predicate)?;
        let mut import = Import {
            b,
            f,
            types: &original.types,
            info: info.get_entry_point(index),
            axes: [x.var, y.var],
            ids: vec![None; f.expressions.len()],
        };
        if matches!(pass, WindowPass::Interior | WindowPass::Predicate) {
            let guard = bounds(f, at, &x, &y).ok_or("unsupported signed window bounds guard")?;
            import.block(&x.body[..guard.at], 0, false)?;
            let b = &import.b;
            let outside = b.outside(
                b.axis(0)?,
                b.axis(1)?,
                guard.base.index() as u32,
                guard.extent.index() as u32,
            )?;
            b.begin_if(outside)?;
            b.otherwise()?;
            import.block(&x.body[guard.at + 3..], 1, true)?;
            import.b.end_if()
        } else {
            import.block(x.body, 0, true)
        }
    })?;
    let mut module = original.clone();
    let int = ty(&mut module, TypeInner::Scalar(Scalar::I32));
    let mut reader = Reader {
        source: f,
        original: f.expressions.iter().map(|(h, _)| h).collect(),
        values: vec![None; code.steps.len()],
        steps: &code.steps,
        int,
        pos: 0,
    };
    let target = &mut module.entry_points[index].function;
    let mut body = std::mem::take(&mut target.body);
    let b = Builder::new(std::mem::take(target));
    let mut condition = b.binary(Bin::Equal, y.bound, b.i(radius as i32));
    if matches!(pass, WindowPass::Interior | WindowPass::Predicate) {
        let first = code.steps.first().ok_or("missing interior proof")?;
        let Step::Interior {
            base,
            extent,
            radius: r,
        } = Step::<Val>::read(first, |_| Err("invalid proof".into()))?
        else {
            return Err("missing interior proof".into());
        };
        if r != radius {
            return Err("incorrect neighborhood extent".into());
        }
        reader.pos = 1;
        let v = |slot: u32| {
            reader
                .original
                .get(slot as usize)
                .copied()
                .ok_or("invalid guard capture")
        };
        let xy = b.swizzle(naga::VectorSize::Bi, v(base)?);
        let pair = |x| b.splat(naga::VectorSize::Bi, b.u(x));
        // Test x+r in u32, while also proving that both endpoints fit in
        // the signed coordinates used by the original WGSL. No size-r wrap.
        let signed_limit = pair(1 << 31);
        let limit = b.math(Math::Min, v(extent)?, Some(signed_limit), None);
        for predicate in [
            b.binary(Bin::GreaterEqual, xy, pair(r)),
            b.binary(Bin::Less, xy, signed_limit),
            b.binary(Bin::Less, b.add(xy, pair(r)), limit),
        ] {
            condition = b.binary(Bin::LogicalAnd, condition, b.all(predicate));
        }
    }
    let accept = b.try_block(|| {
        reader.end(&b, 0)?;
        // Preserve the observable exit values even if a counter is reused.
        let exit = b.i(radius as i32 + 1);
        b.store(x.pointer, exit);
        b.store(y.pointer, exit);
        Ok(())
    })?;
    b.push(S::If {
        condition,
        accept,
        reject: Block::from_vec(vec![stmt.clone()]),
    });
    *target = b.finish();
    body.splice(at..at + 1, std::mem::take(&mut target.body));
    target.body = body;
    validate(&module)?;
    Ok(Window {
        candidates: code.candidates,
        module,
        before: code.before,
        after: code.after,
        optimize_ns: code.optimize_ns,
        steps: code.steps.len(),
        entry_index: index,
    })
}
