//! Split mutable function-local records into primitive fields, preserving
//! the original structure everywhere it crosses a function or buffer boundary.
use super::{Expr, Func, Ty};
use std::collections::BTreeMap;
use wgpu::naga::{self as n, Expression as E, Handle, Span, Statement as S};

type Local = Handle<n::LocalVariable>;
type Types = n::UniqueArena<n::Type>;
type Values = n::Arena<E>;

pub(super) struct Place {
    ty: Ty,
    local: Local,
    pointer: Expr,
    fields: Vec<Place>,
}

// Bound the amount of extra code a deeply nested authored type can produce.
// Local arrays with mutable indices and non-value types stay untouched.
fn supported(types: &Types, ty: Ty, budget: &mut u32) -> bool {
    if *budget == 0 {
        return false;
    }
    *budget -= 1;
    match &types[ty].inner {
        n::TypeInner::Scalar(_) | n::TypeInner::Vector { .. } | n::TypeInner::Matrix { .. } => true,
        n::TypeInner::Struct { members, .. } => {
            !members.is_empty() && members.iter().all(|m| supported(types, m.ty, budget))
        }
        _ => false,
    }
}

impl Place {
    fn new(
        f: &mut n::Function,
        types: &Types,
        ty: Ty,
        first: &mut Option<Local>,
        span: Span,
    ) -> Self {
        if let n::TypeInner::Struct { members, .. } = &types[ty].inner {
            let fields: Vec<_> = members
                .iter()
                .map(|m| Self::new(f, types, m.ty, first, span))
                .collect();
            return Self {
                ty,
                local: fields[0].local,
                pointer: fields[0].pointer,
                fields,
            };
        }
        // Reuse the old slot for the first field so no unused record variable remains.
        let local = if let Some(id) = first.take() {
            f.local_variables[id].ty = ty;
            id
        } else {
            f.local_variables.append(
                n::LocalVariable {
                    name: None,
                    ty,
                    init: None,
                },
                span,
            )
        };
        let pointer = f.expressions.append(E::LocalVariable(local), span);
        Self {
            ty,
            local,
            pointer,
            fields: Vec::new(),
        }
    }

    fn initialize(&self, f: &mut n::Function, value: Expr, prefix: &mut n::Block) {
        if self.fields.is_empty() {
            f.local_variables[self.local].init = Some(value);
            return;
        }
        match f.expressions[value].clone() {
            E::ZeroValue(_) => {}
            E::Compose { components, .. } => {
                for (field, component) in self.fields.iter().zip(components) {
                    field.initialize(f, component, prefix);
                }
            }
            // An aggregate constant belongs to the module. Extract its
            // members once on entry without changing the constant itself.
            _ => {
                let span = f.expressions.get_span(value);
                self.store(&mut f.expressions, value, span, prefix);
            }
        }
    }

    fn read(&self, exprs: &mut Values, span: Span) -> Expr {
        let value = if self.fields.is_empty() {
            E::Load {
                pointer: self.pointer,
            }
        } else {
            E::Compose {
                ty: self.ty,
                components: self.fields.iter().map(|m| m.read(exprs, span)).collect(),
            }
        };
        exprs.append(value, span)
    }

    fn assign(&self, exprs: &mut Values, value: Expr, span: Span, out: &mut Vec<S>) {
        if self.fields.is_empty() {
            out.push(S::Store {
                pointer: self.pointer,
                value,
            });
        } else if let E::Compose { components, .. } = &exprs[value] {
            // A constructor's children are already in scope. Extracting
            // them a second time lets override folding re-emit those IDs.
            for (field, member) in self.fields.iter().zip(components.clone()) {
                field.assign(exprs, member, span, out);
            }
        } else {
            for (i, field) in self.fields.iter().enumerate() {
                let member = exprs.append(
                    E::AccessIndex {
                        base: value,
                        index: i as u32,
                    },
                    span,
                );
                field.assign(exprs, member, span, out);
            }
        }
    }

