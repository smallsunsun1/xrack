//! Generate Rust expressions for fields.

use crate::{ExpressionContext, Generator, OperationKind, OperationRef, TokenStream, ident, quote};
impl<'a> Generator<'a> {
    pub(super) fn emit_builtin_field(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let record = arg(0)?;
        let field = ident(xrack_resources::field::BuiltinField::from_operation(op)?.member());
        Ok(
            if op.kind() == OperationKind::Hit3DField
                && matches!(
                    value,
                    "item-source" | "hit-kind" | "item-child-id" | "item-child-kind"
                )
            {
                quote!((#record).#field().to_owned())
            } else if op.kind() == OperationKind::Hit3DField
                && matches!(
                    value,
                    "item-position" | "item-input" | "item-child-position"
                )
            {
                quote!((#record).#field())
            } else if matches!(
                op.kind(),
                OperationKind::Hit3DField | OperationKind::Instance3DField
            ) && value == "object-id"
            {
                quote!((#record).#field.clone())
            } else if op.kind() == OperationKind::Instance3DField
                && matches!(value, "decomposable" | "orientation" | "scale")
            {
                quote!((#record).#field())
            } else if op.kind() == OperationKind::MeshNode3DField && value == "valid" {
                quote!((#record).valid())
            } else if matches!(
                (op.kind(), value),
                (OperationKind::MeshNode3DField, "name" | "path")
                    | (
                        OperationKind::MeshMaterial3DField,
                        "slot" | "name" | "workflow" | "alpha-mode" | "base-color-map"
                    )
            ) {
                quote!((#record).#field.clone())
            } else if op.kind() == OperationKind::MeshMaterial3DField
                && !matches!(
                    value,
                    "valid"
                        | "source-index"
                        | "base-color"
                        | "opacity"
                        | "alpha-cutoff"
                        | "metalness"
                        | "roughness"
                        | "glossiness"
                        | "emissive-factor"
                        | "double-sided"
                )
            {
                quote!((#record).#field())
            } else if op.kind() == OperationKind::RenderStats3DField
                && matches!(value, "work" | "graphics-backend")
            {
                quote!((#record).#field.clone())
            } else if op.kind() == OperationKind::InstanceTable3DField {
                if value == "loaded" {
                    quote!((#record).is_loaded())
                } else {
                    quote!((#record).count())
                }
            } else if op.kind() == OperationKind::WalkResult3DField && value == "contacts" {
                quote!((#record).contacts())
            } else if matches!(
                op.kind(),
                OperationKind::Quaternion3DField
                    | OperationKind::Transform3DField
                    | OperationKind::RotationTrack3DField
                    | OperationKind::TextureData2DField
                    | OperationKind::TextureData3DField
                    | OperationKind::Bounds2DField
                    | OperationKind::Bounds3DField
                    | OperationKind::MeshAsset3DField
            ) {
                quote!((#record).#field())
            } else {
                quote!((#record).#field)
            },
        )
    }
}
