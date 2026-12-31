//! Keep small array selections and mutable shader records out of explicit
//! buffer layouts in Vulkan function storage. Other backends keep the input.
mod records;
#[cfg(test)]
mod tests;
use std::{borrow::Cow, collections::BTreeMap};
use wgpu::naga::{self as n, Expression as E, Handle, Span, Statement as S};

type Func = Handle<n::Function>;
type Expr = Handle<E>;
type Ty = Handle<n::Type>;
type Edits = BTreeMap<Expr, Vec<S>>;

pub(crate) fn source<'a>(
    d: &wgpu::Device,
    source: wgpu::ShaderSource<'a>,
) -> wgpu::ShaderSource<'a> {
    if d.adapter_info().backend != wgpu::Backend::Vulkan {
        return source;
    }
    let mut module = match &source {
        wgpu::ShaderSource::Wgsl(text) if text.contains("array") || text.contains("struct") => {
            let Ok(module) = n::front::wgsl::parse_str(text) else {
                return source;
            };
            module
        }
        wgpu::ShaderSource::Naga(module) => module.as_ref().clone(),
        _ => return source,
    };
    if lower(&mut module)
        .inspect_err(|error| tracing::debug!(%error, "Cannot lower shader-local values"))
        .unwrap_or(false)
    {
        wgpu::ShaderSource::Naga(Cow::Owned(module))
    } else {
        source
    }
}

fn lookup(table: Ty, index: Ty, item: Ty, count: u32) -> n::Function {
    let span = Span::UNDEFINED;
    let mut f = n::Function::default();
    for ty in [table, index] {
        f.arguments.push(n::FunctionArgument {
            name: None,
            binding: None,
            ty,
        });
    }
    f.result = Some(n::FunctionResult {
        ty: item,
        binding: None,
    });
    let base = f.expressions.append(E::FunctionArgument(0), span);
    let selector = f.expressions.append(E::FunctionArgument(1), span);
    let cases = (0..count)
        .map(|i| {
            let h = f
                .expressions
                .append(E::AccessIndex { base, index: i }, span);
            n::SwitchCase {
                // Match the bounded unsigned indexing of the Vulkan backend.
                value: if i + 1 == count {
                    n::SwitchValue::Default
                } else {
                    n::SwitchValue::U32(i)
                },
                body: n::Block::from_vec(vec![
                    S::Emit(n::Range::new_from_bounds(h, h)),
                    S::Return { value: Some(h) },
                ]),
                fall_through: false,
            }
        })
        .collect();
    f.body.push(S::Switch { selector, cases }, span);
    f
}

// A lookup stays exactly at the old expression's evaluation point. This
// matters for indices loaded inside loops and conditionally executed blocks.
struct Rewrite<'a> {
    edits: Edits,
    records: BTreeMap<Expr, &'a records::Place>,
    functions: &'a [Func],
    exprs: &'a mut n::Arena<E>,
}

impl Rewrite<'_> {
    fn block(&mut self, block: &mut n::Block) {
        let mut out = n::Block::with_capacity(block.len());
        for (mut statement, span) in std::mem::take(block).span_into_iter() {
            match &mut statement {
                S::Emit(range) if !self.edits.is_empty() => {
                    let mut run = None;
                    for h in range.clone() {
                        if let Some(operations) = self.edits.remove(&h) {
                            if let Some((first, last)) = run.take() {
                                out.push(S::Emit(n::Range::new_from_bounds(first, last)), span);
                            }
                            for op in operations {
                                out.push(op, span);
                            }
                        } else {
                            run.get_or_insert((h, h)).1 = h;
                        }
                    }
                    if let Some((first, last)) = run {
                        out.push(S::Emit(n::Range::new_from_bounds(first, last)), span);
                    }
                    continue;
                }
                S::Call { function, .. } => *function = self.functions[function.index()],
                S::Store { pointer, value } => {
                    if let Some(place) = self.records.get(pointer) {
                        place.store(self.exprs, *value, span, &mut out);
                        continue;
                    }
                }
                S::Block(b) => self.block(b),
                S::If { accept, reject, .. } => {
                    self.block(accept);
                    self.block(reject);
                }
                S::Loop {
                    body, continuing, ..
                } => {
                    self.block(body);
                    self.block(continuing);
                }
                S::Switch { cases, .. } => {
                    for case in cases {
                        self.block(&mut case.body);
                    }
                }
                _ => {}
            }
            out.push(statement, span);
        }
        *block = out;
    }
}