    pub(super) fn store(&self, exprs: &mut Values, value: Expr, span: Span, out: &mut n::Block) {
        let start = exprs.len();
        let mut stores = Vec::new();
        self.assign(exprs, value, span, &mut stores);
        // Evaluate every incoming field before writing any part of the destination.
        if exprs.len() > start {
            out.push(S::Emit(exprs.range_from(start)), span);
        }
        for store in stores {
            out.push(store, span);
        }
    }

    // A CallResult keeps the old load's handle. The field reads execute at
    // that exact point, even inside a loop or a short-circuit branch.
    fn constructor(&self) -> n::Function {
        let mut f = n::Function::default();
        let span = Span::UNDEFINED;
        let mut components = Vec::new();
        for (i, field) in self.fields.iter().enumerate() {
            f.arguments.push(n::FunctionArgument {
                name: None,
                binding: None,
                ty: field.ty,
            });
            components.push(f.expressions.append(E::FunctionArgument(i as u32), span));
        }
        f.result = Some(n::FunctionResult {
            ty: self.ty,
            binding: None,
        });
        let result = f.expressions.append(
            E::Compose {
                ty: self.ty,
                components,
            },
            span,
        );
        f.body
            .push(S::Emit(n::Range::new_from_bounds(result, result)), span);
        f.body.push(
            S::Return {
                value: Some(result),
            },
            span,
        );
        f
    }
}

pub(super) fn allocate(
    f: &mut n::Function,
    types: &Types,
    prefix: &mut n::Block,
) -> BTreeMap<Local, Place> {
    let locals = f
        .local_variables
        .iter()
        .filter(|(_, v)| {
            matches!(types[v.ty].inner, n::TypeInner::Struct { .. })
                && supported(types, v.ty, &mut 64)
        })
        .map(|(id, v)| (id, v.ty, f.local_variables.get_span(id)))
        .collect::<Vec<_>>();
    locals
        .into_iter()
        .map(|(id, ty, span)| {
            let init = f.local_variables[id].init.take();
            let place = Place::new(f, types, ty, &mut Some(id), span);
            if let Some(value) = init {
                place.initialize(f, value, prefix);
            }
            (id, place)
        })
        .collect()
}

pub(super) fn split<'a>(
    locals: &'a BTreeMap<Local, Place>,
    f: &mut n::Function,
    functions: &mut n::Arena<n::Function>,
    helpers: &mut BTreeMap<Ty, Func>,
    edits: &mut BTreeMap<Expr, Vec<S>>,
) -> BTreeMap<Expr, &'a Place> {
    let mut pointers: BTreeMap<Expr, &Place> = BTreeMap::new();
    let mut loads = Vec::new();
    if locals.is_empty() {
        return pointers;
    }
    for (id, e) in f.expressions.iter_mut() {
        match *e {
            E::LocalVariable(local) => {
                if let Some(place) = locals.get(&local) {
                    pointers.insert(id, place);
                }
            }
            E::AccessIndex { base, index } => {
                if let Some(parent) = pointers.get(&base) {
                    let field = &parent.fields[index as usize];
                    *e = E::LocalVariable(field.local);
                    edits.insert(id, Vec::new());
                    if !field.fields.is_empty() {
                        pointers.insert(id, field);
                    }
                }
            }
            E::Load { pointer } => {
                if let Some(&place) = pointers.get(&pointer) {
                    loads.push((id, place));
                }
            }
            _ => {}
        }
    }
    for (id, place) in loads {
        let exprs = &mut f.expressions;
        let span = exprs.get_span(id);
        let function = *helpers
            .entry(place.ty)
            .or_insert_with(|| functions.append(place.constructor(), Span::UNDEFINED));
        let start = exprs.len();
        let arguments = place
            .fields
            .iter()
            .map(|field| field.read(exprs, span))
            .collect();
        exprs[id] = E::CallResult(function);
        edits.insert(
            id,
            vec![
                S::Emit(exprs.range_from(start)),
                S::Call {
                    function,
                    arguments,
                    result: Some(id),
                },
            ],
        );
    }
    pointers
}
