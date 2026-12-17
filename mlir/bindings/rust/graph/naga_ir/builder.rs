//! Construct typed Naga expressions. Explicit Emit statements give each
//! expression the scope in which it was evaluated, including branch bodies.
#[cfg(xrg_live)]
use naga::ScalarKind;
use naga::{
    BinaryOperator, Block, Expression as E, Function, Handle, Literal, MathFunction, Span,
    Statement as S,
};
use std::cell::RefCell;

pub(super) type Val = Handle<E>;

#[derive(Default)]
pub(super) struct Builder(RefCell<Function>);

impl Builder {
    #[cfg(xrg_live)]
    pub fn new(function: Function) -> Self {
        Self(RefCell::new(function))
    }
    pub fn finish(self) -> Function {
        self.0.into_inner()
    }
    pub fn push(&self, s: S) {
        self.0.borrow_mut().body.push(s, Span::UNDEFINED);
    }
    pub fn expr(&self, e: E) -> Val {
        let emit = !e.needs_pre_emit() && !matches!(e, E::CallResult(_));
        let mut f = self.0.borrow_mut();
        let start = f.expressions.len();
        let h = f.expressions.append(e, Span::UNDEFINED);
        if emit {
            let range = f.expressions.range_from(start);
            f.body.push(S::Emit(range), Span::UNDEFINED);
        }
        h
    }
    pub fn block(&self, emit: impl FnOnce()) -> Block {
        let outer = std::mem::take(&mut self.0.borrow_mut().body);
        emit();
        std::mem::replace(&mut self.0.borrow_mut().body, outer)
    }
    pub fn try_block(&self, emit: impl FnOnce() -> Result<(), String>) -> Result<Block, String> {
        let outer = std::mem::take(&mut self.0.borrow_mut().body);
        let result = emit();
        let body = std::mem::replace(&mut self.0.borrow_mut().body, outer);
        result.map(|_| body)
    }
    pub fn at(&self, base: Val, index: u32) -> Val {
        self.expr(E::AccessIndex { base, index })
    }
    pub fn f(&self, x: f32) -> Val {
        self.expr(E::Literal(Literal::F32(x)))
    }
    pub fn binary(&self, op: BinaryOperator, left: Val, right: Val) -> Val {
        self.expr(E::Binary { op, left, right })
    }
    pub fn math(&self, fun: MathFunction, arg: Val, arg1: Option<Val>, arg2: Option<Val>) -> Val {
        self.expr(E::Math {
            fun,
            arg,
            arg1,
            arg2,
            arg3: None,
        })
    }
    pub fn call(&self, function: Handle<Function>, arguments: Vec<Val>) -> Val {
        let value = self.expr(E::CallResult(function));
        self.push(S::Call {
            function,
            arguments,
            result: Some(value),
        });
        value
    }
    /// Keep individual SSA definitions available as local values in target
    /// writers, including single-use terms in long reduction chains.
    pub fn name(&self, value: Val, name: String) {
        self.0.borrow_mut().named_expressions.insert(value, name);
    }
    #[cfg(xrg_live)]
    pub fn ret(&self, value: Val) {
        self.push(S::Return { value: Some(value) })
    }
}

use naga::{Binding, BuiltIn, GlobalVariable, SwizzleComponent as Lane, Type, VectorSize};
impl Builder {
    pub fn arg(&self, ty: Handle<Type>, builtin: Option<BuiltIn>) -> Val {
        let i = self.0.borrow().arguments.len();
        self.0.borrow_mut().arguments.push(naga::FunctionArgument {
            name: None,
            ty,
            binding: builtin.map(Binding::BuiltIn),
        });
        self.expr(E::FunctionArgument(i as u32))
    }
    pub fn local(&self, ty: Handle<Type>) -> Val {
        let id = self.0.borrow_mut().local_variables.append(
            naga::LocalVariable {
                name: None,
                ty,
                init: None,
            },
            Span::UNDEFINED,
        );
        self.expr(E::LocalVariable(id))
    }
    #[cfg(xrg_live)]
    pub fn i(&self, x: i32) -> Val {
        self.expr(E::Literal(Literal::I32(x)))
    }
    pub fn u(&self, x: u32) -> Val {
        self.expr(E::Literal(Literal::U32(x)))
    }
    pub fn global(&self, v: Handle<GlobalVariable>) -> Val {
        self.expr(E::GlobalVariable(v))
    }
    pub fn compose(&self, ty: Handle<Type>, components: Vec<Val>) -> Val {
        self.expr(E::Compose { ty, components })
    }
    #[cfg(xrg_live)]
    pub fn splat(&self, size: VectorSize, value: Val) -> Val {
        self.expr(E::Splat { size, value })
    }
    pub fn swizzle(&self, size: VectorSize, vector: Val) -> Val {
        self.expr(E::Swizzle {
            size,
            vector,
            pattern: [Lane::X, Lane::Y, Lane::Z, Lane::W],
        })
    }
    #[cfg(xrg_live)]
    pub fn cast(&self, expr: Val, kind: ScalarKind) -> Val {
        self.expr(E::As {
            expr,
            kind,
            convert: Some(4),
        })
    }
    #[cfg(xrg_live)]
    pub fn bits(&self, expr: Val, kind: ScalarKind) -> Val {
        self.expr(E::As {
            expr,
            kind,
            convert: None,
        })
    }
    pub fn add(&self, a: Val, b: Val) -> Val {
        self.binary(BinaryOperator::Add, a, b)
    }
    pub fn sub(&self, a: Val, b: Val) -> Val {
        self.binary(BinaryOperator::Subtract, a, b)
    }
    pub fn mul(&self, a: Val, b: Val) -> Val {
        self.binary(BinaryOperator::Multiply, a, b)
    }
    pub fn all(&self, argument: Val) -> Val {
        self.expr(E::Relational {
            fun: naga::RelationalFunction::All,
            argument,
        })
    }
    pub fn when(&self, condition: Val, then: impl FnOnce()) {
        self.push(S::If {
            condition,
            accept: self.block(then),
            reject: Block::new(),
        })
    }
    pub fn store(&self, pointer: Val, value: Val) {
        self.push(S::Store { pointer, value });
    }
    pub fn index(&self, base: Val, index: Val) -> Val {
        self.expr(E::Access { base, index })
    }
    pub fn load(&self, pointer: Val) -> Val {
        self.expr(E::Load { pointer })
    }
    #[cfg(xrg_live)]
    pub fn size(&self, image: Val) -> Val {
        self.expr(E::ImageQuery {
            image,
            query: naga::ImageQuery::Size { level: None },
        })
    }
}

#[cfg(xrg_live)]
// Use one operand traversal for both importing and rebuilding. The original
// expression retains its type, vector width, swizzle, casts and math function.
pub(super) fn operands(e: &mut E, mut visit: impl FnMut(&mut Val)) -> Result<&'static str, String> {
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
        _ => return Err(format!("unsupported shader expression: {e:?}")),
    };
    Ok(kind)
}
