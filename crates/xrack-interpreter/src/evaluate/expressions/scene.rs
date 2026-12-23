use super::*;

impl Instance {
    pub(super) fn eval_character_state_read(&self, target: &str, property: &str) -> Result<Value> {
        self.geometry_value(target, |handle| {
            Ok(match property {
                "body-handle" => Value::Int(handle.character_body_handle()),
                "collisions" => Value::Int(handle.character_collisions()),
                "grounded" => Value::Bool(handle.character_grounded()),
                "support-body" => Value::Int(handle.character_support_body()),
                "carried-motion" => Value::Vector3D(handle.character_carried_motion()),
                "air-jumps-left" => Value::Int(handle.character_air_jumps_left()),
                "air-jump-count" => Value::Int(handle.character_air_jump_count()),
                _ => {
                    return Err(Error::Invalid(format!(
                        "unknown character state property {property}"
                    )));
                }
            })
        })?
    }

    pub(super) fn eval_camera_2d_query(
        &self,
        target: &str,
        to_world: bool,
        inputs: &[Expr],
        args: &[Value],
    ) -> Result<Value> {
        let inputs = self.arguments(inputs, args)?;
        let (point, fallback) = match inputs.as_slice() {
            [Value::Point2D(point)] => (*point, xrack_runtime::Point2D::default()),
            [Value::Point2D(point), Value::Point2D(fallback)] => (*point, *fallback),
            _ => return Err(evaluation("expected one or two Camera2D points")),
        };
        self.geometry_value(target, |handle| {
            handle.camera_2d_map(point, to_world, fallback).into()
        })
    }

    pub(super) fn eval_spatial_pose_query(
        &self,
        target: &str,
        method: &str,
        inputs: &[Expr],
        args: &[Value],
    ) -> Result<Value> {
        let inputs = self.arguments(inputs, args)?;
        if xrack_syntax::builtins::camera_viewport_method(method).is_some() {
            let (point, fallback) = match inputs.as_slice() {
                [Value::Point3D(point)] => (*point, xrack_runtime::Point3D::default()),
                [Value::Point3D(point), Value::Point3D(fallback)] => (*point, *fallback),
                _ => {
                    return Err(evaluation("expected one or two camera coordinate points"));
                }
            };
            let mapped = self.geometry_value(target, |handle| {
                if method == "map-to-viewport" {
                    handle.map_to_viewport(point)
                } else {
                    handle.map_from_viewport(point)
                }
            })?;
            return Ok(mapped.unwrap_or(fallback).into());
        }
        self.geometry_value(target, |handle| handle.spatial_pose().map(method, &inputs))?
            .ok_or_else(|| {
                Error::Invalid(format!("incorrect spatial coordinate conversion {method}"))
            })
    }

    pub(super) fn eval_loader_external_scene(
        &self,
        target: &str,
        source: &Expr,
        placement: Option<&SceneMountArguments>,
        args: &[Value],
    ) -> Result<Value> {
        let Value::String(source) = self.evaluate(source, args)? else {
            return Err(evaluation("expected Loader source URL"));
        };
        let loader = self.external_loader(target);
        let scene = if self
            .definition()
            .root
            .find_key(target)
            .is_some_and(|element| matches!(element.visual, Visual::Builtin(ItemKind::Loader3D)))
        {
            if let Some((scene, mount)) = loader.mounted_scene(&source) {
                Some(
                    mount.place_scene_with_appearance(
                        scene,
                        placement
                            .map(|placement| self.scene_mount_placement(placement, args))
                            .transpose()?
                            .unwrap_or_default(),
                    ),
                )
            } else {
                None
            }
        } else {
            loader.scene_model(&source)
        };
        Ok(Value::SceneObjects(scene.unwrap_or_default()))
    }

    pub(super) fn eval_repeater_3d_scene(
        &self,
        target: &str,
        placement: Option<&SceneMountArguments>,
        args: &[Value],
    ) -> Result<Value> {
        let repeater = self
            .definition()
            .root
            .find_key(target)
            .ok_or_else(|| evaluation("missing Repeater3D"))?;
        let template = repeater
            .children
            .first()
            .ok_or_else(|| evaluation("missing Repeater3D delegate"))?;
        Ok(Value::SceneObjects(
            self.repeat_state(template).scene_model(
                self,
                template,
                placement
                    .map(|placement| self.scene_mount_placement(placement, args))
                    .transpose()?,
            )?,
        ))
    }

