use std::collections::BTreeMap;

use xrack_syntax::{
    ast::{Component, Diagnostic, ExprKind, Member, Type},
    builtins::{ItemKind, PATH3D_INTERPOLATION, PATH3D_SWEEP_PROFILES, SECTION_PLANE_SCOPES},
};

pub(crate) fn verify(
    component: &Component,
    definitions: &BTreeMap<&str, &Component>,
) -> Result<(), Diagnostic> {
    fn base<'a>(
        mut name: &'a str,
        definitions: &BTreeMap<&str, &'a Component>,
    ) -> Option<ItemKind> {
        for _ in 0..=definitions.len() {
            if let Some(kind) = ItemKind::from_name(name) {
                return Some(kind);
            }
            name = &definitions.get(name)?.base;
        }
        None
    }

    fn visit(
        members: &[Member],
        parent: Option<ItemKind>,
        definitions: &BTreeMap<&str, &Component>,
    ) -> Result<(), Diagnostic> {
        for member in members {
            let Member::Element(element) = member else {
                continue;
            };
            let kind = base(&element.ty, definitions);
            let spatial = kind.is_some_and(ItemKind::is_spatial);
            let spatial_parent = parent.is_some_and(ItemKind::is_spatial);
            let particle_member = kind.is_some_and(ItemKind::is_particle_system_member);
            let message = if particle_member && parent != Some(ItemKind::ParticleSystem3D) {
                Some("particle emitters and affectors require a ParticleSystem3D parent")
            } else if parent == Some(ItemKind::ParticleSystem3D) && !particle_member {
                Some("ParticleSystem3D children must be particle emitters or affectors")
            } else if parent.is_some_and(ItemKind::is_particle_system_member) {
                Some("particle emitters and affectors cannot contain spatial children")
            } else if spatial
                && (!spatial_parent && parent != Some(ItemKind::SceneView3D)
                    || parent == Some(ItemKind::Item2D))
            {
                Some("3D nodes require a SceneView3D or a spatial node parent")
            } else if !spatial && spatial_parent && parent != Some(ItemKind::Item2D) {
                Some("place 2D children of a spatial node in Item2D")
            } else {
                None
            };
            if let Some(message) = message {
                return Err(Diagnostic {
                    span: element.span,
                    message: message.into(),
                });
            }
            verify_spatial_bindings(&element.members, kind, parent)?;
            visit(&element.members, kind, definitions)?;
        }
        Ok(())
    }

    fn verify_spatial_bindings(
        members: &[Member],
        kind: Option<ItemKind>,
        parent: Option<ItemKind>,
    ) -> Result<(), Diagnostic> {
        let options: &[(&str, &[(&str, &str)], &str)] = match kind {
            Some(ItemKind::SectionPlane3D) => &[(
                "scope",
                SECTION_PLANE_SCOPES,
                "SectionPlane3D.scope requires scene or parent",
            )],
            Some(ItemKind::Path3D) => &[
                (
                    "interpolation",
                    PATH3D_INTERPOLATION,
                    "Path3D.interpolation requires linear or catmull-rom",
                ),
                (
                    "sweep-profile",
                    PATH3D_SWEEP_PROFILES,
                    "Path3D.sweep-profile requires none, ribbon or tube",
                ),
            ],
            _ => &[],
        };
        for &(field, options, message) in options {
            for member in members {
                if let Member::Binding(binding) = member
                    && binding.name == field
                    && let ExprKind::Literal {
                        value,
                        ty: Type::String,
                    } = &binding.value.kind
                    && serde_json::from_str::<String>(value)
                        .as_deref()
                        .is_ok_and(|value| !options.iter().any(|(name, _)| *name == value))
                {
                    return Err(Diagnostic {
                        span: binding.value.span,
                        message: message.into(),
                    });
                }
            }
        }
        if kind.is_some_and(ItemKind::is_spatial_visual)
            && parent != Some(ItemKind::Model3D)
            && let Some(binding) = members.iter().find_map(|member| match member {
                Member::Binding(binding) if binding.name == "parent-node" => Some(binding),
                _ => None,
            })
        {
            return Err(Diagnostic {
                span: binding.span,
                message: "parent-node requires a direct Model3D parent".into(),
            });
        }
        Ok(())
    }

    let root = base(&component.base, definitions);
    verify_spatial_bindings(&component.members, root, None)?;
    visit(&component.members, root, definitions)
}
