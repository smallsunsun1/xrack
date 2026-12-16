//! WGSL is an input language here. Keep the caller, resources and unselected
//! functions in Naga, importing only explicitly selected scalar SSA bodies.
use super::{Bin, E, Functions, Math, Module, Scalar, TypeInner, ffi, helper, lower, validate};
use crate::xrs_ops::Builder;
use naga::{Literal, Statement as S, UnaryOperator};

pub fn parse_wgsl(source: &str) -> Result<Module, String> {
    let module = naga::front::wgsl::parse_str(source).map_err(|e| e.emit_to_string(source))?;
    validate(&module)?;
    Ok(module)
}

/// Compile a named subset of a validated WGSL module. Link the result with
/// Functions::link. An unsupported statement fails the entire selection.
pub fn compile_wgsl(module: &Module, names: &[&str], dump: bool) -> Result<Functions, String> {
    if names.is_empty() || names.len() > 256 {
        return Err("select between 1 and 256 scalar functions".into());
    }
    let info = validate(module)?;
    let mut signatures = Vec::with_capacity(names.len());
    let code = lower(ffi::XRS_FUNCTIONS, dump, |root| {
        for (idx, &name) in names.iter().enumerate() {
            if names[..idx].contains(&name) {
                return Err(format!("duplicate function {name}"));
            }
            let id = helper(module, name)?;
            let fun = &module.functions[id];
            let scalar = |ty| matches!(module.types[ty].inner, TypeInner::Scalar(Scalar::F32));
            if fun.arguments.len() > 32
                || !fun.arguments.iter().all(|a| scalar(a.ty))
                || !fun.result.as_ref().is_some_and(|r| scalar(r.ty))
            {
                return Err(format!(
                    "{name}: expected up to 32 f32 arguments and an f32 result"
                ));
            }
            let Some((
                S::Return {
                    value: Some(result),
                },
                body,
            )) = fun.body.split_last()
            else {
                return Err(format!("{name}: expected a final return"));
            };
            if !fun.local_variables.is_empty() || !body.iter().all(|s| matches!(s, S::Emit(_))) {
                return Err(format!(
                    "{name}: control flow, calls and mutable state must stay in WGSL"
                ));
            }
            let arity = fun.arguments.len() as u32;
            signatures.push((name.to_owned(), arity));
            root.nested("xrs.function", name, |block| {
                let b = Builder(block);
                b.signature(arity)?;
                let mut values = Vec::with_capacity(fun.expressions.len());
                for (handle, expr) in fun.expressions.iter() {
                    if !matches!(
                        info[id][handle].ty.inner_with(&module.types),
                        TypeInner::Scalar(Scalar::F32)
                    ) {
                        return Err(format!("{name}: non-f32 intermediate {handle:?}"));
                    }
                    let val = |h: naga::Handle<E>| {
                        values.get(h.index()).copied().ok_or("unknown WGSL value")
                    };
                    let number = |x: f32| {
                        if !x.is_finite() {
                            return Err(format!("{name}: non-finite literal"));
                        }
                        b.float_bits(x.to_bits())
                    };
                    let value = match *expr {
                        E::FunctionArgument(i) => b.parameter(i)?,
                        E::Literal(Literal::F32(x)) => number(x)?,
                        E::Constant(h) => match module.global_expressions[module.constants[h].init]
                        {
                            E::Literal(Literal::F32(x)) => number(x)?,
                            _ => return Err(format!("{name}: unsupported constant")),
                        },
                        E::ZeroValue(_) => number(0.)?,
                        E::Unary {
                            op: UnaryOperator::Negate,
                            expr,
                        } => b.fneg(val(expr)?)?,
                        E::Binary { op, left, right } => {
                            let (a, r) = (val(left)?, val(right)?);
                            match op {
                                Bin::Add => b.fadd(a, r)?,
                                Bin::Subtract => b.fsub(a, r)?,
                                Bin::Multiply => b.fmul(a, r)?,
                                Bin::Divide => b.fdiv(a, r)?,
                                _ => {
                                    return Err(format!(
                                        "{name}: unsupported binary operator {op:?}"
                                    ));
                                }
                            }
                        }
                        E::Math {
                            fun,
                            arg,
                            arg1,
                            arg2: None,
                            arg3: None,
                        } => {
                            let a = val(arg)?;
                            let r = || val(arg1.ok_or("missing second operand")?);
                            match fun {
                                Math::Abs => b.fabs(a)?,
                                Math::Sqrt => b.fsqrt(a)?,
                                Math::Min => b.fmin(a, r()?)?,
                                Math::Max => b.fmax(a, r()?)?,
                                Math::Pow => b.fpow(a, r()?)?,
                                _ => return Err(format!("{name}: unsupported builtin {fun:?}")),
                            }
                        }
                        _ => return Err(format!("{name}: unsupported WGSL expression {expr:?}")),
                    };
                    values.push(value);
                }
                b.surface(*values.get(result.index()).ok_or("missing scalar result")?)
            })?;
        }
        Ok(())
    })?;
    Ok(Functions { code, signatures })
}

pub(in crate::graph) fn validate_grade(module: &Module) -> Result<(), String> {
    let id = helper(module, "xrs_grade")?;
    let f = &module.functions[id];
    let rgba = |ty| {
        matches!(
            module.types[ty].inner,
            TypeInner::Vector {
                size: naga::VectorSize::Quad,
                scalar: Scalar::F32
            }
        )
    };
    if f.arguments.len() != 1
        || !rgba(f.arguments[0].ty)
        || !f.result.as_ref().is_some_and(|r| rgba(r.ty))
    {
        return Err("expected fn xrs_grade(color: vec4f) -> vec4f".into());
    }
    let info = validate(module)?;
    let usage = &info[id];
    if usage.may_kill
        || usage.global_uses.iter().any(|u| !u.is_empty())
        || !usage.available_stages.contains(
            naga::valid::ShaderStages::VERTEX
                | naga::valid::ShaderStages::FRAGMENT
                | naga::valid::ShaderStages::COMPUTE,
        )
    {
        return Err("xrs_grade must be a resource-free pointwise function".into());
    }
    Ok(())
}

