//! A full-store fact is valid only for one direct, single-layer dispatch.
//! Keep it with the reflected operand index so graph linking can remap IDs.
use super::*;
use wgpu::naga::{self as n, Expression as E, Handle, Statement as S};
type Expr = Handle<E>;

fn global_xy(f: &n::Function, h: Expr) -> bool {
    let E::Swizzle {
        size: n::VectorSize::Bi,
        vector,
        pattern: [n::SwizzleComponent::X, n::SwizzleComponent::Y, ..],
    } = f.expressions[h]
    else {
        return false;
    };
    let E::FunctionArgument(i) = f.expressions[vector] else {
        return false;
    };
    matches!(
        f.arguments[i as usize].binding,
        Some(n::Binding::BuiltIn(n::BuiltIn::GlobalInvocationId))
    )
}

// Recognize exactly "if any(id.xy >= textureDimensions(dst)) { return; }".
// Even a valid guard against a different image could omit output texels.
fn guarded_image(f: &n::Function, condition: Expr) -> Option<Handle<n::GlobalVariable>> {
    let E::Relational {
        fun: n::RelationalFunction::Any,
        argument,
    } = f.expressions[condition]
    else {
        return None;
    };
    let E::Binary {
        op: n::BinaryOperator::GreaterEqual,
        left,
        right,
    } = f.expressions[argument]
    else {
        return None;
    };
    if !global_xy(f, left) {
        return None;
    }
    let E::ImageQuery {
        image,
        query: n::ImageQuery::Size { level: None },
    } = f.expressions[right]
    else {
        return None;
    };
    let E::GlobalVariable(id) = f.expressions[image] else {
        return None;
    };
    Some(id)
}

pub(super) fn full_store(
    g: &FrameGraph,
    module: &n::Module,
    entry: &str,
    grid: Grid,
    bindings: &[layout::Binding],
    uses: &[Use],
) -> Option<usize> {
    let Grid::Direct([gx, gy, 1]) = grid else {
        return None;
    };
    if !bindings.iter().any(|b| {
        matches!(b.location, layout::Location::Texture(i, _, _) if uses[i].access == Access::StorageWrite)
    }) {
        return None;
    }
    let kernel = module
        .entry_points
        .iter()
        .find(|e| e.stage == n::ShaderStage::Compute && e.name == entry)?;
    let [wx, wy, 1] = kernel.workgroup_size else {
        return None;
    };
    let (x, y) = (gx.checked_mul(wx)?, gy.checked_mul(wy)?);
    if x > i32::MAX as u32 || y > i32::MAX as u32 {
        return None;
    }
    let f = &kernel.function;
    let mut guard = None;
    for statement in f.body.iter() {
        match *statement {
            S::Emit(_) => continue,
            S::If {
                condition,
                ref accept,
                ref reject,
            } if guard.is_none()
                && reject.is_empty()
                && matches!(&accept[..], [S::Return { value: None }]) =>
            {
                guard = Some(guarded_image(f, condition)?);
            }
            S::ImageStore {
                image,
                coordinate,
                array_index: None,
                ..
            } => {
                let E::GlobalVariable(dst) = f.expressions[image] else {
                    return None;
                };
                if guard.is_some_and(|g| g != dst) {
                    return None;
                }
                let coord = match f.expressions[coordinate] {
                    E::As {
                        expr,
                        kind: n::ScalarKind::Sint,
                        convert: Some(4),
                    } => expr,
                    _ => coordinate,
                };
                if !global_xy(f, coord) {
                    return None;
                }
                let variable = &module.global_variables[dst];
                if !matches!(module.types[variable.ty].inner,n::TypeInner::Image{class:n::ImageClass::Storage{access,..},..} if access==n::StorageAccess::STORE)
                {
                    return None;
                }
                let point = variable.binding.as_ref()?;
                let layout::Location::Texture(i, wgpu::TextureViewDimension::D2, 1) = bindings
                    .iter()
                    .find(|b| b.group == point.group && b.binding == point.binding)?
                    .location
                else {
                    return None;
                };
                let u = uses.get(i)?;
                if u.access != Access::StorageWrite || u.range.end != u.range.start + 1 {
                    return None;
                }
                let [w, h] = match g.binding_kind(u.resource).ok()? {
                    Kind::Image { size, mips, .. } if mips != 0 => {
                        let mip = (u.range.start % u64::from(mips)) as u32;
                        if mip >= 32 {
                            return None;
                        }
                        size.map(|v| (v >> mip).max(1))
                    }
                    Kind::Attachment {
                        size, samples: 1, ..
                    } => size,
                    _ => return None,
                };
                return policy::queue_covers_image(
                    x.into(),
                    y.into(),
                    w.into(),
                    h.into(),
                    guard.is_some(),
                )
                .then_some(i);
            }
            // Branches, loops, calls, atomics and stores through locals
            // have no coverage certificate. Keep the clear.
            _ => return None,
        }
    }
    None
}

#[cfg(test)]
#[test]
fn rdg_complete_store_is_a_property_of_the_actual_dispatch_and_view() -> Result<(), String> {
    let proof =
        |extent: [u32; 2], grid: [u32; 3], guard: &str, coord: &str| -> Result<bool, String> {
            let mut g = FrameGraph::default();
            let x = g.resource(
                "output",
                Kind::Image {
                    format: wgpu::TextureFormat::R32Uint,
                    size: extent,
                    mips: 2,
                    layers: 2,
                },
                false,
            );
            let code = format!(
                "@group(0) @binding(1) var image:texture_storage_2d<r32uint,write>;
            @compute @workgroup_size(8,8) fn bake(@builtin(global_invocation_id) id:vec3u){{
                {guard}
                textureStore(image,{coord},vec4u(3));
            }}"
            );
            let index = g.dispatch_shader(
                "fill",
                &code,
                "bake",
                &[(0, 1, ShaderInput::Plane(x.plane(1, 1)))],
                Grid::Direct(grid),
            )?;
            let Some(Program::Shader(shader)) = &g.tasks[index].program else {
                return Err("missing reflection".into());
            };
            Ok(shader.full_store == Some(0))
        };
    let guard = "if any(id.xy>=textureDimensions(image)){return;}";
    let xy = "vec2i(id.xy)";
    assert!(proof([32, 16], [2, 1, 1], "", xy)?);
    assert!(proof([26, 14], [2, 1, 1], guard, xy)?);
    assert!(!proof([26, 14], [2, 1, 1], "", xy)?);
    assert!(!proof([32, 16], [1, 1, 1], guard, xy)?);
    assert!(!proof([32, 16], [2, 1, 2], guard, xy)?);
    assert!(!proof([32, 16], [2, 1, 1], guard, "vec2i(id.yx)")?);
    assert!(!proof([32, 16], [2, 1, 1], "if id.x==1u{return;}", xy)?);
    assert!(!proof(
        [32, 16],
        [2, 1, 1],
        guard,
        "vec2i(id.xy)+vec2i(1,0)"
    )?);
    Ok(())
}
