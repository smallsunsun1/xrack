//! Conservative proof for UV + signed integer texel offsets. Parameters
//! are part of the specialized key. Reject any unproved or fractional tap.
use super::*;
use naga::{Literal, SwizzleComponent as Lane, UnaryOperator};

#[derive(Clone, Copy)]
enum Term {
    Uv,
    Size,
    Parameters,
    Scalar(f32),
    Pixels([f32; 2]),
    Offset([f32; 2]),
}
fn term(f: &Function, values: &[Option<Term>], h: Val) -> Option<Term> {
    use Term::*;
    let get = |v: Val| values[v.index()];
    let scalar = |v| match get(v)? {
        Scalar(x) => Some(x),
        _ => None,
    };
    Some(match f.expressions[h] {
        E::FunctionArgument(0) => Uv,
        E::Literal(Literal::F32(x)) => Scalar(x),
        E::Compose { ref components, .. } if components.len() == 2 => {
            Pixels([scalar(components[0])?, scalar(components[1])?])
        }
        E::Splat { size: Bi, value } => Pixels([scalar(value)?; 2]),
        E::Unary {
            op: UnaryOperator::Negate,
            expr,
        } => match get(expr)? {
            Scalar(v) => Scalar(-v),
            Pixels(v) => Pixels(v.map(|x| -x)),
            Offset(v) => Offset(v.map(|x| -x)),
            _ => return None,
        },
        E::Binary { op, left, right } => match (op, get(left)?, get(right)?) {
            (Bin::Divide, Pixels(v), Size) => Offset(v),
            (Bin::Multiply, Scalar(k), Offset(v)) | (Bin::Multiply, Offset(v), Scalar(k)) => {
                Offset(v.map(|x| x * k))
            }
            (Bin::Multiply, Scalar(k), Pixels(v)) | (Bin::Multiply, Pixels(v), Scalar(k)) => {
                Pixels(v.map(|x| x * k))
            }
            _ => return None,
        },
        _ => return None,
    })
}

pub(super) struct Samples {
    pub offsets: Vec<[i32; 2]>,
    pub taps: Vec<Option<usize>>,
}
impl Samples {
    pub fn analyze(m: &Module, f: &Function, params: [f32; 2]) -> Result<Self, String> {
        let mut values = vec![None; f.expressions.len()];
        let mut taps = vec![None; values.len()];
        let mut offsets = vec![[0, 0]];
        let mut nested = vec![&f.body];
        while let Some(block) = nested.pop() {
            for stmt in block.iter() {
                match stmt {
                    S::Block(inner) => nested.push(inner),
                    S::If { accept, reject, .. } => {
                        nested.push(accept);
                        nested.push(reject);
                    }
                    S::Call {
                        function,
                        result: Some(id),
                        ..
                    } => {
                        values[id.index()] = match m.functions[*function].name.as_deref() {
                            Some("scene_input_size" | "scene_size") => Some(Term::Size),
                            Some("scene_effect_parameters") => Some(Term::Parameters),
                            _ => None,
                        };
                    }
                    _ => {}
                }
            }
        }
        for (h, e) in f.expressions.iter() {
            if matches!(e, E::CallResult(_)) {
                continue;
            }
            values[h.index()] = match *e {
                E::Swizzle {
                    vector,
                    size: Bi,
                    pattern: [Lane::X, Lane::Y, ..],
                } if matches!(values[vector.index()], Some(Term::Parameters)) => {
                    Some(Term::Pixels(params))
                }
                _ => term(f, &values, h),
            };
        }
        // Resolve actual call operands independently of WGSL variable names.
        nested.push(&f.body);
        while let Some(block) = nested.pop() {
            for stmt in block.iter() {
                match stmt {
                    S::Block(inner) => nested.push(inner),
                    S::If { accept, reject, .. } => {
                        nested.push(accept);
                        nested.push(reject);
                    }
                    S::Call {
                        function,
                        arguments,
                        result: Some(id),
                    } if m.functions[*function].name.as_deref() == Some("scene_color") => {
                        let [coord] = arguments[..] else {
                            return Err("invalid scene_color signature".into());
                        };
                        let uv = |v: Val| matches!(values[v.index()], Some(Term::Uv));
                        let offset = match f.expressions[coord] {
                            E::FunctionArgument(0) => [0., 0.],
                            E::Binary {
                                op: op @ (Bin::Add | Bin::Subtract),
                                left,
                                right,
                            } if uv(left) => {
                                let Some(Term::Offset(v)) = values[right.index()] else {
                                    return Err(
                                        "expected a texel offset divided by scene size".into()
                                    );
                                };
                                if op == Bin::Subtract {
                                    v.map(|x| -x)
                                } else {
                                    v
                                }
                            }
                            _ => return Err("unproven neighborhood coordinates".into()),
                        };
                        if offset
                            .iter()
                            .any(|v| !v.is_finite() || v.abs() > 8. || v.fract() != 0.)
                        {
                            return Err("fractional or oversized neighborhood".into());
                        }
                        let pair = offset.map(|v| v as i32);
                        let slot = offsets.iter().position(|&o| o == pair).unwrap_or_else(|| {
                            offsets.push(pair);
                            offsets.len() - 1
                        });
                        if offsets.len() > 25 {
                            return Err("too many effect taps".into());
                        }
                        taps[id.index()] = Some(slot);
                    }
                    _ => {}
                }
            }
        }
        Ok(Self { offsets, taps })
    }
}

// Inlining is confined to pure, single-block leaf functions. Remap every
// type and operand to the destination module before emitting expressions.
impl Import<'_> {
    pub fn inline_leaf(&mut self, b: &Builder, callee: FnId, args: &[Val]) -> Result<Val, String> {
        let f = &self.src.functions[callee];
        if !f.local_variables.is_empty()
            || f.expressions.len() > 128
            || args.len() != f.arguments.len()
            || !matches!(f.body.last(), Some(S::Return { value: Some(_) }))
            || !f.body[..f.body.len() - 1]
                .iter()
                .all(|s| matches!(s, S::Emit(_)))
        {
            return Err("unsupported helper control flow".into());
        }
        self.inline_budget = self
            .inline_budget
            .checked_sub(f.expressions.len())
            .ok_or("inline expression budget exceeded")?;
        let mut map = Vec::new();
        for (_, e) in f.expressions.iter() {
            let mut expr = e.clone();
            let v = match expr {
                E::FunctionArgument(i) => *args.get(i as usize).ok_or("bad helper argument")?,
                E::Literal(_) => b.expr(expr),
                E::ZeroValue(t) => b.expr(E::ZeroValue(self.map_type(t)?)),
                _ => {
                    if let E::Compose { ty, .. } = &mut expr {
                        *ty = self.map_type(*ty)?;
                    }
                    let mut bad = false;
                    operands(&mut expr, |h| {
                        if let Some(v) = map.get(h.index()) {
                            *h = *v;
                        } else {
                            bad = true;
                        }
                    })?;
                    if bad {
                        return Err("helper depends on unknown operand".into());
                    }
                    self.pure(b, expr)
                }
            };
            map.push(v);
        }
        let Some(S::Return { value: Some(v) }) = f.body.last() else {
            return Err("missing helper result".into());
        };
        map.get(v.index())
            .copied()
            .ok_or_else(|| "invalid helper return".into())
    }
}
