//! Resolve one source expression. Keep lookup precedence and source spans
//! explicit here, and delegate operand validation to the owning family.
use super::*;

mod assets;
mod calls;
mod geometry;
mod records;
mod references;

pub(super) fn expression(e: &ast::Expr, scope: &Scope<'_>, owner: &str) -> Result<ir::Expr> {
    let span = e.span;
    Ok(match &e.kind {
        ExprKind::Literal { value, ty } => assets::literal(value, ty, span)?,
        ExprKind::Translation { id, arguments } => {
            records::translation(id, arguments, scope, owner, span)?
        }
        ExprKind::Markdown(markdown) => assets::markdown(markdown, span)?,
        ExprKind::TextFile(path) => assets::text_file(path, span)?,
        ExprKind::ParticleShapeUrl(path) => assets::particle_shape(path, span)?,
        ExprKind::InstanceTableUrl(path) => assets::instance_table(path, span)?,
        ExprKind::ShaderUrl(path)
        | ExprKind::MaterialShaderUrl(path)
        | ExprKind::SkyShaderUrl(path) => assets::shader(path, &e.kind, span)?,
        ExprKind::TextureUrl { path, options } => assets::texture(path, options, span)?,
        ExprKind::EnvironmentUrl(path) => assets::environment(path, span)?,
        ExprKind::MeshUrl(path) | ExprKind::MeshUrlWithOptions { path, .. } => {
            assets::mesh(path, &e.kind, span)?
        }
        ExprKind::ImageUrl(path) | ExprKind::SlicedImageUrl { path, .. } => {
            assets::image(path, &e.kind, span)?
        }
        ExprKind::Array(items) => records::array(items, scope, owner, span)?,
        ExprKind::Record { name, fields, base } => {
            records::record(name, fields, base.as_deref(), scope, owner, span)?
        }
        ExprKind::Call(call) => calls::call(call, scope, owner, span)?,
        ExprKind::Lambda { .. } => {
            return fail(span, "a lambda requires a supported Model operation");
        }
        ExprKind::LinearGradient { angle, stops } => {
            let degrees = angle
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or_else(|| Diagnostic {
                    span,
                    message: "gradient angle must be finite".into(),
                })?;
            let mut args = vec![ir::Expr::literal(Type::Float, degrees.to_string(), span)];
            args.extend(gradient_stops(stops, scope, owner, span)?);
            ir::Expr::operation("linear_gradient", Type::Brush, args, span)
        }
        ExprKind::RadialGradient { stops } => {
            let args = gradient_stops(stops, scope, owner, span)?;
            ir::Expr::operation("radial_gradient", Type::Brush, args, span)
        }
        ExprKind::Reference(name) => references::reference(name, scope, owner, span)?,
        ExprKind::Unary { op, value } => {
            let value = expression(value, scope, owner)?;
            let valid = if op == "!" {
                value.ty == Type::Bool
            } else {
                matches!(value.ty, Type::Int | Type::Float | Type::Length)
            };
            if !valid {
                return fail(
                    span,
                    format!("operator `{op}` cannot be applied to {}", value.ty.name()),
                );
            }
            ir::Expr {
                op: "unary".into(),
                value: op.clone(),
                owner: None,
                ty: value.ty.clone(),
                args: vec![value],
                span,
            }
        }
        ExprKind::Binary { op, left, right } => binary(
            op,
            expression(left, scope, owner)?,
            expression(right, scope, owner)?,
            span,
        )?,
        ExprKind::EnumValue {
            name,
            variant,
            shape,
            fields,
        } => records::enum_value(name, variant, shape, fields, scope, owner, span)?,
        ExprKind::Match { selector, arms } => match_enum(selector, arms, span, scope, owner, None)?,
        ExprKind::Conditional { condition, yes, no } => {
            let condition = coerce(expression(condition, scope, owner)?, Type::Bool)?;
            let yes = expression(yes, scope, owner)?;
            let no = expression(no, scope, owner)?;
            let (yes, no) = promote(yes, no)?;
            if yes.ty != no.ty {
                return fail(span, "conditional branches must have the same type");
            }
            ir::Expr {
                op: "select".into(),
                value: "".into(),
                owner: None,
                ty: yes.ty.clone(),
                args: vec![condition, yes, no],
                span,
            }
        }
    })
}
