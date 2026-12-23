use super::*;

impl Instance {
    fn spatial_coordinates(&self, expr: &Expr, args: &[Value]) -> Result<[f64; 3]> {
        match self.evaluate(expr, args)? {
            Value::Point3D(p) => Ok([p.x, p.y, p.z]),
            Value::Vector3D(v) => Ok([v.x, v.y, v.z]),
            _ => Err(evaluation("expected a spatial point or vector")),
        }
    }

    pub(crate) fn evaluate(&self, expression: &Expr, args: &[Value]) -> Result<Value> {
        use Expression::*;
        match expression.as_ref() {
            Literal(value) => Ok(value.clone()),
            CachedVisual(group, value) => self.cached_visual(*group, value, false),
            CachedInitializer(group, value) => self.cached_visual(*group, value, true),
            Read(member) => self.read(member),
            ReadRoot(member, index) => self.read_root_at(member, *index),
            GeometryRead(target, metric) => self.geometry_read(target, *metric),
            ScenePreloadReady(target) => {
                self.geometry_value(target, |handle| handle.preload_ready().into())
            }
            SceneTextureSize(target, axis) => {
                self.geometry_value(target, |handle| handle.scene_texture_size(*axis).into())
            }
            SpatialPoseRead(target, property) if property == "node-reference" => {
                self.geometry_value(target, |handle| handle.spatial_node_reference().into())
            }
            SpatialBoundsRead(target, bounds) => self.geometry_value(target, |handle| {
                Value::Bounds3D(handle.spatial_bounds(*bounds == SpatialBoundsProperty::World))
            }),
            SpatialPoseRead(target, property) => self
                .geometry_value(target, |handle| handle.spatial_pose().read(property))?
                .ok_or_else(|| Error::Invalid(format!("unknown spatial pose property {property}"))),
            CharacterStateRead(target, property) => self.geometry_value(target, |handle| {
                Ok(match property.as_str() {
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
            })?,
            Camera2DCenter(target) => {
                self.geometry_value(target, |handle| handle.camera_2d_center().into())
            }
            Trigger3DRead(target, property) => self.geometry_value(target, |handle| {
                Ok(match property.as_str() {
                    "overlap-count" => Value::Int(handle.trigger_overlap_count()),
                    "overlap-handles" => Value::IntModel(handle.trigger_overlap_handles()),
                    _ => return Err(evaluation("unknown Trigger3D occupancy property")),
                })
            })?,
            Camera2DQuery(target, to_world, inputs) => {
                let inputs = self.arguments(inputs, args)?;
                let (point, fallback) = match inputs.as_slice() {
                    [Value::Point2D(point)] => (*point, xrack_runtime::Point2D::default()),
                    [Value::Point2D(point), Value::Point2D(fallback)] => (*point, *fallback),
                    _ => return Err(evaluation("expected one or two Camera2D points")),
                };
                self.geometry_value(target, |handle| {
                    handle.camera_2d_map(point, *to_world, fallback).into()
                })
            }
            SpatialPoseQuery(target, method, inputs) => {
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
                        if method.as_str() == "map-to-viewport" {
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
            SceneViewQuery(target, method, inputs) => {
                self.scene_view_query(target, method, &self.arguments(inputs, args)?)
            }
            ViewportRead(target, metric) => Ok(metric.read(&self.viewport(target)?)),
            Dynamic(target, names, values) => self.dynamic_expression(target, names, values, args),
            LoaderExternalStatus(target, source) => {
                let Value::String(source) = self.evaluate(source, args)? else {
                    return Err(evaluation("expected Loader source URL"));
                };
                Ok(Value::String(self.external_loader(target).status(&source)))
            }
            LoaderMounted(target, selection) => Ok(Value::Bool(
                self.loader_slot(target)
                    .is_mounted(self.int_argument(selection, args)?),
            )),
            Loader3DProgress(target, source) => {
                let Value::String(source) = self.evaluate(source, args)? else {
                    return Err(evaluation("expected Loader3D source URL"));
                };
                Ok(Value::Float(self.external_loader(target).progress(&source)))
            }
            LoaderExternalScene(target, source, placement) => {
                let Value::String(source) = self.evaluate(source, args)? else {
                    return Err(evaluation("expected Loader source URL"));
                };
                let loader = self.external_loader(target);
                let scene = if self
                    .definition()
                    .root
                    .find_key(target)
                    .is_some_and(|element| {
                        matches!(element.visual, Visual::Builtin(ItemKind::Loader3D))
                    }) {
                    if let Some((scene, mount)) = loader.mounted_scene(&source) {
                        Some(
                            mount.place_scene_with_appearance(
                                scene,
                                placement
                                    .as_deref()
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
            Repeater3DScene(target, placement) => {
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
                            .as_deref()
                            .map(|placement| self.scene_mount_placement(placement, args))
                            .transpose()?,
                    )?,
                ))
            }
            LoaderScene(target, selection, placement) => {
                let model = usize::try_from(self.int_argument(selection, args)?)
                    .ok()
                    .and_then(|index| self.mounted_loader_scene(target, index));
                let scene = match model {
                    Some((scene, Some(mount))) => mount.place_scene_with_appearance(
                        scene,
                        placement
                            .as_deref()
                            .map(|placement| self.scene_mount_placement(placement, args))
                            .transpose()?
                            .unwrap_or_default(),
                    ),
                    Some((scene, None)) => scene,
                    None => Arc::default(),
                };
                Ok(Value::SceneObjects(scene))
            }
            StackRead(target, read) => self.stack_read_by_key(target, read),
            SplitSave(target) => self.save_split_state_by_key(target).map(Value::String),
            SplitResizing(target) => self.split_resizing(target).map(Value::Bool),
            TreeQuery(target, query, key) => {
                self.tree_query(target, *query, self.int_argument(key, args)?)
            }
            SelectionKeys(target) => self.selected_view_keys(target),
            ListSelectionRead(owner) => self.selected_list_index(owner).map(Value::Int),
            ListRowSelected(target, row) => {
                let row = self.int_argument(row, args)?;
                let (owner, view) = self.element_owner(target)?;
                Ok(Value::Bool(owner.list_selection_info(view, row)?.1))
            }
            ViewCount { owner, source } => self
                .view_count(owner, *source)
                .map(|count| Value::Int(count as i64)),
            ViewIndex(target, index, direction) => {
                let index = self.int_argument(index, args)?;
                direction
                    .try_query(index, |index, direction| {
                        self.view_index(target, index, direction)
                    })
                    .map(Value::Int)
            }
            ViewIndexForKey(target, key) => {
                let key = self.int_argument(key, args)?;
                let (owner, view) = self.element_owner(target)?;
                owner
                    .index_for_business_key(view, &owner.view_model(view)?, key)
                    .map(Value::Int)
            }
            TableRead(target, read) => self.table_read(target, *read),
            ScrollControlRead(member) => self.scroll_control_read(member),
            ImageDimension(input, axis) => {
                let source = image_asset(self.evaluate(input, args)?)?;
                Ok(Value::Int(i64::from(source.size()[*axis])))
            }
            NineSlice(input, edges) => {
                let source = image_asset(self.evaluate(input, args)?)?;
                source
                    .with_nine_slice(*edges)
                    .map(Value::ImageAsset)
                    .map_err(|error| evaluation(error.to_string()))
            }
            TextAccepts(target) => {
                let (owner, element) = self.element_owner(target)?;
                owner.text_acceptance(element).map(Value::Bool)
            }
            TextValidity(target) => {
                let (owner, element) = self.element_owner(target)?;
                let Some(text) = owner.text_validation_draft(element)? else {
                    return Ok(Value::InputValidity(xrack_runtime::InputValidity::Invalid));
                };
                owner
                    .check_text_validity(element, &text)
                    .map(Value::InputValidity)
            }
            MediaRead(member) => self
                .media_slot(&member.owner)
                .read(&member.name)
                .ok_or_else(|| evaluation("invalid MediaPlayer state property")),
            ImagePlaybackRead(member) => {
                let slot = self.playback_slot(&member.owner);
                let metric = match member.name.as_str() {
                    "current-frame" => slot.current_frame(),
                    "frame-count" => slot.frame_count(),
                    _ => return Err(evaluation("invalid image playback metric")),
                };
                Ok(Value::Int(metric))
            }
            Param(index) => args
                .get(*index)
                .map(callback_parameter)
                .ok_or_else(|| evaluation("unbound parameter")),
            RowParam(name) => self.row_parameter(name),
            SplitHandleParam(parameter) => self
                .0
                .split_input
                .get()
                .map(|input| parameter.value(input))
                .ok_or_else(|| evaluation("split handle parameter outside a handle")),
            CalendarCellParam(parameter) => self
                .0
                .calendar_input
                .get()
                .map(|cell| parameter.read(cell))
                .ok_or_else(|| evaluation("calendar cell parameter outside a DayCell")),
            ListSectionParam(parameter) => self
                .0
                .section_input
                .borrow()
                .as_ref()
                .map(|input| parameter.read(input))
                .ok_or_else(|| evaluation("section parameter outside a SectionHeader")),
            ComboOptionParam(parameter) => self
                .0
                .combo_option_input
                .borrow()
                .as_ref()
                .map(|input| parameter.read(input))
                .ok_or_else(|| evaluation("option parameter outside a choice template")),
            Unary(operator, operand) => {
                let value = self.evaluate(operand, args)?;
                match (operator, value) {
                    (UnaryOperator::Not, Value::Bool(v)) => Ok(Value::Bool(!v)),
                    (UnaryOperator::Negate, Value::Int(v)) => Ok(Value::Int(v.wrapping_neg())),
                    (UnaryOperator::Negate, Value::Float(v)) => Ok(Value::Float(-v)),
                    (UnaryOperator::Negate, Value::Length(Length(v))) => {
                        Ok(Value::Length(Length(-v)))
                    }
                    _ => Err(evaluation("invalid unary operand")),
                }
            }
            Concat(parts) => {
                enum Fragment<'a> {
                    Static(&'a str),
                    Owned(String),
                    Shared(Rc<Value>),
                }
                impl AsRef<str> for Fragment<'_> {
                    fn as_ref(&self) -> &str {
                        match self {
                            Self::Static(text) => text,
                            Self::Owned(text) => text,
                            Self::Shared(value) => match value.as_ref() {
                                Value::String(text) => text,
                                _ => {
                                    unreachable!("string type checked when preparing the fragment")
                                }
                            },
                        }
                    }
                }

                let parts = parts
                    .iter()
                    .map(|part| match part {
                        crate::TextPart::Static(text) => Ok(Fragment::Static(text.as_ref())),
                        crate::TextPart::Dynamic(expression) => {
                            let Some(value) = self.borrow_text_argument(expression)? else {
                                return match self.evaluate(expression, args)? {
                                    Value::String(text) => Ok(Fragment::Owned(text)),
                                    _ => Err(evaluation("string concatenation requires strings")),
                                };
                            };
                            if !matches!(value.as_ref(), Value::String(_)) {
                                return Err(evaluation("string concatenation requires strings"));
                            }
                            Ok(Fragment::Shared(value))
                        }
                    })
                    .collect::<Result<Vec<_>>>()?;
                Ok(Value::String(xrack_runtime::concat_text(parts)))
            }
            Binary(operator, lhs, rhs) => {
                let left = self.evaluate(lhs, args)?;
                if (*operator == BinaryOperator::And && left == Value::Bool(false))
                    || (*operator == BinaryOperator::Or && left == Value::Bool(true))
                {
                    return Ok(left);
                }
                binary(self.program(), *operator, left, self.evaluate(rhs, args)?)
            }
            ModelLambda {
                model,
                method,
                body,
                fallback,
            } => {
                let mut locals = args.to_vec();
                let mut apply = |row| {
                    locals.truncate(args.len());
                    locals.push(row);
                    self.evaluate(body, &locals)
                };
                let model = model_value(self.evaluate(model, args)?);
                if method == "filter" {
                    let mut include = |row| apply(row).map(|result| result == Value::Bool(true));
                    return Ok(match model {
                        Value::IntModel(rows) => {
                            Value::IntModel(rows.try_filter_rows(|row| include(Value::Int(row)))?)
                        }
                        Value::DateModel(rows) => {
                            Value::DateModel(rows.try_filter_rows(|row| include(Value::Date(row)))?)
                        }
                        Value::StringModel(rows) => Value::StringModel(
                            rows.try_filter_rows(|row| include(Value::String(row)))?,
                        ),
                        Value::RecordList(list) => {
                            let (name, rows) = list.into_model();
                            Value::RecordList(xrack_runtime::RecordList::from_model(
                                name,
                                rows.try_filter_rows(|row| include(Value::Record(row)))?,
                            ))
                        }
                        Value::Hit3DList(rows) => Value::Hit3DList(
                            rows.try_filter_rows(|row| include(Value::Hit3D(row)))?,
                        ),
                        Value::PhysicsHit3DList(rows) => Value::PhysicsHit3DList(
                            rows.try_filter_rows(|row| include(Value::PhysicsHit3D(row)))?,
                        ),
                        Value::PhysicsContact3DList(rows) => Value::PhysicsContact3DList(
                            rows.try_filter_rows(|row| include(Value::PhysicsContact3D(row)))?,
                        ),
                        _ => return Err(evaluation("filter requires a model")),
                    });
                }
                let mut result = match method.as_str() {
                    "any" => Value::Bool(false),
                    "all" => Value::Bool(true),
                    "find-index" => Value::Int(-1),
                    _ => self.evaluate(
                        fallback
                            .as_ref()
                            .ok_or_else(|| evaluation("missing lambda default"))?,
                        args,
                    )?,
                };
                for (index, row) in Self::model_items(model)?.enumerate() {
                    let value = apply(row.clone())?;
                    match method.as_str() {
                        "any" if value == Value::Bool(true) => return Ok(value),
                        "all" if value == Value::Bool(false) => return Ok(value),
                        "find-index" if value == Value::Bool(true) => {
                            return Ok(Value::Int(index as i64));
                        }
                        "find" if value == Value::Bool(true) => return Ok(row),
                        "sum" => {
                            result = binary(self.program(), BinaryOperator::Add, result, value)?
                        }
                        _ => {}
                    }
                }
                Ok(result)
            }
            EnumMatch {
                name,
                subject,
                cases,
            } => {
                let value = self.evaluate(subject, args)?;
                self.program().validate_host_value(
                    &ValueType::Record(name.clone()),
                    &value,
                    "match scrutinee",
                )?;
                let Value::Record(record) = value else {
                    return Err(evaluation("enum match requires a record value"));
                };
                let case = crate::host::enum_index(&record)
                    .and_then(|index| cases.get(index))
                    .ok_or_else(|| evaluation("invalid enum variant discriminant"))?;
                if case.fields.is_empty() {
                    return self.evaluate(&case.result, args);
                }
                let mut locals = Vec::with_capacity(args.len() + case.fields.len());
                locals.extend_from_slice(args);
                for field in &case.fields {
                    let value = record
                        .field(field)
                        .ok_or_else(|| evaluation("missing enum payload value"))?;
                    locals.push(value.clone());
                }
                self.evaluate(&case.result, &locals)
            }
            MatchEnum(discriminant, arms) => {
                let Value::Int(discriminant) = self.evaluate(discriminant, args)? else {
                    return Err(evaluation("enum discriminant must be an int"));
                };
                let arm = usize::try_from(discriminant)
                    .ok()
                    .and_then(|index| arms.get(index))
                    .ok_or_else(|| evaluation("invalid enum variant discriminant"))?;
                self.evaluate(arm, args)
            }
            Select(condition, yes, no) => match self.evaluate(condition, args)? {
                Value::Bool(true) => self.evaluate(yes, args),
                Value::Bool(false) => self.evaluate(no, args),
                _ => Err(evaluation("invalid condition")),
            },
            Cast(input) => match self.evaluate(input, args)? {
                Value::Int(v) => Ok(Value::Float(v as f64)),
                Value::Percent(v) => Ok(Value::Float(v.0)),
                _ => Err(evaluation("invalid cast operand")),
            },
            MathFunction(kind, inputs) => math_function(*kind, &self.arguments(inputs, args)?),
            SpatialFinite(axes, point) => {
                let p = self.spatial_coordinates(point, args)?;
                Ok(Value::Bool(axes.iter().all(|&axis| p[axis].is_finite())))
            }
            SpatialNorm(axes, point, origin) => {
                let mut components = self.spatial_coordinates(point, args)?;
                if let Some(origin) = origin {
                    let offset = self.spatial_coordinates(origin, args)?;
                    for &axis in *axes {
                        components[axis] -= offset[axis];
                    }
                }
                let mut norm = components[axes[0]];
                for &axis in &axes[1..] {
                    norm = norm.hypot(components[axis]);
                }
                Ok(Value::Float(norm))
            }
            SpatialBatch {
                rows,
                field,
                empty,
                inputs,
            } => {
                let Value::RecordList(rows) = self.evaluate(rows, args)? else {
                    return Err(evaluation("expected agent records"));
                };
                let centers = rows
                    .into_snapshot()
                    .1
                    .into_iter()
                    .map(|row| match row.field(field) {
                        Some(Value::Point3D(point)) => Ok(*point),
                        _ => Err(evaluation("invalid agent point field")),
                    })
                    .collect::<Result<Vec<_>>>()?;
                if centers.is_empty() {
                    return Ok(Value::Int(0));
                }
                let inputs = self.arguments(inputs, args)?;
                let [
                    Value::PhysicsWorld3D(world),
                    Value::Vector3D(axis),
                    probe,
                    Value::Int(mask),
                    Value::Int(ignore),
                    Value::Bool(sensors),
                ] = inputs.as_slice()
                else {
                    return Err(evaluation("invalid agent query inputs"));
                };
                let filter = xrack_runtime::PhysicsQueryFilter3D::new(*mask, *ignore, *sensors);
                Ok(Value::Int(match probe {
                    Value::Float(distance) => {
                        world.agent_ray_count(&centers, *axis, *distance, filter, *empty)
                    }
                    Value::RecordList(rows) => {
                        let collider = xrack_runtime::PhysicsCollider3D::from_records_with_meshes(
                            rows,
                            |key| self.program().scene_assets.meshes.get(key).cloned(),
                        );
                        world.agent_overlap_count(&centers, *axis, collider, filter, *empty)
                    }
                    _ => return Err(evaluation("invalid agent query probe")),
                }))
            }
            PhysicsHitOr(hit, fallback) => {
                let Value::PhysicsHit3D(hit) = self.evaluate(hit, args)? else {
                    return Err(evaluation("expected a physics hit"));
                };
                if hit.body == 0 {
                    self.evaluate(fallback, args)
                } else {
                    Ok(Value::PhysicsHit3D(hit))
                }
            }
            PhysicsFunction(kind, inputs, limit) => physics_function(
                *kind,
                &self.arguments(inputs, args)?,
                *limit,
                self.program(),
                &self.0.binding_lifetime,
            ),
            GeometryFunction(kind, inputs) => geometry_function(
                *kind,
                &self.arguments(inputs, args)?,
                self.program(),
                &self.0.binding_lifetime,
            ),
            StringFunction(kind, inputs) => {
                let mut owned = [None, None, None];
                let mut shared = [None, None, None];
                let mut refs = [&Value::Bool(false); 3];
                if inputs.len() > refs.len() {
                    return Err(evaluation("invalid string function arity"));
                }
                for (index, input) in inputs.iter().enumerate() {
                    if let Some(value) = self.borrow_text_argument(input)? {
                        shared[index] = Some(value);
                    } else {
                        owned[index] = Some(self.evaluate(input, args)?);
                    }
                }
                for index in 0..inputs.len() {
                    refs[index] = shared[index]
                        .as_deref()
                        .or(owned[index].as_ref())
                        .unwrap_or(&Value::Bool(false));
                }
                string_function(*kind, &refs[..inputs.len()])
            }
            SceneMeasurePath(scene, points) => {
                use xrack_runtime::scene3d::{MeasurePoint3D, measure_path};
                let (Value::SceneObjects(scene), Value::RecordList(rows)) =
                    (self.evaluate(scene, args)?, self.evaluate(points, args)?)
                else {
                    return Err(evaluation("invalid scene measurement path"));
                };
                let measured = measure_path(
                    &scene,
                    rows.model(),
                    |row| match (
                        row.field("follow"),
                        row.field("position"),
                        row.field("anchor"),
                    ) {
                        (Some(Value::Bool(true)), _, Some(Value::SurfaceAnchor3D(anchor))) => {
                            MeasurePoint3D::Surface(anchor.clone())
                        }
                        (Some(Value::Bool(false)), Some(Value::Point3D(point)), _) => {
                            MeasurePoint3D::Fixed(*point)
                        }
                        _ => MeasurePoint3D::Surface(Default::default()),
                    },
                    |row, measured| {
                        row.with_overrides(vec![
                            ("position", Value::Point3D(measured.position)),
                            ("valid", Value::Bool(measured.valid)),
                            ("segment", Value::Float(measured.segment)),
                            ("distance", Value::Float(measured.distance)),
                        ])
                    },
                );
                Ok(Value::RecordList(xrack_runtime::RecordList::from_model(
                    rows.name(),
                    measured,
                )))
            }
            ModelProjection {
                model,
                field,
                option,
                filter,
                exact,
            } => {
                let Value::RecordList(rows) = self.evaluate(model, args)? else {
                    return Err(evaluation("model projection requires a record model"));
                };
                fn read_field<'a>(
                    row: &'a xrack_runtime::RecordValue,
                    field: &[String],
                ) -> Option<&'a str> {
                    match row.field_path(field) {
                        Some(Value::String(text)) => Some(text.as_str()),
                        _ => None,
                    }
                }
                let projected = match self.evaluate(option, args)? {
                    Value::String(query) if *filter => {
                        if *exact {
                            let path = field.clone();
                            rows.model()
                                .lookup_text(&field.join("."), &query, move |row| {
                                    read_field(row, &path)
                                })
                        } else {
                            let path = field.clone();
                            rows.model()
                                .filter_text_indexed(&field.join("."), &query, move |row| {
                                    read_field(row, &path)
                                })
                        }
                    }
                    Value::Bool(descending) if !*filter => {
                        let model = rows.model();
                        if model
                            .inspect_rows(0, 1, |row| read_field(row, field).is_some())
                            .1
                            == [true]
                        {
                            let path = field.clone();
                            return Ok(Value::RecordList(xrack_runtime::RecordList::from_model(
                                rows.name(),
                                model.sorted_text_indexed(
                                    &field.join("."),
                                    descending,
                                    move |row| read_field(row, &path),
                                ),
                            )));
                        }
                        model.sorted(descending, |a, b| {
                            match (a.field_path(field), b.field_path(field)) {
                                (Some(Value::String(a)), Some(Value::String(b))) => a.cmp(b),
                                (Some(Value::Int(a)), Some(Value::Int(b))) => a.cmp(b),
                                _ => std::cmp::Ordering::Equal,
                            }
                        })
                    }
                    _ => return Err(evaluation("invalid model projection argument")),
                };
                Ok(Value::RecordList(xrack_runtime::RecordList::from_model(
                    rows.name(),
                    projected,
                )))
            }
            ModelCount(input) | ModelIsEmpty(input) => {
                let count = match self.evaluate(input, args)? {
                    Value::StringList(rows) => rows.len(),
                    Value::StringModel(rows) => rows.into_len(),
                    Value::IntList(rows) => rows.len(),
                    Value::IntModel(rows) => rows.into_len(),
                    Value::InstanceTable3D(table) => table.len(),
                    Value::Hit3DList(rows) => rows.into_len(),
                    Value::PhysicsContact3DList(rows) => rows.into_len(),
                    Value::PhysicsHit3DList(rows) => rows.into_len(),
                    Value::DateList(rows) => rows.len(),
                    Value::DateModel(rows) => rows.into_len(),
                    Value::RecordList(rows) => rows.into_model().1.into_len(),
                    _ => return Err(evaluation("model count requires a model")),
                };
                Ok(if matches!(expression.as_ref(), ModelIsEmpty(_)) {
                    Value::Bool(count == 0)
                } else {
                    Value::Int(count as i64)
                })
            }
            ModelSumPrefix {
                model,
                field,
                end,
                sign,
            } => {
                let (Value::RecordList(rows), Value::Int(end), Value::Int(sign)) = (
                    self.evaluate(model, args)?,
                    self.evaluate(end, args)?,
                    self.evaluate(sign, args)?,
                ) else {
                    return Err(evaluation("invalid model sum arguments"));
                };
                Ok(Value::Float(rows.model().sum_prefix(end, sign, |row| {
                    field.read(row, |rows, path| {
                        rows.model()
                            .sum_prefix(i64::MAX, sign, |item| model_number(item, path))
                    })
                })))
            }
            ModelNumericBound {
                model,
                field,
                fallback,
                upper,
            } => {
                let (Value::RecordList(rows), Value::Float(fallback), Value::Bool(upper)) = (
                    self.evaluate(model, args)?,
                    self.evaluate(fallback, args)?,
                    self.evaluate(upper, args)?,
                ) else {
                    return Err(evaluation("invalid model bound arguments"));
                };
                let bound = rows.model().numeric_bound(upper, |row| {
                    field.read(row, |rows, path| {
                        rows.model()
                            .numeric_bound(upper, |item| model_number(item, path))
                    })
                });
                Ok(Value::Float(if bound.is_finite() {
                    bound
                } else {
                    fallback
                }))
            }
            ModelNearestIndex(model, field, target) => {
                let (Value::RecordList(rows), Value::Float(target)) =
                    (self.evaluate(model, args)?, self.evaluate(target, args)?)
                else {
                    return Err(evaluation("invalid model nearest index arguments"));
                };
                Ok(Value::Int(rows.model().nearest_index(target, |row| {
                    field.read(row, |_, _| f64::NAN)
                })))
            }
            ModelIndexOf {
                model,
                field,
                indexed_path,
                key,
                fallback,
            } => {
                let (Value::RecordList(rows), Value::String(key)) =
                    (self.evaluate(model, args)?, self.evaluate(key, args)?)
                else {
                    return Err(evaluation("invalid model index arguments"));
                };
                let index = if let Some(path) = indexed_path {
                    let field = Rc::clone(field);
                    rows.model().first_text_index(path, &key, move |row| {
                        match row.field_path(&field) {
                            Some(Value::String(text)) => Some(text.as_str()),
                            _ => None,
                        }
                    })
                } else {
                    rows.model().first_index(|row| {
                        matches!(row.field_path(field), Some(Value::String(text)) if text == &key)
                    })
                };
                if let Some(fallback) = fallback {
                    match self.program().record_at(rows, index)? {
                        Some(row) => Ok(Value::Record(row)),
                        None => self.evaluate(fallback, args),
                    }
                } else {
                    Ok(Value::Int(index))
                }
            }
            ModelAt(model, index, fallback) => {
                let model = self.evaluate(model, args)?;
                let Value::Int(index) = self.evaluate(index, args)? else {
                    return Err(evaluation("model row index requires an int"));
                };
                let row = match model {
                    Value::StringList(rows) => usize::try_from(index)
                        .ok()
                        .and_then(|index| rows.get(index))
                        .cloned()
                        .map(Value::String),
                    Value::StringModel(rows) => rows.into_row_at(index).map(Value::String),
                    Value::IntList(rows) => usize::try_from(index)
                        .ok()
                        .and_then(|index| rows.get(index))
                        .copied()
                        .map(Value::Int),
                    Value::IntModel(rows) => rows.into_row_at(index).map(Value::Int),
                    Value::DateList(rows) => usize::try_from(index)
                        .ok()
                        .and_then(|index| rows.get(index))
                        .copied()
                        .map(Value::Date),
                    Value::DateModel(rows) => rows.into_row_at(index).map(Value::Date),
                    Value::InstanceTable3D(table) => table.row_at(index).map(Value::Instance3D),
                    Value::Hit3DList(rows) => rows.into_row_at(index).map(Value::Hit3D),
                    Value::PhysicsContact3DList(rows) => {
                        rows.into_row_at(index).map(Value::PhysicsContact3D)
                    }
                    Value::PhysicsHit3DList(rows) => {
                        rows.into_row_at(index).map(Value::PhysicsHit3D)
                    }
                    Value::RecordList(rows) => {
                        self.program().record_at(rows, index)?.map(Value::Record)
                    }
                    _ => return Err(evaluation("model row requires a model")),
                };
                row.map_or_else(|| self.evaluate(fallback, args), Ok)
            }
            ColorFunction(kind, inputs) => color_function(*kind, &self.arguments(inputs, args)?),
            Locale => Ok(Value::String(
                self.0.locale.locale(self.0.program.translations.as_deref()),
            )),
            SystemAppearance(property) => {
                use xrack_syntax::builtins::SystemAppearanceProperty::*;
                let appearance = &self.0.system_appearance;
                Ok(match property {
                    ColorScheme => Value::ColorScheme(appearance.color_scheme()),
                    LayoutDirection => Value::LayoutDirection(appearance.layout_direction()),
                    IncreasedContrast => Value::Bool(appearance.increased_contrast()),
                    ReduceMotion => Value::Bool(appearance.reduce_motion()),
                })
            }
            FormatNumber(input, decimals) => {
                let input = self.evaluate(input, args)?;
                let Value::Int(decimals) = self.evaluate(decimals, args)? else {
                    return Err(evaluation("number format precision requires an int"));
                };
                let locale = &self.0.locale;
                let catalog = self.0.program.translations.as_deref();
                let text = match input {
                    Value::Int(value) => locale.format_number_int(catalog, value, decimals),
                    Value::Float(value) => locale.format_number_float(catalog, value, decimals),
                    _ => return Err(evaluation("number format requires an int or float")),
                };
                Ok(Value::String(text))
            }
            ParseNumber(input, fallback) => {
                let Value::String(input) = self.evaluate(input, args)? else {
                    return Err(evaluation("number parsing requires a string"));
                };
                let Value::Float(fallback) = self.evaluate(fallback, args)? else {
                    return Err(evaluation("number parsing fallback requires a float"));
                };
                Ok(Value::Float(self.0.locale.parse_number(
                    self.0.program.translations.as_deref(),
                    &input,
                    fallback,
                )))
            }
            FormatFixed(input, precision) => {
                Ok(Value::String(match self.evaluate(input, args)? {
                    Value::Int(value) => xrack_runtime::format_fixed_int(value, *precision),
                    Value::Float(value) => xrack_runtime::format_fixed_float(value, *precision),
                    _ => return Err(evaluation("fixed precision requires an int or float")),
                }))
            }
            Round(input) => match self.evaluate(input, args)? {
                Value::Float(value) => Ok(Value::Int(xrack_runtime::round_to_int(value))),
                _ => Err(evaluation("round requires a float operand")),
            },
            Stringify(input) => Ok(Value::String(match self.evaluate(input, args)? {
                Value::Int(v) => v.to_string(),
                Value::Float(v) => v.to_string(),
                Value::Bool(v) => v.to_string(),
                Value::Date(v) => v.to_string(),
                Value::Time(v) => v.to_string(),
                _ => return Err(evaluation("invalid stringify operand")),
            })),
            SolidBrush(input) => match self.evaluate(input, args)? {
                Value::Color(color) => Ok(Value::Brush(Brush::Solid(color))),
                _ => Err(evaluation("invalid brush operand")),
            },
            Gradient {
                angle,
                stops,
                cache,
            } => {
                let build = || {
                    let angle_degrees = angle
                        .as_ref()
                        .map(|angle| match self.evaluate(angle, args)? {
                            Value::Float(degrees) => Ok(degrees),
                            _ => Err(evaluation("invalid gradient angle")),
                        })
                        .transpose()?;
                    let stops = stops
                        .iter()
                        .map(|(color, offset)| {
                            let Value::Color(color) = self.evaluate(color, args)? else {
                                return Err(evaluation("invalid gradient stop color"));
                            };
                            let Value::Float(offset) = self.evaluate(offset, args)? else {
                                return Err(evaluation("invalid gradient stop offset"));
                            };
                            Ok(GradientStop { color, offset })
                        })
                        .collect::<Result<Vec<_>>>()?
                        .into();
                    let brush = if let Some(angle_degrees) = angle_degrees {
                        Brush::Linear {
                            angle_degrees,
                            stops,
                        }
                    } else {
                        Brush::Radial { stops }
                    };
                    Ok(Value::Brush(brush))
                };
                if let Some(cache) = cache {
                    cache.get_or_init(build).clone()
                } else {
                    build()
                }
            }
            StateSelect(index) => self.select_state(*index).map(Value::Int),
            Translate { id, arguments } => {
                use xrack_runtime::TranslationValue;
                let catalog = self
                    .0
                    .program
                    .translations
                    .as_ref()
                    .ok_or_else(|| evaluation("missing translation catalog"))?;
                let args = arguments
                    .iter()
                    .map(|(name, expr)| {
                        let value = match self.evaluate(expr, args)? {
                            Value::Int(value) => TranslationValue::from(value),
                            Value::Float(value) => TranslationValue::from(value),
                            Value::String(value) => TranslationValue::from(value),
                            _ => return Err(evaluation("invalid translation argument")),
                        };
                        Ok((name.as_str(), value))
                    })
                    .collect::<Result<Vec<_>>>()?;
                Ok(Value::String(catalog.translate(&self.0.locale, id, &args)))
            }
            Record {
                name,
                layout,
                values,
            } => {
                let fields = self.arguments(values, args)?;
                layout
                    .build(name.clone(), fields)
                    .map(Value::Record)
                    .ok_or_else(|| evaluation("record field count mismatch"))
            }
            RecordUpdate { fields, base } => {
                let values = fields
                    .iter()
                    .map(|(field, expr)| Ok((field.as_str(), self.evaluate(expr, args)?)))
                    .collect::<Result<Vec<_>>>()?;
                let Value::Record(base) = self.evaluate(base, args)? else {
                    return Err(evaluation("record update requires a record base"));
                };
                Ok(Value::Record(base.with_overrides(values)))
            }
            RecordArray(name, items) => {
                let mut rows = Vec::with_capacity(items.len());
                let mut invalid_row = false;
                for item in items {
                    match self.evaluate(item, args)? {
                        Value::Record(row) if row.name() == name.as_ref() => rows.push(row),
                        _ => invalid_row = true,
                    }
                }
                // Evaluate later operands even if an earlier item has the wrong type.
                if invalid_row {
                    return Err(evaluation("invalid record list item"));
                }
                Ok(Value::RecordList(xrack_runtime::RecordList::new(
                    name.clone(),
                    rows,
                )))
            }
            ActionGroupRead(target) => self.action_group_value(target),
            MeshLoaderRead(target, field, placement) => {
                let loader = self.mesh_loader(target);
                Ok(match field.as_str() {
                    "asset" => loader.asset().into(),
                    "bounds" => loader.bounds().into(),
                    "scene-model" | "world-bounds" => {
                        let placement = placement
                            .as_deref()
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
            NativeDialogRead(target, field) => self.native_dialog_read(target, *field),
            WindowRead(metric) => Ok(self.0.window.get(*metric).into()),
            WindowGeometryRead(xrack_runtime::WindowGeometryProperty::KeyboardVisible) => {
                Ok(self.0.window.keyboard_visible().into())
            }
            WindowGeometryRead(property) => Ok(self.0.window.geometry_length(*property).into()),
            WindowApplicationState => Ok(self.0.window.application_state().into()),
            HoverRead(target, read) => {
                let (owner, element) = self.element_owner(target)?;
                Ok(read.read(&owner.hover_handle(element)))
            }
            GestureRead(target, read) => {
                let (owner, element) = self.element_owner(target)?;
                Ok(owner.0.gestures.read(&element.key, *read))
            }
            PointerRead(target, read) => {
                let (owner, element) = self.element_owner(target)?;
                Ok(read.read(&owner.pointer_handle(element)))
            }
            PointerButtons(items) => {
                let buttons = self
                    .arguments(items, args)?
                    .into_iter()
                    .map(|value| match value {
                        Value::PointerButton(button) => Ok(button),
                        _ => Err(evaluation("expected a pointer button")),
                    })
                    .collect::<Result<xrack_runtime::PointerButtons>>()?;
                Ok(Value::PointerButtons(buttons))
            }
            TextSelectionRead(member) => {
                let handle = self.focus_handle(&member.owner)?;
                Ok(match member.name.as_str() {
                    "cursor-offset" => Value::Int(handle.cursor_offset()),
                    "selection-start-offset" => Value::Int(handle.selection_start_offset()),
                    "selection-end-offset" => Value::Int(handle.selection_end_offset()),
                    "selected-text" => Value::String(handle.selected_text()),
                    _ => return Err(evaluation("invalid text selection property")),
                })
            }
            TextCommandAvailable(member) => {
                let handle = self.focus_handle(&member.owner)?;
                Ok(Value::Bool(match member.name.as_str() {
                    "can-undo" => handle.can_undo(),
                    "can-redo" => handle.can_redo(),
                    "can-cut" => handle.can_cut(),
                    "can-copy" => handle.can_copy(),
                    _ => return Err(evaluation("invalid text command property")),
                }))
            }
            FocusRead(target, within) => {
                let handle = self.focus_handle(target)?;
                Ok(Value::Bool(if *within {
                    handle.focus_within()
                } else {
                    handle.has_focus()
                }))
            }
            GameClockTick(target) => self.game_clock_tick(target).map(Value::Int),
            Area2DRead(target, property) => {
                let mounts = self.0.binding_lifetime.item_mounts();
                Ok(match property.as_str() {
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
            GameActionRead(target, method, operands) => {
                let handle = self.focus_handle(target)?;
                let inputs = self.arguments(operands, args)?;
                match (method.as_str(), inputs.as_slice()) {
                    ("action-pressed", [Value::String(action)]) => {
                        Ok(handle.action_pressed(action).into())
                    }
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
            ComboPopupRead(target, open) => {
                let handle = self
                    .0
                    .combo_popups
                    .get(target)
                    .ok_or_else(|| evaluation("missing ComboBox popup target"))?;
                Ok(if *open {
                    Value::Bool(handle.popup_open())
                } else {
                    Value::Int(handle.highlighted_index())
                })
            }
            ButtonChecked(target) => self.read_button_checked(target).map(Value::Bool),
            RadioChecked { target, group } => self.radio_checked(target, group).map(Value::Bool),
            NavigationActive { target, group } => {
                self.navigation_active(target, group).map(Value::Bool)
            }
            NavigationCount(group) => {
                let (owner, group) = self.element_owner(group)?;
                let count = if let Some(page) = group.children.first()
                    && let Some(repeat) = &page.repeat
                {
                    if repeat.empty {
                        0
                    } else {
                        owner
                            .repeat_state(page)
                            .row_model(&owner, repeat)?
                            .row_count()
                            .min(4096)
                    }
                } else {
                    group.children.len()
                };
                Ok(Value::Int(count as i64))
            }
            NavigationIndex(group) => {
                let (owner, group) = self.element_owner(group)?;
                Ok(Value::Int(
                    owner
                        .navigation_choice(group)?
                        .map_or(-1, |index| index as i64),
                ))
            }
            ToggleStateRead(member) => {
                let (owner, control) = self.element_owner(&member.owner)?;
                let state = owner.toggle_check_state(control)?;
                Ok(if member.name == "checked" {
                    Value::Bool(state == xrack_runtime::CheckState::Checked)
                } else {
                    Value::CheckState(state)
                })
            }
            NumericValueRead(member) => {
                let (owner, control) = self.element_owner(&member.owner)?;
                Ok(owner
                    .control_value(control, &member.name)?
                    .unwrap_or_else(|| {
                        if matches!(control.visual, Visual::Builtin(ItemKind::SpinBox)) {
                            Value::Int(0)
                        } else {
                            Value::Float(0.0)
                        }
                    }))
            }
            RangePositionRead(member) => self.read_range_position(member).map(Value::Float),
            ComboStateRead(member, fallback) => self.read_combo_state(member, fallback),
            ButtonPressed(target) => {
                let (owner, element) = self.element_owner(target)?;
                let handle = owner
                    .0
                    .button_presses
                    .get(&element.key)
                    .ok_or_else(|| evaluation("missing button press state"))?;
                Ok(Value::Bool(handle.pressed()))
            }
            RecordField(input, name) => {
                // Ordinary visual repeats have no mounted delegate or event
                // inputs to re-resolve. Keep whole-record reads for nested or
                // mutable values, just as the generated host does.
                if let RowParam(parameter) = input.as_ref()
                    && let Some(row) = self.0.row.as_ref()
                    && !row.mounted
                    && !row.sampled
                    && row.item == *parameter
                {
                    fn field<'a>(item: &'a Value, name: &str) -> Option<&'a Value> {
                        let Value::Record(record) = item else {
                            return None;
                        };
                        record.field(name)
                    }
                    let scalar = row.context.project_field(
                        name,
                        |item| match field(item, name) {
                            Some(
                                v @ (Value::Int(_)
                                | Value::Float(_)
                                | Value::Bool(_)
                                | Value::Color(_)
                                | Value::Length(_)
                                | Value::String(_)),
                            ) => Some(v.clone()),
                            _ => None,
                        },
                        |a, b, name| match (field(a, name), field(b, name)) {
                            (Some(Value::Float(a)), Some(Value::Float(b))) => {
                                a.to_bits() != b.to_bits()
                            }
                            (Some(Value::Length(a)), Some(Value::Length(b))) => {
                                a.0.to_bits() != b.0.to_bits()
                            }
                            (Some(Value::Int(a)), Some(Value::Int(b))) => a != b,
                            (Some(Value::String(a)), Some(Value::String(b))) => a != b,
                            (Some(Value::Bool(a)), Some(Value::Bool(b))) => a != b,
                            (Some(Value::Color(a)), Some(Value::Color(b))) => a != b,
                            _ => true,
                        },
                    );
                    if let Some(value) = scalar {
                        return Ok(value);
                    }
                }
                let value = match self.evaluate(input, args)? {
                    Value::Record(record) => record.field(name).cloned(),
                    _ => None,
                };
                value.ok_or_else(|| evaluation(format!("unknown record field {name}")))
            }
            BuiltinField(input, field) => field
                .read(self.evaluate(input, args)?)
                .ok_or_else(|| evaluation("invalid built-in field operand")),
            MakeWalkResult3D([position, crossings]) => {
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
            MakeDate([year, month, day]) => Ok(Value::Date(xrack_runtime::Date {
                year: self.int_argument(year, args)?,
                month: self.int_argument(month, args)?,
                day: self.int_argument(day, args)?,
            })),
            DateIsValid(date) => Ok(Value::Bool(self.date_argument(date, args)?.valid())),
            DateWeekday(date) => Ok(Value::Int(
                self.date_argument(date, args)?.weekday().unwrap_or(0),
            )),
            DateMonths(from, to) => {
                let from = self.date_argument(from, args)?;
                let to = self.date_argument(to, args)?;
                Ok(Value::DateModel(from.months_through(to)))
            }
            DateMonthIndex(from, to, date) => {
                let from = self.date_argument(from, args)?;
                let to = self.date_argument(to, args)?;
                let date = self.date_argument(date, args)?;
                Ok(Value::Int(from.month_index(to, date)))
            }
            DateParseIso(text, fallback) => {
                let Value::String(text) = self.evaluate(text, args)? else {
                    return Err(evaluation("date parsing requires a string"));
                };
                xrack_runtime::Date::parse_iso(&text).map_or_else(
                    || self.evaluate(fallback, args),
                    |date| Ok(Value::Date(date)),
                )
            }
            DateIsSelectable(inputs) => {
                let inputs = self
                    .arguments(inputs, args)?
                    .into_iter()
                    .map(model_value)
                    .collect::<Vec<_>>();
                let [
                    Value::Date(date),
                    Value::Date(minimum),
                    Value::Date(maximum),
                    Value::IntModel(weekdays),
                    Value::DateModel(dates),
                ] = inputs.as_slice()
                else {
                    return Err(evaluation(
                        "date constraints require dates and weekday and date models",
                    ));
                };
                Ok(Value::Bool(
                    date.is_selectable(*minimum, *maximum, weekdays, dates),
                ))
            }
            DateAddDays(date, offset, fallback) | DateAddMonths(date, offset, fallback) => {
                let date = self.date_argument(date, args)?;
                let offset = self.int_argument(offset, args)?;
                let shifted = if matches!(expression.as_ref(), DateAddDays(..)) {
                    date.add_days(offset)
                } else {
                    date.add_months_clamped(offset)
                };
                match shifted {
                    Some(date) => Ok(Value::Date(date)),
                    None => self.evaluate(fallback, args),
                }
            }
            TimeParseIso(text, fallback) => {
                let Value::String(text) = self.evaluate(text, args)? else {
                    return Err(evaluation("time parsing requires a string"));
                };
                xrack_runtime::Time::parse_iso(&text).map_or_else(
                    || self.evaluate(fallback, args),
                    |time| Ok(Value::Time(time)),
                )
            }
            TimeIsValidIso(text) => {
                let Value::String(text) = self.evaluate(text, args)? else {
                    return Err(evaluation("time validation requires a string"));
                };
                Ok(Value::Bool(xrack_runtime::Time::parse_iso(&text).is_some()))
            }
            TimeFormatIso(time, show_seconds) => {
                let (Value::Time(time), Value::Bool(show_seconds)) = (
                    self.evaluate(time, args)?,
                    self.evaluate(show_seconds, args)?,
                ) else {
                    return Err(evaluation("time formatting requires a Time and a boolean"));
                };
                Ok(Value::String(time.format_iso(show_seconds)))
            }
            TimeInRange(time, minimum, maximum) => {
                let (Value::Time(time), Value::Time(minimum), Value::Time(maximum)) = (
                    self.evaluate(time, args)?,
                    self.evaluate(minimum, args)?,
                    self.evaluate(maximum, args)?,
                ) else {
                    return Err(evaluation("time bounds require Time values"));
                };
                Ok(Value::Bool(time.in_range(minimum, maximum)))
            }
            MakeTime([hour, minute, second]) => Ok(Value::Time(
                xrack_runtime::Time {
                    hour: self.int_argument(hour, args)?,
                    minute: self.int_argument(minute, args)?,
                    second: self.int_argument(second, args)?,
                }
                .normalized(),
            )),
            MakeFont(fields) => {
                let values = self.arguments(fields, args)?;
                let [
                    Value::String(family),
                    Value::Length(size),
                    Value::Int(weight),
                    Value::Bool(italic),
                ] = values.as_slice()
                else {
                    return Err(evaluation("invalid font constructor arguments"));
                };
                Ok(Value::Font(xrack_runtime::Font {
                    family: family.clone(),
                    size: *size,
                    weight: *weight,
                    italic: *italic,
                }))
            }
            Hit3DArray(items) => Ok(Value::Hit3DList(
                items
                    .iter()
                    .map(|item| match self.evaluate(item, args)? {
                        Value::Hit3D(hit) => Ok(hit),
                        _ => Err(evaluation("hit list item requires hit3d")),
                    })
                    .collect::<Result<Vec<_>>>()?
                    .into(),
            )),
            PhysicsContact3DArray(items) => Ok(Value::PhysicsContact3DList(
                items
                    .iter()
                    .map(|item| match self.evaluate(item, args)? {
                        Value::PhysicsContact3D(contact) => Ok(contact),
                        _ => Err(evaluation(
                            "physics contact list item requires physicscontact3d",
                        )),
                    })
                    .collect::<Result<Vec<_>>>()?
                    .into(),
            )),
            PhysicsHit3DArray(items) => Ok(Value::PhysicsHit3DList(
                items
                    .iter()
                    .map(|item| match self.evaluate(item, args)? {
                        Value::PhysicsHit3D(contact) => Ok(contact),
                        _ => Err(evaluation("physics hit list item requires physicshit3d")),
                    })
                    .collect::<Result<Vec<_>>>()?
                    .into(),
            )),
            DateArray(items) => Ok(Value::DateModel(
                items
                    .iter()
                    .map(|item| self.date_argument(item, args))
                    .collect::<Result<Vec<_>>>()?
                    .into(),
            )),
            IntArray(items) => Ok(Value::IntModel(
                items
                    .iter()
                    .map(|item| self.int_argument(item, args))
                    .collect::<Result<Vec<_>>>()?
                    .into(),
            )),
            Array(items) => Ok(Value::StringModel(xrack_runtime::VecModel::from(
                self.arguments(items, args)?
                    .into_iter()
                    .map(|item| match item {
                        Value::String(text) => Ok(text),
                        _ => Err(evaluation("invalid string list item")),
                    })
                    .collect::<Result<Vec<_>>>()?,
            ))),
            Call(target, arguments, site) => self
                .call_with_operands(target, arguments, args, site)?
                .ok_or_else(|| evaluation("expression callback must return a value")),
        }
    }

    fn date_argument(&self, expression: &Expr, args: &[Value]) -> Result<xrack_runtime::Date> {
        match self.evaluate(expression, args)? {
            Value::Date(date) => Ok(date),
            _ => Err(evaluation("date argument requires a Date")),
        }
    }

    pub(super) fn int_argument(&self, expression: &Expr, args: &[Value]) -> Result<i64> {
        let Value::Int(value) = self.evaluate(expression, args)? else {
            return Err(evaluation("expected integer argument"));
        };
        Ok(value)
    }
}