    pub(super) fn eval_loader_scene(
        &self,
        target: &str,
        selection: &Expr,
        placement: Option<&SceneMountArguments>,
        args: &[Value],
    ) -> Result<Value> {
        let model = usize::try_from(self.int_argument(selection, args)?)
            .ok()
            .and_then(|index| self.mounted_loader_scene(target, index));
        let scene = match model {
            Some((scene, Some(mount))) => mount.place_scene_with_appearance(
                scene,
                placement
                    .map(|placement| self.scene_mount_placement(placement, args))
                    .transpose()?
                    .unwrap_or_default(),
            ),
            Some((scene, None)) => scene,
            None => Arc::default(),
        };
        Ok(Value::SceneObjects(scene))
    }

    pub(super) fn eval_view_index(
        &self,
        target: &str,
        index: &Expr,
        direction: xrack_runtime::ViewIndex,
        args: &[Value],
    ) -> Result<Value> {
        let index = self.int_argument(index, args)?;
        direction
            .try_query(index, |index, direction| {
                self.view_index(target, index, direction)
            })
            .map(Value::Int)
    }

    pub(super) fn eval_mesh_loader_read(
        &self,
        target: &str,
        field: &str,
        placement: Option<&SceneMountArguments>,
        args: &[Value],
    ) -> Result<Value> {
        let loader = self.mesh_loader(target);
        Ok(match field {
            "asset" => loader.asset().into(),
            "bounds" => loader.bounds().into(),
            "scene-model" | "world-bounds" => {
                let placement = placement
                    .map(|placement| self.scene_mount_placement(placement, args))
                    .transpose()?
                    .unwrap_or_default();
                if field == "scene-model" {
                    loader.scene_model_placed(placement).into()
                } else {
                    loader.world_bounds(placement).into()
                }
            }
            "status" => loader.status().into(),
            "error" => loader.error().into(),
            "request-revision" => loader.request_revision().into(),
            _ => return Err(evaluation("invalid MeshLoader3D output")),
        })
    }

    pub(super) fn eval_area_2d_read(&self, target: &str, property: &str) -> Result<Value> {
        let mounts = self.0.binding_lifetime.item_mounts();
        Ok(match property {
            "overlap-count" => Value::Int(mounts.area_2d_overlap_count(target)),
            "overlap-handles" => Value::IntModel(mounts.area_2d_overlap_handles(target)),
            "overlap-tags" => Value::StringModel(mounts.area_2d_overlap_tags(target)),
            _ => {
                return Err(Error::Invalid(format!(
                    "unknown Area2D occupancy property {property}"
                )));
            }
        })
    }

    pub(super) fn eval_game_action_read(
        &self,
        target: &str,
        method: &str,
        operands: &[Expr],
        args: &[Value],
    ) -> Result<Value> {
        let handle = self.focus_handle(target)?;
        let inputs = self.arguments(operands, args)?;
        match (method, inputs.as_slice()) {
            ("action-pressed", [Value::String(action)]) => Ok(handle.action_pressed(action).into()),
            ("action-press-count", [Value::String(action)]) => {
                Ok(handle.action_press_count(action).into())
            }
            ("action-release-count", [Value::String(action)]) => {
                Ok(handle.action_release_count(action).into())
            }
            ("action-axis", [Value::String(negative), Value::String(positive)]) => {
                Ok(handle.action_axis(negative, positive).into())
            }
            _ => Err(evaluation("invalid game action query")),
        }
    }

    pub(super) fn eval_make_walk_result_3d(
        &self,
        position: &Expr,
        crossings: &Expr,
        args: &[Value],
    ) -> Result<Value> {
        let position = self.evaluate(position, args)?;
        let crossings = self.evaluate(crossings, args)?;
        match (position, crossings) {
            (Value::Point3D(position), Value::Hit3DList(crossings)) => {
                Ok(xrack_runtime::WalkResult3D {
                    position,
                    crossings,
                    collision_contacts: None,
                    support: xrack_runtime::Hit3D::default(),
                    grounded: false,
                    hit_wall: false,
                    hit_ceiling: false,
                }
                .into())
            }
            _ => Err(evaluation("invalid walk result operands")),
        }
    }
}
