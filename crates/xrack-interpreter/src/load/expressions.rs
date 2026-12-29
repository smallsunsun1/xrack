//! Dispatch expressions while preserving hoisting and SSA value caching.
use super::{
    ColorFunction, GeometryFunction, Loader, MathFunction, Op, OperationKind, Parameter,
    PhysicsFunction, StackRead, StringFunction, Type, ValueRef, attribute, default_value, invalid,
    literal, member, operand, runtime, unsupported, value_kind, value_type,
};
use crate::{
    BinaryOperator, CallSite, Error, Expr, Expression, Member, ModelNumberField, Rc, Result,
    UnaryOperator, Value, VisualCacheGroup, gesture, pointer, tree,
};

impl<'m> Loader<'m> {
    pub(super) fn expression_arguments(
        &mut self,
        op: Op<'m>,
        parameters: &[Parameter],
    ) -> Result<Vec<Expr>> {
        (0..op.operand_count())
            .map(|index| self.expression(operand(op, index)?, parameters))
            .collect()
    }
    pub(super) fn expression(
        &mut self,
        value: ValueRef<'m>,
        parameters: &[Parameter],
    ) -> Result<Expr> {
        let key = (value, self.hoist_visual_subexpressions);
        if let Some(expression) = self.expressions.get(&key) {
            return Ok(expression.clone());
        }
        let op = value
            .defining_operation()
            .ok_or_else(|| Error::Invalid("value has no XR defining operation".into()))?;
        if self.hoist_visual_subexpressions
            && let Some(group) = VisualCacheGroup::for_subexpression(op)
        {
            // A planned subexpression already owns the full invariant graph.
            // Decode its operands without applying a second level of hoisting.
            self.hoist_visual_subexpressions = false;
            let expression = self.expression(value, parameters);
            self.hoist_visual_subexpressions = true;
            let expression = Rc::new(Expression::CachedVisual(
                self.visual_bindings.planned_slot(group),
                expression?,
            ));
            self.expressions.insert(key, expression.clone());
            return Ok(expression);
        }
        let ty = value_type(op, value)?;
        let argument = |this: &mut Self, index| this.expression(operand(op, index)?, parameters);
        let spelling = || attribute(op, "value");
        let expression = match op.kind() {
            OperationKind::Literal => Expression::Literal(literal(op, &ty, spelling()?)?),
            OperationKind::Read => self.decode_read(op)?,
            OperationKind::SceneViewQuery => self.decode_scene_view_query(op, parameters)?,
            OperationKind::TextQuery => {
                let target = attribute(op, "owner")?.to_owned();
                let name = spelling()?;
                let needs = xrack_syntax::text_query::requirements(name)
                    .ok_or_else(|| invalid(op, "unrecognized text query"))?;
                self.geometry_targets.insert(target.clone());
                *self.text_view_targets.entry(target.clone()).or_default() |= needs;
                Expression::TextQuery(
                    target,
                    name.to_owned(),
                    self.expression_arguments(op, parameters)?,
                )
            }
            OperationKind::Camera2DQuery => {
                let target = attribute(op, "owner")?.to_owned();
                self.geometry_targets.insert(target.clone());
                self.camera_2d_targets.insert(target.clone());
                Expression::Camera2DQuery(
                    target,
                    spelling()? == "map-to-world",
                    self.expression_arguments(op, parameters)?,
                )
            }
            OperationKind::Trigger3DRead => {
                let target = attribute(op, "owner")?.to_owned();
                self.geometry_targets.insert(target.clone());
                self.physics_body_targets.insert(target.clone());
                Expression::Trigger3DRead(target, spelling()?.into())
            }
            OperationKind::SpatialPoseQuery => {
                let target = attribute(op, "owner")?.to_owned();
                self.geometry_targets.insert(target.clone());
                self.spatial_pose_targets.insert(target.clone());
                Expression::SpatialPoseQuery(
                    target,
                    spelling()?.into(),
                    self.expression_arguments(op, parameters)?,
                )
            }
            OperationKind::GeometryRead => self.decode_geometry_read(op)?,
            OperationKind::ViewportRead | OperationKind::FlickMotionRead => {
                self.decode_viewport_read(op)?
            }
            OperationKind::CheckGroupRead => {
                Expression::Read(Member::new(attribute(op, "owner")?, "check-state"))
            }
            OperationKind::ActionGroupRead => {
                Expression::ActionGroupRead(attribute(op, "owner")?.into())
            }
            OperationKind::MeshLoaderRead => self.decode_mesh_loader_read(op, parameters)?,
            OperationKind::NativeDialogRead => self.decode_native_dialog_read(op)?,
            OperationKind::WindowRead => {
                let name = spelling()?;
                let metric = runtime::WindowMetric::parse(name)
                    .ok_or_else(|| invalid(op, format_args!("unknown window metric {name}")))?;
                Expression::WindowRead(metric)
            }
            OperationKind::WindowGeometryRead => Expression::WindowGeometryRead(
                runtime::WindowGeometryProperty::parse(spelling()?)
                    .ok_or_else(|| invalid(op, "unknown native window geometry property"))?,
            ),
            OperationKind::WindowApplicationState => Expression::WindowApplicationState,
            OperationKind::SwipeRead | OperationKind::ScaleRotateRead => {
                let name = spelling()?;
                let read = gesture::Metric::parse(op.kind(), name)
                    .ok_or_else(|| invalid(op, format_args!("unknown gesture metric {name}")))?;
                Expression::GestureRead(attribute(op, "owner")?.into(), read)
            }
            OperationKind::HoverRead => {
                let name = spelling()?;
                let read = pointer::HoverRead::parse(name)
                    .ok_or_else(|| invalid(op, format_args!("unknown hover property {name}")))?;
                Expression::HoverRead(attribute(op, "owner")?.into(), read)
            }
            OperationKind::TouchAreaRead => {
                let name = spelling()?;
                let read = pointer::Read::parse(name)
                    .ok_or_else(|| invalid(op, format_args!("unknown pointer property {name}")))?;
                Expression::PointerRead(attribute(op, "owner")?.into(), read)
            }
            OperationKind::TextCommandAvailable => {
                let member = member(op, "value")?;
                self.focus_targets.insert(member.owner.clone());
                self.text_command_targets.insert(member.owner.clone());
                Expression::TextCommandAvailable(member)
            }
            OperationKind::TextSelectionRead => {
                let member = member(op, "value")?;
                self.focus_targets.insert(member.owner.clone());
                self.text_selection_targets.insert(member.owner.clone());
                Expression::TextSelectionRead(member)
            }
            OperationKind::FocusRead => {
                let member = member(op, "value")?;
                self.focus_targets.insert(member.owner.clone());
                Expression::FocusRead(member)
            }
            OperationKind::Area2DRead => {
                let target = attribute(op, "owner")?;
                self.area_2d_targets.insert(target.into());
                Expression::Area2DRead(target.into(), spelling()?.into())
            }
            OperationKind::GameActionRead => {
                let owner = attribute(op, "owner")?;
                self.focus_targets.insert(owner.into());
                Expression::GameActionRead(
                    owner.into(),
                    spelling()?.into(),
                    self.expression_arguments(op, parameters)?,
                )
            }
            OperationKind::GameClockRead => {
                Expression::GameClockTick(attribute(op, "owner")?.to_owned())
            }
            OperationKind::ComboPopupRead => {
                let owner = attribute(op, "owner")?;
                self.combo_popup_targets.insert(owner.into());
                Expression::ComboPopupRead(owner.into(), spelling()? == "popup-open")
            }
            OperationKind::ButtonPressed => {
                let owner = attribute(op, "owner")?;
                self.button_press_targets.insert(owner.into());
                Expression::ButtonPressed(owner.into())
            }
            OperationKind::ButtonChecked => {
                Expression::ButtonChecked(attribute(op, "owner")?.into())
            }
            OperationKind::RadioChecked => Expression::RadioChecked {
                target: attribute(op, "owner")?.into(),
                group: spelling()?.into(),
            },
            OperationKind::NavigationCount => {
                Expression::NavigationCount(attribute(op, "owner")?.into())
            }
            OperationKind::NavigationIndex => {
                Expression::NavigationIndex(attribute(op, "owner")?.into())
            }
            OperationKind::NavigationActive => Expression::NavigationActive {
                target: attribute(op, "owner")?.into(),
                group: spelling()?.into(),
            },
            OperationKind::ToggleStateRead => Expression::ToggleStateRead(member(op, "value")?),
            OperationKind::NumericValueRead => Expression::NumericValueRead(member(op, "value")?),
            OperationKind::ComboStateRead => {
                let fallback = default_value(&self.records, &value_kind(op, value)?)
                    .map_err(|error| invalid(op, error))?;
                Expression::ComboStateRead(member(op, "value")?, fallback)
            }
            OperationKind::RangePositionRead => {
                let member = member(op, "value")?;
                self.range_position_targets.insert(member.owner.clone());
                Expression::RangePositionRead(member)
            }
            OperationKind::DynamicAction | OperationKind::DynamicRead => {
                self.decode_dynamic_action(op, parameters)?
            }
            OperationKind::LoaderExternalStatus => {
                Expression::LoaderExternalStatus(attribute(op, "owner")?.into(), argument(self, 0)?)
            }
            OperationKind::LoaderMounted => {
                Expression::LoaderMounted(attribute(op, "owner")?.into(), argument(self, 0)?)
            }
            OperationKind::LoaderExternalScene
            | OperationKind::LoaderScene
            | OperationKind::Loader3DExternalScene
            | OperationKind::Loader3DScene => self.decode_loader_external_scene(op, parameters)?,
            OperationKind::Loader3DProgress => {
                Expression::Loader3DProgress(attribute(op, "owner")?.into(), argument(self, 0)?)
            }
            OperationKind::Repeater3DScene => self.decode_repeater3_dscene(op, parameters)?,
            OperationKind::StackRead => Expression::StackRead(
                attribute(op, "owner")?.into(),
                StackRead::from_operation(op).map_err(|error| invalid(op, error))?,
            ),
            OperationKind::SplitStateRead => Expression::SplitSave(attribute(op, "owner")?.into()),
            OperationKind::SplitResizing => {
                Expression::SplitResizing(attribute(op, "owner")?.into())
            }
            OperationKind::TreeQuery => {
                let method = spelling()?;
                let query = tree::Query::parse(method).ok_or_else(|| unsupported(op, method))?;
                Expression::TreeQuery(attribute(op, "owner")?.into(), query, argument(self, 0)?)
            }
            OperationKind::TreeSelectionKeys | OperationKind::ListSelectionKeys => {
                Expression::SelectionKeys(attribute(op, "owner")?.into())
            }
            OperationKind::ListSelectionRead => {
                Expression::ListSelectionRead(attribute(op, "owner")?.into())
            }
            OperationKind::ListRowSelected => {
                Expression::ListRowSelected(attribute(op, "owner")?.into(), argument(self, 0)?)
            }
            OperationKind::ViewCount => Expression::ViewCount {
                owner: attribute(op, "owner")?.into(),
                source: spelling()? == "source-row-count",
            },
            OperationKind::ViewIndex if spelling()? == "view-index-for-key" => {
                Expression::ViewIndexForKey(attribute(op, "owner")?.into(), argument(self, 0)?)
            }
            OperationKind::ViewIndex => self.decode_view_index(op, parameters)?,
            OperationKind::TableSelectionRead
            | OperationKind::TableSortRead
            | OperationKind::TableHistoryRead => Expression::TableRead(
                attribute(op, "owner")?.into(),
                xrack_mlir::TableRead::from_operation(op).map_err(|error| invalid(op, error))?,
            ),
            OperationKind::ScrollControlRead => self.decode_scroll_control_read(op)?,
            OperationKind::InstanceTableUrl => self.decode_instance_table_url(op)?,
            OperationKind::ParticleShapeUrl => {
                Expression::Literal(Value::String(spelling()?.to_owned()))
            }
            OperationKind::TextFile => {
                Expression::Literal(Value::String(attribute(op, "contents")?.into()))
            }
            OperationKind::MaterialShaderUrl => Expression::Literal(Value::String(
                runtime::material_shader::resource_key(spelling()?),
            )),
            OperationKind::SkyShaderUrl => {
                Expression::Literal(Value::String(spelling()?.to_owned()))
            }
            OperationKind::ShaderUrl => self.decode_shader_url(op)?,
            OperationKind::TextureUrl | OperationKind::TextureMipUrl => {
                self.decode_texture_url(op)?
            }
            OperationKind::EnvironmentUrl => Expression::Literal(Value::String(
                runtime::scene3d::environment_resource_key(spelling()?),
            )),
            OperationKind::MeshUrl
            | OperationKind::MeshLodUrl
            | OperationKind::MeshLightmapUrl
            | OperationKind::MeshLodLightmapUrl => self.decode_mesh_url(op)?,
            OperationKind::ImageUrl => self.decode_image_url(op)?,
            OperationKind::ImageDimension => self.decode_image_dimension(op, parameters)?,
            OperationKind::MediaRead => Expression::MediaRead(member(op, "value")?),
            OperationKind::TextAccepts => Expression::TextAccepts(attribute(op, "owner")?.into()),
            OperationKind::TextValidity => Expression::TextValidity(attribute(op, "owner")?.into()),
            OperationKind::ImagePlaybackRead => Expression::ImagePlaybackRead(member(op, "value")?),
            OperationKind::NineSlice => {
                let edges =
                    xrack_resources::nine_slice_edges(op).map_err(|error| invalid(op, error))?;
                Expression::NineSlice(argument(self, 0)?, edges)
            }
            OperationKind::Local | OperationKind::Variable | OperationKind::LoopParam => {
                self.decode_local(op, parameters)?
            }
            OperationKind::Param => self.decode_param(op, parameters)?,
            OperationKind::Unary => {
                let operator =
                    UnaryOperator::from_operation(op).map_err(|error| invalid(op, error))?;
                let input = argument(self, 0)?;
                if operator == UnaryOperator::Positive {
                    return Ok(input);
                }
                Expression::Unary(operator, input)
            }
            OperationKind::Concat => self.decode_concat(op, parameters)?,
            OperationKind::Binary => Expression::Binary(
                BinaryOperator::from_operation(op).map_err(|error| invalid(op, error))?,
                argument(self, 0)?,
                argument(self, 1)?,
            ),
            OperationKind::EnumParameter => self.decode_enum_parameter(op, parameters)?,
            OperationKind::EnumConstruct => self.decode_enum_construct(op, parameters, ty)?,
            OperationKind::ModelItem => self.decode_enum_parameter(op, parameters)?,
            OperationKind::ModelLambda => {
                let model = argument(self, 0)?;
                let fallback = op
                    .operand(1)
                    .map(|input| self.expression(input, parameters))
                    .transpose()?;
                let output = op
                    .children_of(OperationKind::ModelYield)
                    .next()
                    .ok_or_else(|| invalid(op, "missing model lambda yield"))?;
                let value = operand(output, 0)?;
                self.enum_bindings.push(attribute(op, "item")?.to_owned());
                let body = self.expression(value, parameters);
                self.enum_bindings.pop();
                Expression::ModelLambda {
                    method: spelling()?.to_owned(),
                    model,
                    body: body?,
                    fallback,
                }
            }
            OperationKind::EnumMatch => self.decode_enum_match(op, parameters)?,
            OperationKind::MatchEnum => Expression::MatchEnum(
                argument(self, 0)?,
                (1..op.operand_count())
                    .map(|index| argument(self, index))
                    .collect::<Result<_>>()?,
            ),
            OperationKind::Select => {
                Expression::Select(argument(self, 0)?, argument(self, 1)?, argument(self, 2)?)
            }
            OperationKind::Cast | OperationKind::ToRatio => Expression::Cast(argument(self, 0)?),
            OperationKind::SpatialFinite => Expression::SpatialFinite(
                xrack_syntax::operation::spatial_axes(spelling()?)
                    .ok_or_else(|| invalid(op, "invalid spatial axes"))?,
                argument(self, 0)?,
            ),
            OperationKind::SpatialNorm => Expression::SpatialNorm(
                xrack_syntax::operation::spatial_axes(spelling()?)
                    .ok_or_else(|| invalid(op, "invalid spatial axes"))?,
                argument(self, 0)?,
                (op.operand_count() == 2)
                    .then(|| argument(self, 1))
                    .transpose()?,
            ),
            OperationKind::MathFunction => {
                let kind = MathFunction::parse(spelling()?)
                    .ok_or_else(|| invalid(op, "unknown math function"))?;
                Expression::MathFunction(kind, self.expression_arguments(op, parameters)?)
            }
            OperationKind::SpatialBatch => Expression::SpatialBatch {
                rows: argument(self, 0)?,
                field: spelling()?.to_owned(),
                empty: attribute(op, "predicate")? == "empty",
                inputs: (1..op.operand_count())
                    .map(|i| argument(self, i))
                    .collect::<Result<_>>()?,
            },
            OperationKind::PhysicsFunction => {
                let kind = PhysicsFunction::parse(spelling()?)
                    .ok_or_else(|| invalid(op, "unknown physics function"))?;
                Expression::PhysicsFunction(
                    kind,
                    self.expression_arguments(op, parameters)?,
                    op.integer_attribute("xr.count_limit"),
                )
            }
            OperationKind::PhysicsHitOr => {
                Expression::PhysicsHitOr(argument(self, 0)?, argument(self, 1)?)
            }
            OperationKind::GeometryFunction => {
                let kind = GeometryFunction::parse(spelling()?)
                    .ok_or_else(|| invalid(op, "unknown geometry function"))?;
                Expression::GeometryFunction(kind, self.expression_arguments(op, parameters)?)
            }
            OperationKind::StringSplit => Expression::StringFunction(
                StringFunction::Split,
                self.expression_arguments(op, parameters)?,
            ),
            OperationKind::StringJoin => Expression::StringFunction(
                StringFunction::Join,
                self.expression_arguments(op, parameters)?,
            ),
            OperationKind::StringFunction => {
                let kind = StringFunction::parse(spelling()?)
                    .ok_or_else(|| invalid(op, "unknown string function"))?;
                Expression::StringFunction(kind, self.expression_arguments(op, parameters)?)
            }
            OperationKind::SceneMeasurePath => {
                Expression::SceneMeasurePath(argument(self, 0)?, argument(self, 1)?)
            }
            OperationKind::ModelFilter
            | OperationKind::ModelLookup
            | OperationKind::ModelSortBy => self.decode_model_filter(op, parameters)?,
            OperationKind::ModelCount => Expression::ModelCount(argument(self, 0)?),
            OperationKind::ModelIsEmpty => Expression::ModelIsEmpty(argument(self, 0)?),
            OperationKind::ModelAt => {
                Expression::ModelAt(argument(self, 0)?, argument(self, 1)?, argument(self, 2)?)
            }
            OperationKind::ModelSumPrefix => Expression::ModelSumPrefix {
                model: argument(self, 0)?,
                field: ModelNumberField::parse(spelling()?),
                end: argument(self, 1)?,
                sign: argument(self, 2)?,
            },
            OperationKind::ModelNumericBound => Expression::ModelNumericBound {
                model: argument(self, 0)?,
                field: ModelNumberField::parse(spelling()?),
                fallback: argument(self, 1)?,
                upper: argument(self, 2)?,
            },
            OperationKind::ModelNearestIndex => Expression::ModelNearestIndex(
                argument(self, 0)?,
                ModelNumberField::parse(spelling()?),
                argument(self, 1)?,
            ),
            OperationKind::ModelIndexOf | OperationKind::ModelFind => {
                let find = op.kind() == OperationKind::ModelFind;
                let path = spelling()?;
                Expression::ModelIndexOf {
                    model: argument(self, 0)?,
                    field: path.split('.').map(str::to_owned).collect(),
                    indexed_path: (find || op.attribute("xr.indexed") == Some("true"))
                        .then(|| path.to_owned()),
                    key: argument(self, 1)?,
                    fallback: find.then(|| argument(self, 2)).transpose()?,
                }
            }
            OperationKind::ColorFunction => {
                let kind = ColorFunction::parse(spelling()?)
                    .ok_or_else(|| invalid(op, "unknown color function"))?;
                Expression::ColorFunction(kind, self.expression_arguments(op, parameters)?)
            }
            OperationKind::SourceDirectory => self.decode_source_directory(op)?,
            OperationKind::Locale => Expression::Locale,
            OperationKind::SystemColorScheme
            | OperationKind::SystemLayoutDirection
            | OperationKind::SystemIncreasedContrast
            | OperationKind::SystemReduceMotion => self.decode_system_color_scheme(op)?,
            OperationKind::FormatNumber => {
                Expression::FormatNumber(argument(self, 0)?, argument(self, 1)?)
            }
            OperationKind::ParseNumber => {
                Expression::ParseNumber(argument(self, 0)?, argument(self, 1)?)
            }
            OperationKind::FormatFixed => Expression::FormatFixed(
                argument(self, 0)?,
                spelling()?
                    .parse::<usize>()
                    .map_err(|_| invalid(op, "invalid fixed precision"))?,
            ),
            OperationKind::Round => Expression::Round(argument(self, 0)?),
            OperationKind::Stringify => Expression::Stringify(argument(self, 0)?),
            OperationKind::SolidBrush => Expression::SolidBrush(argument(self, 0)?),
            OperationKind::LinearGradient | OperationKind::RadialGradient => {
                self.decode_linear_gradient(op, parameters)?
            }
            OperationKind::StateSelect => self.decode_state_select(op, parameters)?,
            OperationKind::Translate => self.decode_translate(op, parameters)?,
            OperationKind::Markdown => self.decode_markdown(op)?,
            OperationKind::MakeRecord => self.decode_make_record(op, parameters, ty)?,
            OperationKind::UpdateRecord => self.decode_update_record(op, parameters, ty)?,
            OperationKind::DefaultRecord => {
                let Type::Record(name) = ty else {
                    return Err(invalid(op, "expected record result"));
                };
                Expression::Literal(self.default_record(op, name.into())?)
            }
            OperationKind::RecordArray => {
                let Type::RecordList(name) = ty else {
                    return Err(invalid(op, "expected record list result"));
                };
                Expression::RecordArray(name.into(), self.expression_arguments(op, parameters)?)
            }
            OperationKind::GetField => {
                Expression::RecordField(argument(self, 0)?, spelling()?.to_owned())
            }
            OperationKind::DateField
            | OperationKind::TimeField
            | OperationKind::FontField
            | OperationKind::Point2DField
            | OperationKind::Point3DField
            | OperationKind::Vector3DField
            | OperationKind::Transform3DField
            | OperationKind::Quaternion3DField
            | OperationKind::RotationTrack3DField
            | OperationKind::Hit3DField
            | OperationKind::PhysicsContact3DField
            | OperationKind::PhysicsHit3DField
            | OperationKind::Bounds3DField
            | OperationKind::MeshAsset3DField
            | OperationKind::MeshNode3DField
            | OperationKind::MeshMaterial3DField
            | OperationKind::Bounds2DField
            | OperationKind::ViewRay3DField
            | OperationKind::ProjectedPoint3DField
            | OperationKind::SurfaceAnchor3DField
            | OperationKind::RenderStats3DField
            | OperationKind::Instance3DField
            | OperationKind::InstanceTable3DField
            | OperationKind::TextureData2DField
            | OperationKind::TextureData3DField
            | OperationKind::WalkResult3DField
            | OperationKind::Vector2DField
            | OperationKind::KeyField
            | OperationKind::WheelField
            | OperationKind::PointerField
            | OperationKind::TouchPointField => self.decode_builtin_field(op, parameters)?,
            OperationKind::WalkResult3D => {
                Expression::MakeWalkResult3D([argument(self, 0)?, argument(self, 1)?])
            }
            OperationKind::MakeDate => {
                Expression::MakeDate([argument(self, 0)?, argument(self, 1)?, argument(self, 2)?])
            }
            OperationKind::DateIsValid => Expression::DateIsValid(argument(self, 0)?),
            OperationKind::DateWeekday => Expression::DateWeekday(argument(self, 0)?),
            OperationKind::DateMonths => {
                Expression::DateMonths(argument(self, 0)?, argument(self, 1)?)
            }
            OperationKind::DateMonthIndex => Expression::DateMonthIndex(
                argument(self, 0)?,
                argument(self, 1)?,
                argument(self, 2)?,
            ),
            OperationKind::DateParseIso => {
                Expression::DateParseIso(argument(self, 0)?, argument(self, 1)?)
            }
            OperationKind::DateIsSelectable => {
                Expression::DateIsSelectable(self.expression_arguments(op, parameters)?)
            }
            OperationKind::DateAddDays => {
                Expression::DateAddDays(argument(self, 0)?, argument(self, 1)?, argument(self, 2)?)
            }
            OperationKind::DateAddMonths => Expression::DateAddMonths(
                argument(self, 0)?,
                argument(self, 1)?,
                argument(self, 2)?,
            ),
            OperationKind::TimeParseIso => {
                Expression::TimeParseIso(argument(self, 0)?, argument(self, 1)?)
            }
            OperationKind::TimeIsValidIso => Expression::TimeIsValidIso(argument(self, 0)?),
            OperationKind::TimeFormatIso => {
                Expression::TimeFormatIso(argument(self, 0)?, argument(self, 1)?)
            }
            OperationKind::TimeInRange => {
                Expression::TimeInRange(argument(self, 0)?, argument(self, 1)?, argument(self, 2)?)
            }
            OperationKind::MakeTime => {
                Expression::MakeTime([argument(self, 0)?, argument(self, 1)?, argument(self, 2)?])
            }
            OperationKind::MakeFont => Expression::MakeFont([
                argument(self, 0)?,
                argument(self, 1)?,
                argument(self, 2)?,
                argument(self, 3)?,
            ]),
            OperationKind::PointerButtons => {
                Expression::PointerButtons(self.expression_arguments(op, parameters)?)
            }
            OperationKind::Array => Expression::Array(self.expression_arguments(op, parameters)?),
            OperationKind::IntArray => {
                Expression::IntArray(self.expression_arguments(op, parameters)?)
            }
            OperationKind::DateArray => {
                Expression::DateArray(self.expression_arguments(op, parameters)?)
            }
            OperationKind::Hit3DArray => {
                Expression::Hit3DArray(self.expression_arguments(op, parameters)?)
            }
            OperationKind::PhysicsContact3DArray => {
                Expression::PhysicsContact3DArray(self.expression_arguments(op, parameters)?)
            }
            OperationKind::PhysicsHit3DArray => {
                Expression::PhysicsHit3DArray(self.expression_arguments(op, parameters)?)
            }
            OperationKind::Call => Expression::Call(
                member(op, "value")?,
                self.expression_arguments(op, parameters)?,
                CallSite::from_operation(op),
            ),
            _ => return Err(unsupported(op, op.name())),
        };
        let expression = Rc::new(expression);
        self.expressions.insert(key, expression.clone());
        Ok(expression)
    }
}
