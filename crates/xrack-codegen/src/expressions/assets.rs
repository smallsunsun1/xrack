//! Generate Rust expressions for assets.

use crate::{ExpressionContext, Generator, OperationRef, TokenStream, quote};
impl<'a> Generator<'a> {
    pub(super) fn emit_walk_result3_d(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let position = arg(0)?;
        let crossings = arg(1)?;
        Ok(quote!(::xrack_runtime::WalkResult3D {
            position: #position,
            crossings: #crossings,
            collision_contacts: ::core::option::Option::None,
            support: ::xrack_runtime::Hit3D::default(),
            grounded: false,
            hit_wall: false,
            hit_ceiling: false,
        }))
    }

    pub(super) fn emit_mesh_url(
        &self,
        op: OperationRef<'a>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let options = xrack_runtime::scene3d::MeshImportOptions::from_operation_kind(op.kind())
            .ok_or_else(|| format!("invalid mesh import operation {}", op.name()))?;
        let key = xrack_runtime::scene3d::mesh_resource_key(value, options);
        Ok(quote!(#key.to_owned()))
    }

    pub(super) fn emit_nine_slice(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let source = arg(0)?;
        let xrack_runtime::NineSlice {
            top,
            right,
            bottom,
            left,
        } = xrack_resources::nine_slice_edges(op)?;
        Ok(quote! {
            #source.with_nine_slice(::xrack_runtime::NineSlice {
                top: #top, right: #right, bottom: #bottom, left: #left,
            }).expect("verified image slice")
        })
    }
}
