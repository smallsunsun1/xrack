use std::collections::BTreeMap;

use xrack_syntax::{
    ast::{Component, Diagnostic, Member},
    builtins::ItemKind,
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
            let message = if spatial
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
            visit(&element.members, kind, definitions)?;
        }
        Ok(())
    }

    visit(
        &component.members,
        base(&component.base, definitions),
        definitions,
    )
}
