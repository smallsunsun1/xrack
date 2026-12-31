//! An author may supply one pure WGSL function. Validate the full module
//! with Naga and lower a finite, straight-line function to shared math.
//! All emitted identifiers and control flow belong to the engine.
use super::*;
use naga::valid::{Capabilities, ValidationFlags, Validator};
use naga::{Expression as E, Handle, ScalarKind, TypeInner};
type Id = Handle<E>;

fn lanes(ty: &TypeInner, boolean: bool) -> Result<u8, String> {
    let (scalar, size) = match ty {
        TypeInner::Scalar(s) => (s, 1),
        TypeInner::Vector { size, scalar } => (scalar, *size as u8),
        _ => return Err("Use f32 or a floating-point vector".into()),
    };
    check(
        (scalar.kind == ScalarKind::Float && scalar.width == 4)
            || (boolean && scalar.kind == ScalarKind::Bool),
        "Unsupported value type. Use f32, vec2f, vec3f or vec4f",
    )?;
    Ok(size)
}

impl Kernel {
    /// Inferred numeric pins use the x component for scalars. Short vector
    /// results are padded with zeros before reaching a particle attribute.
    pub fn from_wgsl(source: impl Into<String>) -> Result<Self, String> {
        let text = source.into();
        let def = compile(&text)?;
        Ok(Self {
            inputs: def.inputs,
            output: def.output,
            expression: KernelSource::Wgsl { wgsl: text },
        })
    }
}
fn math(fun: naga::MathFunction, n: u8) -> Result<Math, String> {
    use naga::MathFunction as F;
    Ok(match fun {
        F::Min => Math::Min,
        F::Max => Math::Max,
        F::Clamp => Math::Clamp,
        F::Abs => Math::Abs,
        F::Saturate => Math::Sat,
        F::Sin => Math::Sin,
        F::Cos => Math::Cos,
        F::Floor => Math::Floor,
        F::Fract => Math::Fract,
        F::Sqrt => Math::Sqrt,
        F::InverseSqrt => Math::InverseSqrt,
        F::Ceil => Math::Ceil,
        F::Round => Math::Round,
        F::Sign => Math::Sign,
        F::Step => Math::Step,
        F::SmoothStep => Math::Smooth,
        F::Mix => Math::Mix,
        F::Fma => Math::Fma,
        F::Pow => Math::Power,
        F::Dot if n >= 2 => Math::Inner(n),
        F::Cross => Math::Cross,
        F::Length if n >= 2 => Math::Magnitude(n),
        F::Normalize if n >= 2 => Math::Direction(n),
        F::Exp => Math::Exp,
        _ => return Err(format!("Unsupported WGSL math function {fun:?}")),
    })
}
fn binary(op: naga::BinaryOperator) -> Result<Math, String> {
    use naga::BinaryOperator as B;
    Ok(match op {
        B::Add => Math::Add,
        B::Subtract => Math::Sub,
        B::Multiply => Math::Mul,
        B::Divide => Math::Div,
        B::Equal => Math::Equal,
        B::NotEqual => Math::NotEqual,
        B::Less => Math::Less,
        B::LessEqual => Math::LessEqual,
        B::Greater => Math::Greater,
        B::GreaterEqual => Math::GreaterEqual,
        _ => return Err(format!("Unsupported WGSL operator {op:?}")),
    })
}
fn equation(e: &E, n: u8, size: impl Fn(Id) -> Result<u8, String>) -> Result<Equation, String> {
    let mut args = [0; 4];
    let op=match e{
    E::FunctionArgument(i)=>Math::Arg(*i as usize),
    E::Literal(naga::Literal::F32(v)) if finite(*v)=>Math::Number(*v),
    E::Literal(naga::Literal::Bool(v))=>Math::Number(f32::from(*v)),
    E::ZeroValue(_)=>Math::Number(0.),
    E::Compose{components,..}=>{
        let mut idx=[0;4];
        let mut dst=0;
        for &v in components{
            for lane in 0..size(v)?{
                check(dst<4,"Only vector constructors are supported")?;
                args[dst]=v.index();idx[dst]=lane;dst+=1;
            }
        }
        check(dst==usize::from(n),"Invalid vector constructor")?;
        Math::Pack(idx)
    }
    E::AccessIndex{base,index}if *index<4=>{
        args[0]=base.index();
        Math::Swizzle([*index as u8;4])
    }
    E::Splat{value,..}=>{args[0]=value.index();Math::Swizzle([0;4])}
    E::Swizzle{vector,pattern,..}=>{args[0]=vector.index();Math::Swizzle(pattern.map(|i|i as u8))}
    E::Unary{op:naga::UnaryOperator::Negate,expr}=>{args[0]=expr.index();Math::Neg}
    E::Binary{op,left,right}=>{
        args[0]=left.index();args[1]=right.index();
        binary(*op)?
    }
    E::Math{fun,arg,arg1,arg2,arg3}=>{
        args[0]=arg.index();
        for (i,value)in [arg1,arg2,arg3].into_iter().enumerate(){
            if let Some(id)=value{args[i+1]=id.index();}
        }
        math(*fun,size(*arg)?)?
    }
    E::Select{condition,accept,reject}=>{
        args=[condition.index(),accept.index(),reject.index(),0];
        Math::Select
    }
    _=>return Err("Unsupported WGSL expression. Use pure arithmetic, swizzles, select and vector constructors".into())
 };
    Ok(Equation { op, args, lanes: n })
}
pub(super) fn compile(text: &str) -> Result<Formula, String> {
    check(
        !text.is_empty() && text.len() <= 8192,
        "WGSL function must fit in 8192 bytes",
    )?;
    let module = naga::front::wgsl::parse_str(text).map_err(|e| e.emit_to_string(text))?;
    check(
        module.functions.len() == 1
            && module.entry_points.is_empty()
            && module.global_variables.is_empty()
            && module.overrides.is_empty()
            && module.constants.is_empty(),
        "Supply one pure function without entry points, global bindings or module constants",
    )?;
    let (id, f) = module
        .functions
        .iter()
        .next()
        .ok_or("Expected one WGSL function")?;
    check(
        f.arguments.len() <= MAX_ARGUMENTS
            && f.expressions.len() < MAX_EQUATIONS
            && f.local_variables.is_empty(),
        "Use immutable let bindings, at most 16 arguments and at most 191 expressions",
    )?;
    let validation = Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .map_err(|e| e.emit_to_string(text))?;
    let info = &validation[id];
    let width = |h: Id| lanes(info[h].ty.inner_with(&module.types), true);
    let pin = |t: Handle<naga::Type>| -> Result<FieldType, String> {
        Ok(if lanes(&module.types[t].inner, false)? == 1 {
            FieldType::Scalar
        } else {
            FieldType::Vector
        })
    };
    let inputs = f
        .arguments
        .iter()
        .map(|arg| pin(arg.ty))
        .collect::<Result<Vec<_>, _>>()?;
    let output = pin(f
        .result
        .as_ref()
        .ok_or("A WGSL node must return a value")?
        .ty)?;
    let mut result = None;
    for stmt in f.body.iter() {
        match stmt{
            naga::Statement::Emit(_)=>{},
            naga::Statement::Return{value:Some(v)} if result.is_none()=>result=Some(*v),
            _=>return Err("Use straight-line WGSL with one return. Branches, loops, function calls and writes are unsupported".into()),
        }
    }
    let result = result.ok_or("A WGSL node must return a value")?;
    let mut ops = Vec::new();
    for (h, value) in f.expressions.iter() {
        let step = width(h)
            .and_then(|n| equation(value, n, width))
            .map_err(|message| {
                let at = f.expressions.get_span(h).location(text);
                format!("WGSL {}:{}: {message}", at.line_number, at.line_position)
            })?;
        ops.push(step);
    }
    ops.push(Equation {
        op: Math::Swizzle([0, 1, 2, 3]),
        args: [result.index(), 0, 0, 0],
        lanes: width(result)?,
    });
    Ok(Formula {
        inputs,
        output,
        ops,
    })
}
