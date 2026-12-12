//! Materialize operations from declared capabilities, including typed 3D queries.
use super::MethodSpec;
use xrack_syntax::{
    builtins::{BuiltinSignature, ItemKind},
    item_schema::Capability,
};

pub(super) fn for_item(item: ItemKind) -> Vec<MethodSpec> {
    let declaration = item.declaration();
    let mut result = Vec::new();
    declaration.for_each_method(
        |signature: &'static BuiltinSignature, family: Option<Capability>| {
            let inherited = matches!(
                family,
                Some(Capability::Camera | Capability::Camera2D | Capability::Spatial)
            );
            let handler_only = match family {
                Some(Capability::Dynamic | Capability::SceneRepeater | Capability::SceneLoader) => {
                    !matches!(
                        signature.name,
                        "get" | "status" | "is-mounted" | "object-at" | "item"
                    )
                }
                _ => signature.result.is_none(),
            };
            result.push(MethodSpec {
                signature,
                inherited,
                handler_only,
                repeated: family != Some(Capability::Clickable) || signature.name == "toggle",
            });
        },
    );
    result
}