pub(crate) fn lower(m: &mut n::Module) -> Result<bool, String> {
    let validate = |m: &n::Module| {
        n::valid::Validator::new(
            n::valid::ValidationFlags::all(),
            n::valid::Capabilities::all(),
        )
        .validate(m)
        .map_err(|e| format!("{e:?}"))
    };
    let info = validate(m)?;
    let mut helpers = BTreeMap::new();
    let mut changed = false;
    let mut order = Vec::with_capacity(m.functions.len());
    let mut functions = n::Arena::new();
    let mut rewrite = |f: &mut n::Function,
                       types: &n::valid::FunctionInfo,
                       order: &[Func],
                       functions: &mut n::Arena<n::Function>| {
        let mut edits = Edits::new();
        for (h, expr) in f.expressions.iter() {
            let E::Access { base, index } = *expr else {
                continue;
            };
            // Only array values match below. A storage, uniform, or mutable
            // array pointer has its own addressing and stays untouched.
            if !matches!(
                *types[index].ty.inner_with(&m.types),
                n::TypeInner::Scalar(n::Scalar::U32)
            ) || !f.expressions[index].is_dynamic_index()
            {
                continue;
            }
            let Some(table) = types[base].ty.handle() else {
                continue;
            };
            let n::TypeInner::Array {
                base: item,
                size: n::ArraySize::Constant(count),
                ..
            } = m.types[table].inner
            else {
                continue;
            };
            if count.get() > 32
                || !matches!(
                    m.types[item].inner,
                    n::TypeInner::Scalar(_) | n::TypeInner::Vector { .. }
                )
            {
                continue;
            }
            let helper = *helpers.entry(table).or_insert_with(|| {
                let uint = m.types.insert(
                    n::Type {
                        name: None,
                        inner: n::TypeInner::Scalar(n::Scalar::U32),
                    },
                    Span::UNDEFINED,
                );
                functions.append(lookup(table, uint, item, count.get()), Span::UNDEFINED)
            });
            edits.insert(
                h,
                vec![S::Call {
                    function: helper,
                    arguments: vec![base, index],
                    result: Some(h),
                }],
            );
        }
        let mut prefix = n::Block::new();
        let locals = records::allocate(f, &m.types, &mut prefix);
        if helpers.is_empty() && locals.is_empty() {
            return;
        }
        changed |= !locals.is_empty() || !edits.is_empty();
        for (h, expr) in f.expressions.iter_mut() {
            if let E::CallResult(id) = expr {
                *id = order[id.index()];
            }
            if let Some(S::Call { function, .. }) = edits.get(&h).and_then(|e| e.first()) {
                *expr = E::CallResult(*function);
            }
        }
        let records = records::split(&locals, f, functions, &mut helpers, &mut edits);
        Rewrite {
            edits,
            records,
            functions: order,
            exprs: &mut f.expressions,
        }
        .block(&mut f.body);
        if !prefix.is_empty() {
            prefix.append(&mut f.body);
            f.body = prefix;
        }
    };
    for (id, mut f, span) in m.functions.drain() {
        rewrite(&mut f, &info[id], &order, &mut functions);
        order.push(functions.append(f, span));
    }
    for (i, ep) in m.entry_points.iter_mut().enumerate() {
        rewrite(
            &mut ep.function,
            info.get_entry_point(i),
            &order,
            &mut functions,
        );
    }
    m.functions = functions;
    if changed {
        validate(m)?;
    }
    Ok(changed)
}
