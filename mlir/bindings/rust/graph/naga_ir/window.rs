//! Specialize a pair of signed, inclusive WGSL window loops. Match the
//! structured Naga IR, never source text. The original loops remain available
//! if the dynamic radius differs from the hint.
use super::{Bin, Builder, E, Math, Module, Scalar, TypeInner, Val, ffi, lower, ty, validate};
use crate::{schedule_ops::Step, xrs_ops};
use naga::{Block, Function, Handle, Literal, LocalVariable, Statement as S, UnaryOperator};
use xrack_mlir::builder::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowPass {
    Fixed,
    Unroll,
}

pub struct Window {
    pub module: Module,
    pub before: String,
    pub after: String,
    pub optimize_ns: u64,
    pub steps: usize,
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

// Use one operand traversal for both importing and rebuilding. The original
// expression retains its type, vector width, swizzle, casts and math function.
fn operands(e: &mut E, mut visit: impl FnMut(&mut Val)) -> Result<&'static str, String> {
    let kind = match e {
        E::Compose { components, .. } => {
            for v in components {
                visit(v);
            }
            "compose"
        }
        E::Access { base, index } => {
            visit(base);
            visit(index);
            "access"
        }
        E::AccessIndex { base, .. } => {
            visit(base);
            "component"
        }
        E::Splat { value, .. } => {
            visit(value);
            "splat"
        }
        E::Swizzle { vector, .. } => {
            visit(vector);
            "swizzle"
        }
        E::Unary { expr, .. } => {
            visit(expr);
            "unary"
        }
        E::As { expr, .. } => {
            visit(expr);
            "cast"
        }
        E::Binary { left, right, .. } => {
            visit(left);
            visit(right);
            "binary"
        }
        E::Select {
            condition,
            accept,
            reject,
        } => {
            visit(condition);
            visit(accept);
            visit(reject);
            "select"
        }
        E::Relational { argument, .. } => {
            visit(argument);
            "relational"
        }
        E::Math {
            arg,
            arg1,
            arg2,
            arg3,
            ..
        } => {
            visit(arg);
            for v in [arg1, arg2, arg3].into_iter().flatten() {
                visit(v);
            }
            "math"
        }
        _ => return Err(format!("unsupported window expression: {e:?}")),
    };
    Ok(kind)
}

struct Import<'a, 'ir> {
    b: xrs_ops::Builder<'a, 'ir>,
    f: &'a Function,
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
        let input = self.b.capture(h.index() as u32)?;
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
        let kind = operands(&mut e, |v| args.push(*v))?;
        if args.len() > 8 {
            return Err("oversized window operation".into());
        }
        let values = args
            .into_iter()
            .map(|arg| self.value(arg))
            .collect::<Result<Vec<_>, _>>()?;
        self.b.eval(&values, h.index() as u32, kind)
    }
    fn block(&mut self, body: &[S], depth: u32) -> Result<(), String> {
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
                    if matches!(&accept[..], [S::Continue]) && reject.is_empty() && depth == 0 {
                        // Predicate the remaining operations. The only Continue
                        // we move is a top-level early exit from the inner loop.
                        self.b.otherwise()?;
                        self.block(&body[n + 1..], 0)?;
                        self.b.end_if()?;
                        return Ok(());
                    }
                    self.block(accept, depth + 1)?;
                    self.b.otherwise()?;
                    self.block(reject, depth + 1)?;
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
    validate(original)?;
    let index = original
        .entry_points
        .iter()
        .position(|e| e.name == entry && e.stage == naga::ShaderStage::Compute)
        .ok_or("missing compute entry")?;
    let f = &original.entry_points[index].function;
    if f.expressions.len() > 65536 {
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
        WindowPass::Unroll => ffi::XRS_UNROLL_WINDOW,
    };
    let code = lower(pipeline, dump, |root| {
        let b = xrs_ops::Builder(root);
        b.window(radius)?;
        Import {
            b,
            f,
            axes: [x.var, y.var],
            ids: vec![None; f.expressions.len()],
        }
        .block(x.body, 0)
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
    let condition = b.binary(Bin::Equal, y.bound, b.i(radius as i32));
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
        module,
        before: code.before,
        after: code.after,
        optimize_ns: code.optimize_ns,
        steps: code.steps.len(),
    })
}
