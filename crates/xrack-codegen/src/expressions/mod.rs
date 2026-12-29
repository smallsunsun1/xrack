//! Dispatch verified MLIR operations to typed expression emitters.

use crate::{
    BinaryOperator, ExpressionContext, Generator, OperationKind, OperationRef, TokenStream, Type,
    VisualCacheGroup, VisualCacheKey, action_group_method, button_press_handle, check_group_method,
    combo_popup_handle, combo_state_method, enum_binding_ident, external_loader_slot, focus_handle,
    format_ident, from_host, geometry_handle, hover_handle, ident, list_selected_index_method,
    list_selection_info_method, literal, loader_slot, media_slot, navigation_choice_method,
    observed_scroll_read, owner, parameter_ident, playback_slot, pointer_handle, quote,
    range_position_method, rust_name, scroll_control_getter, split_save_method, split_state_field,
    state_selector_name, timer_member, ty, value_type, view_count_method, viewport_handle,
    visual_field,
};
mod assets;
mod controls;
mod fields;
mod functions;
mod geometry;
mod models;
mod operators;
mod physics;
mod records;
mod scene;
mod values;
mod views;

impl<'a> Generator<'a> {
    pub(super) fn expr_in(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        if self.use_visual_plan
            && context.hoist_repeat_subexpressions
            && let Some(group) = VisualCacheGroup::for_subexpression(op)
            && let Some(&id) = self.visuals.bindings.get(&VisualCacheKey::Planned(group))
        {
            let value = self.expr_in(
                op,
                ExpressionContext {
                    hoist_repeat_subexpressions: false,
                    ..context
                },
            )?;
            let field = visual_field(id);
            let receiver = self.visuals.binding_owner(context.receiver, id);
            return Ok(quote!(#receiver.#field.get(|| #value)));
        }
        let receiver = context.receiver;
        if op.kind() == OperationKind::StateSelect {
            let owner = op.attr("owner")?;
            if self.analysis.persistent_state_selectors.contains_key(owner) {
                let selector = state_selector_name(owner);
                return Ok(quote!(#receiver.#selector()));
            }
            return self.state_choice(op, |condition| self.expr_in(condition, context));
        }
        if matches!(op.kind(), OperationKind::Local | OperationKind::Variable) {
            let name = parameter_ident(op.attr("name")?);
            if op.kind() == OperationKind::Variable && value_type(op)?.list_item().is_some() {
                // Variable initialization and reassignment have already read the
                // source into an owned copy. Tracking the scratch list itself
                // dirties this binding on every local edit or drop.
                return Ok(from_host(
                    quote!(#name.snapshot_untracked()),
                    &value_type(op)?,
                ));
            }
            return Ok(quote!(#name.clone()));
        }
        let value = op.attr("value")?;
        let arg = |i| self.expr_in(self.operand(op, i)?, context);
        Ok(match op.kind() {
            OperationKind::Literal => match self.bank {
                Some(bank) => bank.literal(value, value_type(op)?)?,
                None => literal(value, value_type(op)?)?,
            },
            OperationKind::SourceDirectory => self.emit_source_directory(op)?,
            OperationKind::SystemColorScheme
            | OperationKind::SystemLayoutDirection
            | OperationKind::SystemIncreasedContrast
            | OperationKind::SystemReduceMotion => self.emit_system_color_scheme(op, context)?,
            OperationKind::Locale | OperationKind::FormatNumber | OperationKind::ParseNumber => {
                self.emit_locale_function(op, context)?
            }
            OperationKind::Translate => self.emit_translate(op, context)?,
            OperationKind::Array
            | OperationKind::IntArray
            | OperationKind::DateArray
            | OperationKind::RecordArray
            | OperationKind::Hit3DArray
            | OperationKind::PhysicsContact3DArray
            | OperationKind::PhysicsHit3DArray => self.emit_array(op, context)?,
            OperationKind::PointerButtons => {
                let items = (0..op.operand_count())
                    .map(arg)
                    .collect::<Result<Vec<_>, _>>()?;
                quote!(::xrack_runtime::PointerButtons::from([#(#items),*]))
            }
            OperationKind::DefaultRecord => {
                let record = ty(&value_type(op)?);
                quote!(<#record as ::core::default::Default>::default())
            }
            OperationKind::MakeRecord => self.emit_make_record(op, context)?,
            OperationKind::UpdateRecord => self.emit_update_record(op, context)?,
            OperationKind::MakeDate => {
                let (year, month, day) = (arg(0)?, arg(1)?, arg(2)?);
                quote!(::xrack_runtime::Date { year: #year, month: #month, day: #day })
            }
            OperationKind::DateIsValid => {
                let date = arg(0)?;
                quote!((#date).valid())
            }
            OperationKind::DateWeekday => {
                let date = arg(0)?;
                quote!((#date).weekday().unwrap_or(0))
            }
            OperationKind::DateMonths | OperationKind::DateMonthIndex => {
                self.emit_date_months(op, context)?
            }
            OperationKind::DateParseIso => {
                let (text, fallback) = (arg(0)?, arg(1)?);
                quote!(::xrack_runtime::Date::parse_iso(&#text).unwrap_or_else(|| #fallback))
            }
            OperationKind::DateIsSelectable => {
                let (date, minimum, maximum, weekdays, dates) =
                    (arg(0)?, arg(1)?, arg(2)?, arg(3)?, arg(4)?);
                quote!((#date).is_selectable(#minimum, #maximum, &#weekdays, &#dates))
            }
            OperationKind::DateAddDays | OperationKind::DateAddMonths => {
                self.emit_date_add_days(op, context)?
            }
            OperationKind::TimeParseIso => {
                let (text, fallback) = (arg(0)?, arg(1)?);
                quote!(::xrack_runtime::Time::parse_iso(&#text).unwrap_or_else(|| #fallback))
            }
            OperationKind::TimeIsValidIso => {
                let text = arg(0)?;
                quote!(::xrack_runtime::Time::parse_iso(&#text).is_some())
            }
            OperationKind::TimeFormatIso => {
                let (time, show_seconds) = (arg(0)?, arg(1)?);
                quote!((#time).format_iso(#show_seconds))
            }
            OperationKind::TimeInRange => {
                let (time, minimum, maximum) = (arg(0)?, arg(1)?, arg(2)?);
                quote!((#time).in_range(#minimum, #maximum))
            }
            OperationKind::MakeTime => {
                let (hour, minute, second) = (arg(0)?, arg(1)?, arg(2)?);
                quote!((::xrack_runtime::Time { hour: #hour, minute: #minute, second: #second }).normalized())
            }
            OperationKind::MakeFont => {
                let (family, size, weight, italic) = (arg(0)?, arg(1)?, arg(2)?, arg(3)?);
                quote!(::xrack_runtime::Font { family: #family, size: #size, weight: #weight, italic: #italic })
            }
            OperationKind::ImageDimension => self.emit_image_dimension(op, context, value)?,
            OperationKind::GetField => self.emit_get_field(op, context, value)?,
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
            | OperationKind::TouchPointField => self.emit_builtin_field(op, context, value)?,
            OperationKind::WalkResult3D => self.emit_walk_result3_d(op, context)?,
            OperationKind::Markdown => {
                let name = self
                    .markdown
                    .get(value)
                    .ok_or_else(|| "missing compiled Markdown literal".to_string())?;
                quote!(#name.clone())
            }
            OperationKind::InstanceTableUrl => {
                let key = self.resource_text(value);
                quote!(__xr_instance_table(#key))
            }
            OperationKind::TextFile => {
                let text = self.resource_text(op.attr("contents")?);
                quote!(::std::string::String::from(#text))
            }
            OperationKind::MaterialShaderUrl => {
                let key = self.resource_text(&xrack_runtime::material_shader::resource_key(value));
                quote!(::std::string::String::from(#key))
            }
            OperationKind::ShaderUrl => {
                let key = self.resource_text(value);
                quote!(::std::string::String::from(__xr_scene_effect(#key)))
            }
            OperationKind::SkyShaderUrl | OperationKind::ParticleShapeUrl => {
                let key = self.resource_text(value);
                quote!(::std::string::String::from(#key))
            }
            OperationKind::TextureUrl | OperationKind::TextureMipUrl => {
                let mipmaps =
                    xrack_syntax::texture_source::TextureMipmaps::from_operation_kind(op.kind())
                        .ok_or("invalid texture URL operation")?;
                let key = self.resource_text(&xrack_runtime::scene3d::texture_resource_key(
                    value, mipmaps,
                ));
                quote!(::std::string::String::from(#key))
            }
            OperationKind::EnvironmentUrl => {
                let key =
                    self.resource_text(&xrack_runtime::scene3d::environment_resource_key(value));
                quote!(#key.to_owned())
            }
            OperationKind::MeshUrl
            | OperationKind::MeshLodUrl
            | OperationKind::MeshLightmapUrl
            | OperationKind::MeshLodLightmapUrl => self.emit_mesh_url(op, value)?,
            OperationKind::ImageUrl if value.is_empty() => quote!(::xrack_runtime::Image::Empty),
            OperationKind::ImageUrl => self.emit_image_url(value)?,
            OperationKind::NineSlice => self.emit_nine_slice(op, context)?,
            OperationKind::Read => self.emit_read(op, context, value)?,
            OperationKind::ControlRead => {
                let element = *self
                    .elements
                    .get(owner(op))
                    .ok_or("unknown alias control")?;
                self.control_value(element, value, value_type(op)?)?
            }
            OperationKind::ActionGroupRead => {
                let getter = action_group_method(owner(op), "current");
                quote!(#receiver.#getter())
            }
            OperationKind::MeshLoaderRead => self.emit_mesh_loader_read(op, context, value)?,
            OperationKind::NativeDialogRead => self.emit_native_dialog_read(op, context, value)?,
            OperationKind::ScrollControlRead if observed_scroll_read(op) => {
                let handle = geometry_handle(owner(op));
                let getter = format_ident!("scroll_{}", rust_name(value));
                quote!(#receiver.__state.#handle.#getter())
            }
            OperationKind::ScrollControlRead => {
                let getter = scroll_control_getter(owner(op), value);
                quote!(#receiver.#getter())
            }
            OperationKind::ScaleRotateRead => self.emit_scale_rotate_read(op, context, value)?,
            OperationKind::SwipeRead => self.emit_swipe_read(op, context, value)?,
            OperationKind::HoverRead => {
                let handle = hover_handle(owner(op));
                let getter = ident(value);
                quote!(#receiver.__state.#handle.#getter())
            }
            OperationKind::TouchAreaRead => {
                let handle = pointer_handle(owner(op));
                let getter = ident(value);
                quote!(#receiver.__state.#handle.#getter())
            }
            OperationKind::FocusRead => self.emit_focus_read(op, context, value)?,
            OperationKind::Area2DRead => self.emit_area2_dread(op, context, value)?,
            OperationKind::GameClockRead => {
                let slot = timer_member(op.attr("owner")?, "slot");
                quote!(#receiver.__state.#slot.fixed_tick())
            }
            OperationKind::GameActionRead => self.emit_game_action_read(op, context, value)?,
            OperationKind::ComboPopupRead => {
                let handle = combo_popup_handle(owner(op));
                let getter = ident(value);
                quote!(#receiver.__state.#handle.#getter())
            }
            OperationKind::ButtonPressed => {
                let handle = button_press_handle(owner(op));
                quote!(#receiver.__state.#handle.pressed())
            }
            OperationKind::ButtonChecked => self.emit_button_checked(op, context)?,
            OperationKind::ToggleStateRead => self.emit_toggle_state_read(op, context, value)?,
            OperationKind::NumericValueRead => self.emit_numeric_value_read(op, context, value)?,
            OperationKind::ComboStateRead => {
                let method = combo_state_method(owner(op), value);
                quote!(#receiver.#method())
            }
            OperationKind::RangePositionRead => {
                let method = range_position_method(owner(op), value);
                quote!(#receiver.#method())
            }
            OperationKind::RadioChecked => self.emit_radio_checked(op, context, value)?,
            OperationKind::NavigationCount => self.emit_navigation_count(op, context)?,
            OperationKind::NavigationIndex => {
                let method = navigation_choice_method(owner(op));
                quote!((#receiver.#method().map_or(-1_i64, |index| index as ::core::primitive::i64)))
            }
            OperationKind::NavigationActive => self.emit_navigation_active(op, context, value)?,
            OperationKind::TextSelectionRead | OperationKind::TextCommandAvailable => {
                let handle = focus_handle(owner(op));
                let getter = ident(value);
                quote!(#receiver.__state.#handle.#getter())
            }
            OperationKind::TextAccepts | OperationKind::TextValidity => {
                self.emit_text_accepts(op, context)?
            }
            OperationKind::MediaRead => {
                let slot = media_slot(owner(op));
                let getter = ident(value);
                quote!(#receiver.__state.#slot.#getter())
            }
            OperationKind::ImagePlaybackRead => {
                let slot = playback_slot(owner(op));
                let getter = ident(value);
                quote!(#receiver.__state.#slot.#getter())
            }
            OperationKind::WindowRead => {
                let metric = xrack_runtime::WindowMetric::parse(value)
                    .ok_or("unknown native window status property")?;
                let metric = format_ident!("{metric:?}");
                quote!(#receiver.__state.__window.get(::xrack_runtime::WindowMetric::#metric))
            }
            OperationKind::WindowApplicationState => {
                quote!(#receiver.__state.__window.application_state())
            }
            OperationKind::WindowGeometryRead => self.emit_window_geometry_read(context, value)?,
            OperationKind::CheckGroupRead => {
                let read = check_group_method(owner(op), "state");
                quote!(#receiver.#read())
            }
            OperationKind::ViewportRead | OperationKind::FlickMotionRead => {
                let handle = viewport_handle(owner(op));
                let getter = ident(value);
                quote!(#receiver.__state.#handle.#getter())
            }
            OperationKind::SceneViewQuery => self.emit_scene_view_query(op, context, value)?,
            OperationKind::TextQuery => {
                let handle = geometry_handle(owner(op));
                let getter = ident(value);
                let inputs = (0..op.operand_count())
                    .map(|i| self.expr_in(self.operand(op, i)?, context))
                    .collect::<Result<Vec<_>, String>>()?;
                quote!(#receiver.__state.#handle.text_view().#getter(#(#inputs),*))
            }
            OperationKind::SpatialPoseQuery => self.emit_spatial_pose_query(op, context, value)?,
            OperationKind::Camera2DQuery => self.emit_camera2_dquery(op, context, value)?,
            OperationKind::GeometryRead => self.emit_geometry_read(op, context, value)?,
            OperationKind::Trigger3DRead => self.emit_trigger3_dread(op, context, value)?,
            OperationKind::DynamicAction | OperationKind::DynamicRead => {
                return self.dynamic_expression(op, context);
            }
            OperationKind::LoaderExternalStatus => {
                let slot = external_loader_slot(owner(op));
                let source = arg(0)?;
                quote!(#receiver.__state.__visuals.#slot.status(&#source))
            }
            OperationKind::Loader3DProgress => {
                let slot = external_loader_slot(owner(op));
                let source = arg(0)?;
                quote!(#receiver.__state.__visuals.#slot.progress(&#source))
            }
            OperationKind::LoaderMounted => {
                let slot = loader_slot(owner(op));
                let selection = arg(0)?;
                quote!(#receiver.__state.__visuals.#slot.is_mounted(#selection))
            }
            OperationKind::StackRead => self.emit_stack_read(op, context)?,
            OperationKind::LoaderExternalScene => self.emit_loader_external_scene(op, context)?,
            OperationKind::Loader3DExternalScene => {
                self.emit_loader3_dexternal_scene(op, context)?
            }
            OperationKind::Repeater3DScene => self.emit_repeater3_dscene(op, context)?,
            OperationKind::LoaderScene | OperationKind::Loader3DScene => {
                self.emit_loader_scene(op, context)?
            }
            OperationKind::TableSelectionRead
            | OperationKind::TableSortRead
            | OperationKind::TableHistoryRead => self.emit_table_state(op, context)?,
            OperationKind::ListRowSelected => {
                let method = list_selection_info_method(owner(op));
                let row = arg(0)?;
                quote!(#receiver.#method(#row).1)
            }
            OperationKind::TreeSelectionKeys | OperationKind::ListSelectionKeys => {
                self.emit_tree_selection_keys(op, context)?
            }
            OperationKind::SplitStateRead => {
                let save = split_save_method(owner(op));
                quote!(#receiver.#save())
            }
            OperationKind::SplitResizing => {
                let state = split_state_field(owner(op));
                quote!(#receiver.__state.#state.handle().resizing())
            }
            OperationKind::TreeQuery => self.emit_tree_query(op, context, value)?,
            OperationKind::ListSelectionRead => {
                let method = list_selected_index_method(owner(op));
                quote!(#receiver.#method())
            }
            OperationKind::ViewCount => {
                let method = view_count_method(owner(op));
                let source = value == "source-row-count";
                quote!(#receiver.#method(#source))
            }
            OperationKind::ViewIndex => self.emit_view_index(op, context, value)?,
            OperationKind::Call => {
                from_host(self.callback_call(op, value, context)?, &value_type(op)?)
            }
            OperationKind::LoopParam => {
                let name = parameter_ident(value);
                quote!(#name.clone())
            }
            OperationKind::Param => self.emit_param(op, context, value)?,
            OperationKind::Cast => {
                let arg = arg(0)?;
                quote!((#arg as ::core::primitive::f64))
            }
            OperationKind::SpatialBatch => self.emit_spatial_batch(op, context, value)?,
            OperationKind::PhysicsFunction => {
                self.emit_physics_function(op, context, value, false)?
            }
            OperationKind::PhysicsHitOr => {
                let (hit, fallback) = (arg(0)?, arg(1)?);
                quote!({
                    let __xr_hit = #hit;
                    if __xr_hit.body == 0 { #fallback } else { __xr_hit }
                })
            }
            OperationKind::GeometryFunction => self.emit_geometry(op, context, value)?,
            OperationKind::MathFunction => self.emit_math_function(op, context, value)?,
            OperationKind::SpatialNorm | OperationKind::SpatialFinite => {
                self.emit_spatial_query(op, context, value)?
            }
            OperationKind::StringSplit => {
                let input = self.text_fragment(self.operand(op, 0)?, context)?;
                let separator = self.text_fragment(self.operand(op, 1)?, context)?;
                quote!(::xrack_runtime::split_string((#input).as_ref(), (#separator).as_ref()))
            }
            OperationKind::StringJoin => {
                let fields = arg(0)?;
                let separator = self.text_fragment(self.operand(op, 1)?, context)?;
                quote!((#fields).join((#separator).as_ref()))
            }
            OperationKind::StringFunction => self.emit_string_function(op, context, value)?,
            OperationKind::ModelCount | OperationKind::ModelIsEmpty => {
                let model = arg(0)?;
                let count = if value_type(self.operand(op, 0)?)? == Type::InstanceTable3D {
                    quote!((#model).len())
                } else {
                    quote!((#model).into_len())
                };
                if op.kind() == OperationKind::ModelCount {
                    quote!((#count as ::core::primitive::i64))
                } else {
                    quote!((#count == 0))
                }
            }
            OperationKind::ModelAt => {
                let (model, index, fallback) = (arg(0)?, arg(1)?, arg(2)?);
                let row = if value_type(self.operand(op, 0)?)? == Type::InstanceTable3D {
                    quote!((#model).row_at(#index))
                } else {
                    quote!((#model).into_row_at(#index))
                };
                quote!(#row.unwrap_or_else(|| #fallback))
            }
            OperationKind::ModelSumPrefix
            | OperationKind::ModelNumericBound
            | OperationKind::ModelNearestIndex
            | OperationKind::ModelIndexOf
            | OperationKind::ModelFind => self.emit_model_query(op, context, value)?,
            OperationKind::ColorFunction => self.emit_color_function(op, context, value)?,
            OperationKind::FormatFixed => self.emit_format_fixed(op, context, value)?,
            OperationKind::Round => {
                let operand = arg(0)?;
                quote!(::xrack_runtime::round_to_int(#operand))
            }
            OperationKind::ToRatio => {
                let value = arg(0)?;
                quote!((#value).0)
            }
            OperationKind::Stringify => {
                let arg = arg(0)?;
                quote!(::std::format!("{}", #arg))
            }
            OperationKind::SolidBrush => {
                let color = arg(0)?;
                quote!(::xrack_runtime::Brush::Solid(#color))
            }
            OperationKind::LinearGradient | OperationKind::RadialGradient => {
                self.emit_linear_gradient(op, context)?
            }
            OperationKind::Unary => self.emit_unary(op, context)?,
            OperationKind::Concat => {
                let parts = (0..op.operand_count())
                    .map(|index| self.text_fragment(self.operand(op, index)?, context))
                    .collect::<Result<Vec<_>, String>>()?;
                quote!(::xrack_runtime::concat_text::<::xrack_runtime::TextFragment<'_>>([#(#parts),*]))
            }
            OperationKind::Binary if value_type(op)? == Type::String => {
                let (left, right) = (arg(0)?, arg(1)?);
                quote!(::xrack_runtime::concat_text::<::std::string::String>([#left, #right]))
            }
            OperationKind::Binary if value_type(self.operand(op, 0)?)?.list_item().is_some() => {
                let (left, right) = (arg(0)?, arg(1)?);
                let equal = quote!((#left).values_eq_owned(#right));
                match BinaryOperator::from_operation(op)? {
                    BinaryOperator::Equal => equal,
                    BinaryOperator::NotEqual => quote!(!#equal),
                    _ => return Err(format!("unsupported list operator {value}")),
                }
            }
            OperationKind::Binary if value_type(op)? == Type::Int => {
                let (left, right) = (arg(0)?, arg(1)?);
                match BinaryOperator::from_operation(op)? {
                    BinaryOperator::Add => {
                        quote!(::core::primitive::i64::wrapping_add(#left, #right))
                    }
                    BinaryOperator::Subtract => {
                        quote!(::core::primitive::i64::wrapping_sub(#left, #right))
                    }
                    BinaryOperator::Multiply => {
                        quote!(::core::primitive::i64::wrapping_mul(#left, #right))
                    }
                    BinaryOperator::Divide => {
                        quote!(::xrack_runtime::int_divide(#left, #right))
                    }
                    BinaryOperator::Remainder => {
                        quote!(::xrack_runtime::int_remainder(#left, #right))
                    }
                    _ => return Err(format!("unsupported integer operator {value}")),
                }
            }
            OperationKind::Binary => self.emit_binary(op, context)?,
            OperationKind::SceneMeasurePath => self.emit_scene_measure_path(op, context)?,
            OperationKind::ModelFilter
            | OperationKind::ModelLookup
            | OperationKind::ModelSortBy => self.emit_model_filter(op, context, value)?,
            OperationKind::EnumConstruct => self.emit_enum_construct(op, context)?,
            OperationKind::ModelLambda => self.emit_model_lambda(op, context)?,
            OperationKind::ModelItem | OperationKind::EnumParameter => {
                let member = enum_binding_ident(value);
                quote!(#member.clone())
            }
            OperationKind::EnumMatch => self.emit_enum_match(op, context)?,
            OperationKind::MatchEnum => self.emit_match_enum(op, context)?,
            OperationKind::Select => {
                let (condition, yes, no) = (crate::condition_tokens(arg(0)?), arg(1)?, arg(2)?);
                quote!((if #condition { #yes } else { #no }))
            }
            _ => return Err(format!("unsupported expression {}", op.name())),
        })
    }
}
