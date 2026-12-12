//! Decode assets used in expressions.
use super::{Loader, Op, Parameter, attribute, invalid, operand, runtime};
use crate::{Expression, ImageAsset, Result, Value};

impl<'m> Loader<'m> {
    pub(super) fn decode_instance_table_url(&mut self, op: Op<'m>) -> Result<Expression> {
        let spelling = || attribute(op, "value");
        Ok(Expression::Literal(Value::InstanceTable3D(
            self.assets
                .instance_tables
                .get(spelling()?)
                .cloned()
                .ok_or_else(|| invalid(op, "unresolved instance table"))?,
        )))
    }
    pub(super) fn decode_shader_url(&mut self, op: Op<'m>) -> Result<Expression> {
        let spelling = || attribute(op, "value");
        Ok(Expression::Literal(Value::String(
            self.assets
                .effects
                .get(spelling()?)
                .ok_or_else(|| invalid(op, "unresolved scene effect shader"))?
                .to_string(),
        )))
    }
    pub(super) fn decode_texture_url(&mut self, op: Op<'m>) -> Result<Expression> {
        let spelling = || attribute(op, "value");

        let mipmaps = xrack_syntax::texture_source::TextureMipmaps::from_operation_kind(op.kind())
            .ok_or_else(|| invalid(op, "invalid texture URL operation"))?;
        Ok(Expression::Literal(Value::String(
            runtime::scene3d::texture_resource_key(spelling()?, mipmaps),
        )))
    }
    pub(super) fn decode_mesh_url(&mut self, op: Op<'m>) -> Result<Expression> {
        let spelling = || attribute(op, "value");

        let options = runtime::scene3d::MeshImportOptions::from_operation_kind(op.kind())
            .ok_or_else(|| invalid(op, format_args!("invalid mesh import operation")))?;
        Ok(Expression::Literal(Value::String(
            runtime::scene3d::mesh_resource_key(spelling()?, options),
        )))
    }
    pub(super) fn decode_image_url(&mut self, op: Op<'m>) -> Result<Expression> {
        let spelling = || attribute(op, "value");

        let url = spelling()?;
        let image = if url.is_empty() {
            ImageAsset::default()
        } else {
            self.assets
                .images
                .get(url)
                .cloned()
                .ok_or_else(|| invalid(op, format_args!("unresolved image {url:?}")))?
        };
        Ok(Expression::Literal(Value::ImageAsset(image)))
    }
    pub(super) fn decode_image_dimension(
        &mut self,
        op: Op<'m>,
        parameters: &[Parameter],
    ) -> Result<Expression> {
        let argument = |this: &mut Self, index| this.expression(operand(op, index)?, parameters);
        let spelling = || attribute(op, "value");

        let axis = match spelling()? {
            "width" => 0,
            "height" => 1,
            _ => return Err(invalid(op, "invalid image dimension")),
        };
        Ok(Expression::ImageDimension(argument(self, 0)?, axis))
    }
}
