//! Decode reads used in expressions.
use super::{
    Loader, Op, OperationKind, Parameter, attribute, invalid, member, operand, runtime, viewport,
};
use crate::{Expression, Result, SceneMountArguments, SpatialBoundsProperty, native_dialog};

impl<'m> Loader<'m> {
    pub(super) fn decode_read(&mut self, op: Op<'m>) -> Result<Expression> {
        let member = member(op, "value")?;
        Ok(
            if member.owner == "root"
                && member.name != "check-state"
                && let Some(&index) = self.root_reads.get(&member.name)
            {
                Expression::ReadRoot(member, index)
            } else {
                Expression::Read(member)
            },
        )
    }
    pub(super) fn decode_scene_view_query(
        &mut self,
        op: Op<'m>,
        parameters: &[Parameter],
    ) -> Result<Expression> {
        let spelling = || attribute(op, "value");

        let target = attribute(op, "owner")?.to_owned();
        self.geometry_targets.insert(target.clone());
        let method = spelling()?;
        if method == "render-stats" {
            self.render_stats_targets.insert(target.clone());
        } else {
            self.scene_view_targets.insert(target.clone());
            if xrack_syntax::builtins::scene_view_reads_item_sources(method) {
                self.scene_item_targets.insert(target.clone());
            }
        }
        Ok(Expression::SceneViewQuery(
            target,
            method.into(),
            self.expression_arguments(op, parameters)?,
        ))
    }
    pub(super) fn decode_geometry_read(&mut self, op: Op<'m>) -> Result<Expression> {
        let spelling = || attribute(op, "value");

        let target = attribute(op, "owner")?.to_owned();
        let name = spelling()?;
        self.geometry_targets.insert(target.clone());
        Ok(if name == "screen-center" {
            self.camera_2d_targets.insert(target.clone());
            Expression::Camera2DCenter(target)
        } else if let Some(axis) = xrack_syntax::builtins::scene_texture_size_axis(name) {
            self.scene_texture_size_targets.insert(target.clone());
            Expression::SceneTextureSize(target, axis)
        } else if let Some(bounds) = SpatialBoundsProperty::from_name(name) {
            self.spatial_bounds_targets
                .entry(target.clone())
                .or_default()
                .insert(bounds);
            Expression::SpatialBoundsRead(target, bounds)
        } else if xrack_syntax::builtins::scene_node_pose_property(name).is_some() {
            self.spatial_pose_targets.insert(target.clone());
            Expression::SpatialPoseRead(target, name.into())
        } else if xrack_syntax::builtins::character_state_property(name).is_some() {
            self.physics_body_targets.insert(target.clone());
            Expression::CharacterStateRead(target, name.into())
        } else if name == "preload-ready" {
            Expression::ScenePreloadReady(target)
        } else {
            let metric =
                match name {
                    "layout-ready" => None,
                    name => Some(runtime::GeometryMetric::from_name(name).ok_or_else(|| {
                        invalid(op, format_args!("unknown geometry metric {name}"))
                    })?),
                };
            Expression::GeometryRead(target, metric)
        })
    }
    pub(super) fn decode_viewport_read(&mut self, op: Op<'m>) -> Result<Expression> {
        let spelling = || attribute(op, "value");

        let target = attribute(op, "owner")?.to_owned();
        let name = spelling()?;
        let metric = viewport::Metric::parse(name)
            .ok_or_else(|| invalid(op, format_args!("unknown viewport metric {name}")))?;
        self.viewport_targets.insert(target.clone());
        Ok(Expression::ViewportRead(target, metric))
    }
    pub(super) fn decode_mesh_loader_read(
        &mut self,
        op: Op<'m>,
        parameters: &[Parameter],
    ) -> Result<Expression> {
        let spelling = || attribute(op, "value");
        Ok(Expression::MeshLoaderRead(
            attribute(op, "owner")?.into(),
            spelling()?.into(),
            if op.operand_count() == 0 {
                None
            } else {
                Some(self.scene_mount(op, parameters, 0)?)
            },
        ))
    }
    pub(super) fn decode_native_dialog_read(&mut self, op: Op<'m>) -> Result<Expression> {
        let spelling = || attribute(op, "value");

        let name = spelling()?;
        let field = native_dialog::Read::parse(name)
            .ok_or_else(|| invalid(op, format_args!("unknown native dialog field {name}")))?;
        Ok(Expression::NativeDialogRead(
            attribute(op, "owner")?.into(),
            field,
        ))
    }
    pub(super) fn decode_dynamic_action(
        &mut self,
        op: Op<'m>,
        parameters: &[Parameter],
    ) -> Result<Expression> {
        let argument = |this: &mut Self, index| this.expression(operand(op, index)?, parameters);
        Ok(Expression::Dynamic(
            attribute(op, "owner")?.into(),
            attribute(op, "value")?
                .split(':')
                .map(str::to_owned)
                .collect(),
            (0..op.operand_count())
                .map(|index| argument(self, index))
                .collect::<Result<_>>()?,
        ))
    }
    pub(super) fn decode_loader_external_scene(
        &mut self,
        op: Op<'m>,
        parameters: &[Parameter],
    ) -> Result<Expression> {
        let argument = |this: &mut Self, index| this.expression(operand(op, index)?, parameters);

        let owner = attribute(op, "owner")?.into();
        let source = argument(self, 0)?;
        let placement = if matches!(
            op.kind(),
            OperationKind::Loader3DExternalScene | OperationKind::Loader3DScene
        ) {
            Some(self.scene_mount(op, parameters, 1)?)
        } else {
            None
        };
        Ok(match op.kind() {
            OperationKind::LoaderExternalScene | OperationKind::Loader3DExternalScene => {
                Expression::LoaderExternalScene(owner, source, placement)
            }
            _ => Expression::LoaderScene(owner, source, placement),
        })
    }
    pub(super) fn decode_repeater3_dscene(
        &mut self,
        op: Op<'m>,
        parameters: &[Parameter],
    ) -> Result<Expression> {
        Ok(Expression::Repeater3DScene(
            attribute(op, "owner")?.into(),
            if op.operand_count() == 0 {
                None
            } else {
                Some(self.scene_mount(op, parameters, 0)?)
            },
        ))
    }
    pub(super) fn decode_view_index(
        &mut self,
        op: Op<'m>,
        parameters: &[Parameter],
    ) -> Result<Expression> {
        let argument = |this: &mut Self, index| this.expression(operand(op, index)?, parameters);
        let spelling = || attribute(op, "value");

        let method = spelling()?;
        let direction = runtime::ViewIndex::parse(method)
            .ok_or_else(|| invalid(op, format_args!("unknown view index query {method}")))?;
        Ok(Expression::ViewIndex(
            attribute(op, "owner")?.into(),
            argument(self, 0)?,
            direction,
        ))
    }
    pub(super) fn decode_scroll_control_read(&mut self, op: Op<'m>) -> Result<Expression> {
        let member = member(op, "value")?;
        if matches!(
            member.name.as_str(),
            "visual-position" | "visual-size" | "active" | "pressed" | "hovered"
        ) {
            self.geometry_targets.insert(member.owner.clone());
        }
        Ok(Expression::ScrollControlRead(member))
    }
    pub(super) fn scene_mount(
        &mut self,
        op: Op<'m>,
        parameters: &[Parameter],
        index: usize,
    ) -> Result<Box<SceneMountArguments>> {
        let argument = |this: &mut Self, index| this.expression(operand(op, index)?, parameters);
        let transform = [
            argument(self, index)?,
            argument(self, index + 1)?,
            argument(self, index + 2)?,
            argument(self, index + 3)?,
        ];
        let appearance = if op.operand_count() > index + 4 {
            Some([argument(self, index + 4)?, argument(self, index + 5)?])
        } else {
            None
        };
        Ok(Box::new(SceneMountArguments {
            transform,
            appearance,
        }))
    }
}