/// Parse the two authored files as a single WGSL library. Validate the user's
/// file independently so it cannot refer to the renderer's internal bindings.
/// Only selected scalar helpers go through MLIR, the RGBA hook stays in Naga.
pub fn grade_library(
    host: &str,
    grade: &str,
    names: &[&str],
    dump: bool,
) -> Result<(Module, Option<Functions>), String> {
    let functions = {
        let input = parse_wgsl(grade)?;
        // Do not enable extensions (e.g. f16) that the host device may not
        // have requested. The grade interface uses portable core WGSL.
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&input)
        .map_err(|error| format!("unsupported grade capability: {error:?}"))?;
        if !input.entry_points.is_empty()
            || !input.global_variables.is_empty()
            || !input.overrides.is_empty()
        {
            return Err("the grade library cannot add entry points, globals or overrides".into());
        }
        validate_grade(&input)?;
        if names.is_empty() {
            None
        } else {
            Some(compile_wgsl(&input, names, dump)?)
        }
    };
    let mut library = parse_wgsl(&[host, grade].join("\n"))?;
    if let Some(ref p) = functions {
        library = p.link(library)?;
    }
    validate_grade(&library)?;
    Ok((library, functions))
}

/// Naga sanitizes identifiers ending in digits. Consumers should use the
/// emitted entry names when creating pipelines from the exported source.
#[cfg(xrs_wgsl)]
pub struct Wgsl {
    pub source: String,
    pub entries: Vec<(String, String)>,
}

/// Offline export only. Reparse and validate the generated module, then check
/// stages, group sizes and the resource usage of every entry.
#[cfg(xrs_wgsl)]
pub fn write_wgsl(module: &Module) -> Result<Wgsl, String> {
    use naga::back::wgsl::{WriterFlags, write_string};
    let info = validate(module)?;
    let source =
        write_string(module, &info, WriterFlags::EXPLICIT_TYPES).map_err(|e| e.to_string())?;
    let parsed = naga::front::wgsl::parse_str(&source).map_err(|e| e.emit_to_string(&source))?;
    let after = validate(&parsed)?;
    if module.entry_points.len() != parsed.entry_points.len() {
        return Err("WGSL export changed the entry count".into());
    }
    fn resources(m: &Module, f: &naga::valid::FunctionInfo) -> Vec<(u32, u32, u8)> {
        let mut uses: Vec<_> = m
            .global_variables
            .iter()
            .filter_map(|(id, var)| {
                let b = var.binding.as_ref()?;
                (!f[id].is_empty()).then_some((b.group, b.binding, f[id].bits()))
            })
            .collect();
        uses.sort_unstable();
        uses
    }
    let mut entries = Vec::new();
    for (i, (a, b)) in module
        .entry_points
        .iter()
        .zip(&parsed.entry_points)
        .enumerate()
    {
        if a.stage != b.stage
            || a.workgroup_size != b.workgroup_size
            || resources(module, info.get_entry_point(i))
                != resources(&parsed, after.get_entry_point(i))
        {
            return Err(format!("WGSL export changed the interface of {}", a.name));
        }
        entries.push((a.name.clone(), b.name.clone()));
    }
    Ok(Wgsl { source, entries })
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: &str = r#"
        const cap:f32 = 1.;
        fn curve(x:f32, unused:f32)->f32 {
            let v = abs(-x);
            return min(cap, pow(v*v + v*v, 0.5));
        }
        fn manual(x:f32)->f32 {
            if x < 0.0 {return x;}
            return curve(x, x);
        }
        @compute @workgroup_size(1) fn run() { _ = manual(2.0); }
    "#;
    #[test]
    fn imported_f32_dag_reuses_values_and_preserves_authored_caller() {
        let m = parse_wgsl(SOURCE).unwrap();
        let p = compile_wgsl(&m, &["curve"], true).unwrap();
        assert_eq!(p.before().matches("xrs.fmul").count(), 2);
        assert_eq!(p.after().matches("arith.mulf").count(), 1);
        assert!(p.after().contains("math.powf"));
        let linked = p.link(m).unwrap();
        assert_eq!(linked.entry_points[0].name, "run");
        assert_eq!(
            linked.functions[helper(&linked, "curve").unwrap()]
                .arguments
                .len(),
            2
        );
        assert!(matches!(
            linked.functions[helper(&linked, "manual").unwrap()].body[1],
            S::If { .. }
        ));
        #[cfg(xrs_wgsl)]
        assert!(write_wgsl(&linked).unwrap().source.contains("fn manual("));
    }
    #[test]
    fn explicit_import_rejects_invalid_or_lossy_selection() {
        let m = parse_wgsl(SOURCE).unwrap();
        for names in [&[][..], &["manual"], &["absent"], &["curve", "curve"]] {
            assert!(compile_wgsl(&m, names, false).is_err());
        }
        for body in [
            "fn a(x:i32)->i32{return x;}",
            "fn a(x:f32)->f32{return sin(x);}",
            "fn a(x:f32)->f32{var y=x; y+=x; return y;}",
        ] {
            assert!(compile_wgsl(&parse_wgsl(body).unwrap(), &["a"], false).is_err());
        }
        assert!(parse_wgsl("fn invalid {").is_err());
    }
}
