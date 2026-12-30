use super::*;

mod arrays;
mod controls;
mod models;
mod records;
mod scene;
mod spatial;
mod temporal;
mod values;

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
            CharacterStateRead(target, property) => {
                self.eval_character_state_read(target, property)
            }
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
                self.eval_camera_2d_query(target, *to_world, inputs, args)
            }
            TextQuery(target, method, inputs) => {
                let values = self.arguments(inputs, args)?;
                self.geometry_value(target, |handle| {
                    let view = handle.text_view();
                    Ok(match (method.as_str(), values.as_slice()) {
                        ("content-width", []) => Value::Length(view.content_width()),
                        ("content-height", []) => Value::Length(view.content_height()),
                        ("line-count", []) => Value::Int(view.line_count()),
                        ("text-length", []) => Value::Int(view.text_length()),
                        ("truncated", []) => Value::Bool(view.truncated()),
                        ("display-text", []) => Value::String(view.display_text()),
                        ("preedit-text", []) => Value::String(view.preedit_text()),
                        ("hovered-link", []) => Value::String(view.hovered_link()),
                        ("selection-bold", []) => Value::CheckState(view.selection_bold()),
                        ("selection-italic", []) => Value::CheckState(view.selection_italic()),
                        ("selection-underline", []) => {
                            Value::CheckState(view.selection_underline())
                        }
                        ("selection-overline", []) => Value::CheckState(view.selection_overline()),
                        ("selection-strikethrough", []) => {
                            Value::CheckState(view.selection_strikethrough())
                        }
                        ("selection-monospace", []) => {
                            Value::CheckState(view.selection_monospace())
                        }
                        ("selection-superscript", []) => {
                            Value::CheckState(view.selection_superscript())
                        }
                        ("selection-subscript", []) => {
                            Value::CheckState(view.selection_subscript())
                        }
                        ("cursor-rectangle", []) => Value::Bounds2D(view.cursor_rectangle()),
                        ("paragraph-alignment", []) => {
                            Value::TextHorizontalAlignment(view.paragraph_alignment())
                        }
                        ("paragraph-margin-left", []) => {
                            Value::Length(view.paragraph_margin_left())
                        }
                        ("paragraph-margin-right", []) => {
                            Value::Length(view.paragraph_margin_right())
                        }
                        ("first-line-indent", []) => Value::Length(view.first_line_indent()),
                        ("paragraph-line-height", []) => {
                            Value::Length(view.paragraph_line_height())
                        }
                        ("paragraph-line-height-factor", []) => {
                            Value::Float(view.paragraph_line_height_factor())
                        }
                        ("quote-depth", []) => Value::Int(view.quote_depth()),
                        ("paragraph-background", []) => Value::Color(view.paragraph_background()),
                        ("horizontal-rule", []) => Value::Bool(view.horizontal_rule()),
                        ("table-depth", []) => Value::Int(view.table_depth()),
                        ("table-cell-vertical-alignment", []) => {
                            Value::TextVerticalAlignment(view.table_cell_vertical_alignment())
                        }
                        ("table-row-span", []) => Value::Int(view.table_row_span()),
                        ("table-column-span", []) => Value::Int(view.table_column_span()),
                        ("table-width-percent", []) => Value::Float(view.table_width_percent()),
                        ("table-preferred-width", []) => {
                            Value::Length(view.table_preferred_width())
                        }
                        ("table-column-width", []) => Value::Length(view.table_column_width()),
                        ("table-column-width-percent", []) => {
                            Value::Float(view.table_column_width_percent())
                        }
                        ("table-cell-spacing", []) => Value::Length(view.table_cell_spacing()),
                        ("selection-font-weight", []) => Value::Int(view.selection_font_weight()),
                        ("selection-font-weight-state", []) => {
                            Value::CheckState(view.selection_font_weight_state())
                        }
                        ("selection-letter-spacing", []) => {
                            Value::Length(view.selection_letter_spacing())
                        }
                        ("selection-letter-spacing-state", []) => {
                            Value::CheckState(view.selection_letter_spacing_state())
                        }
                        ("selection-word-spacing", []) => {
                            Value::Length(view.selection_word_spacing())
                        }
                        ("selection-word-spacing-state", []) => {
                            Value::CheckState(view.selection_word_spacing_state())
                        }
                        ("selection-font-features", []) => {
                            Value::String(view.selection_font_features())
                        }
                        ("selection-font-features-state", []) => {
                            Value::CheckState(view.selection_font_features_state())
                        }
                        ("selection-font-variations", []) => {
                            Value::String(view.selection_font_variations())
                        }
                        ("selection-font-variations-state", []) => {
                            Value::CheckState(view.selection_font_variations_state())
                        }
                        ("heading-level", []) => Value::Int(view.heading_level()),
                        ("table-row", []) => Value::Int(view.table_row()),
                        ("table-column", []) => Value::Int(view.table_column()),
                        ("table-rows", []) => Value::Int(view.table_rows()),
                        ("table-columns", []) => Value::Int(view.table_columns()),
                        ("table-header", []) => Value::Bool(view.table_header()),
                        ("paragraph-direction", []) => {
                            Value::LayoutDirection(view.paragraph_direction())
                        }
                        ("selection-link", []) => Value::String(view.selection_link()),
                        ("selection-font-family", []) => {
                            Value::String(view.selection_font_family())
                        }
                        ("selection-font-size", []) => Value::Length(view.selection_font_size()),
                        ("selection-text-color", []) => Value::Color(view.selection_text_color()),
                        ("selection-text-background", []) => {
                            Value::Color(view.selection_text_background())
                        }
                        ("selection-font-family-state", []) => {
                            Value::CheckState(view.selection_font_family_state())
                        }
                        ("selection-font-size-state", []) => {
                            Value::CheckState(view.selection_font_size_state())
                        }
                        ("selection-text-color-state", []) => {
                            Value::CheckState(view.selection_text_color_state())
                        }
                        ("selection-text-background-state", []) => {
                            Value::CheckState(view.selection_text_background_state())
                        }
                        ("paragraph-space-before", []) => {
                            Value::Length(view.paragraph_space_before())
                        }
                        ("paragraph-space-after", []) => {
                            Value::Length(view.paragraph_space_after())
                        }
                        ("list-depth", []) => Value::Int(view.list_depth()),
                        ("list-marker", []) => Value::String(view.list_marker()),
                        ("task-checked", []) => Value::Bool(view.task_checked()),
                        ("get-text", [Value::Int(a), Value::Int(b)]) => {
                            Value::String(view.get_text(*a, *b))
                        }
                        ("get-formatted-text", [Value::Int(a), Value::Int(b)]) => {
                            Value::StyledText(view.get_formatted_text(*a, *b))
                        }
                        ("is-right-to-left", [Value::Int(a), Value::Int(b)]) => {
                            Value::Bool(view.is_right_to_left(*a, *b))
                        }
                        ("position-to-rectangle", [Value::Int(i)]) => {
                            Value::Bounds2D(view.position_to_rectangle(*i))
                        }
                        ("position-at", [Value::Length(x), Value::Length(y)]) => {
                            Value::Int(view.position_at(*x, *y))
                        }
                        ("link-at", [Value::Length(x), Value::Length(y)]) => {
                            Value::String(view.link_at(*x, *y))
                        }
                        _ => return Err(evaluation("invalid text query")),
                    })
                })?
            }
            SpatialPoseQuery(target, method, inputs) => {
                self.eval_spatial_pose_query(target, method, inputs, args)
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
                self.eval_loader_external_scene(target, source, placement.as_deref(), args)
            }
            Repeater3DScene(target, placement) => {
                self.eval_repeater_3d_scene(target, placement.as_deref(), args)
            }
            LoaderScene(target, selection, placement) => {
                self.eval_loader_scene(target, selection, placement.as_deref(), args)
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
                self.eval_view_index(target, index, *direction, args)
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
            TextValidity(target) => self.eval_text_validity(target),
            MediaRead(member) => self
                .media_slot(&member.owner)
                .read(&member.name)
                .ok_or_else(|| evaluation("invalid MediaPlayer state property")),
            ImagePlaybackRead(member) => self.eval_image_playback_read(member),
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
            Unary(operator, operand) => self.eval_unary(*operator, operand, args),
            Concat(parts) => self.eval_concat(parts, args),
            Binary(operator, lhs, rhs) => self.eval_binary(*operator, lhs, rhs, args),
            ModelLambda {
                model,
                method,
                body,
                fallback,
            } => self.eval_model_lambda(model, method, body, fallback, args),
            EnumMatch {
                name,
                subject,
                cases,
            } => self.eval_enum_match(name, subject, cases, args),
            MatchEnum(discriminant, arms) => self.eval_match_enum(discriminant, arms, args),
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
            SpatialNorm(axes, point, origin) => self.eval_spatial_norm(axes, point, origin, args),
            SpatialBatch {
                rows,
                field,
                empty,
                inputs,
            } => self.eval_spatial_batch(rows, field, *empty, inputs, args),
            PhysicsHitOr(hit, fallback) => self.eval_physics_hit_or(hit, fallback, args),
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
            StringFunction(kind, inputs) => self.eval_string_function(*kind, inputs, args),
            SceneMeasurePath(scene, points) => self.eval_scene_measure_path(scene, points, args),
            ModelProjection {
                model,
                field,
                option,
                filter,
                exact,
            } => self.eval_model_projection(model, field, option, *filter, *exact, args),
            ModelCount(input) | ModelIsEmpty(input) => {
                self.eval_model_length(input, matches!(expression.as_ref(), ModelIsEmpty(_)), args)
            }
            ModelSumPrefix {
                model,
                field,
                end,
                sign,
            } => self.eval_model_sum_prefix(model, field, end, sign, args),
            ModelNumericBound {
                model,
                field,
                fallback,
                upper,
            } => self.eval_model_numeric_bound(model, field, fallback, upper, args),
            ModelNearestIndex(model, field, target) => {
                self.eval_model_nearest_index(model, field, target, args)
            }
            ModelIndexOf {
                model,
                field,
                indexed_path,
                key,
                fallback,
            } => self.eval_model_index_of(model, field, indexed_path, key, fallback, args),
            ModelAt(model, index, fallback) => self.eval_model_at(model, index, fallback, args),
            ColorFunction(kind, inputs) => color_function(*kind, &self.arguments(inputs, args)?),
            Locale => Ok(Value::String(
                self.0.locale.locale(self.0.program.translations.as_deref()),
            )),
            SystemAppearance(property) => self.eval_system_appearance(*property),
            FormatNumber(input, decimals) => self.eval_format_number(input, decimals, args),
            ParseNumber(input, fallback) => self.eval_parse_number(input, fallback, args),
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
            Stringify(input) => self.eval_stringify(input, args),
            SolidBrush(input) => match self.evaluate(input, args)? {
                Value::Color(color) => Ok(Value::Brush(Brush::Solid(color))),
                _ => Err(evaluation("invalid brush operand")),
            },
            Gradient {
                angle,
                stops,
                cache,
            } => self.eval_gradient(angle, stops, cache, args),
            StateSelect(index) => self.select_state(*index).map(Value::Int),
            Translate { id, arguments } => self.eval_translate(id, arguments, args),
            Record {
                name,
                layout,
                values,
            } => self.eval_record(name, layout, values, args),
            RecordUpdate { fields, base } => self.eval_record_update(fields, base, args),
            RecordArray(name, items) => self.eval_record_array(name, items, args),
            ActionGroupRead(target) => self.action_group_value(target),
            MeshLoaderRead(target, field, placement) => {
                self.eval_mesh_loader_read(target, field, placement.as_deref(), args)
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
            PointerButtons(items) => self.eval_pointer_buttons(items, args),
            TextSelectionRead(member) => self.eval_text_selection_read(member),
            TextCommandAvailable(member) => self.eval_text_command_available(member),
            FocusRead(member) => self.eval_focus_read(member),
            GameClockTick(target) => self.game_clock_tick(target).map(Value::Int),
            Area2DRead(target, property) => self.eval_area_2d_read(target, property),
            GameActionRead(target, method, operands) => {
                self.eval_game_action_read(target, method, operands, args)
            }
            ComboPopupRead(target, open) => self.eval_combo_popup_read(target, *open),
            ButtonChecked(target) => self.read_button_checked(target).map(Value::Bool),
            RadioChecked { target, group } => self.radio_checked(target, group).map(Value::Bool),
            NavigationActive { target, group } => {
                self.navigation_active(target, group).map(Value::Bool)
            }
            NavigationCount(group) => self.eval_navigation_count(group),
            NavigationIndex(group) => self.eval_navigation_index(group),
            ToggleStateRead(member) => self.eval_toggle_state_read(member),
            NumericValueRead(member) => self.eval_numeric_value_read(member),
            RangePositionRead(member) => self.read_range_position(member).map(Value::Float),
            ComboStateRead(member, fallback) => self.read_combo_state(member, fallback),
            ButtonPressed(target) => self.eval_button_pressed(target),
            RecordField(input, name) => self.eval_record_field(input, name, args),
            BuiltinField(input, field) => field
                .read(self.evaluate(input, args)?)
                .ok_or_else(|| evaluation("invalid built-in field operand")),
            MakeWalkResult3D([position, crossings]) => {
                self.eval_make_walk_result_3d(position, crossings, args)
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
            DateParseIso(text, fallback) => self.eval_date_parse_iso(text, fallback, args),
            DateIsSelectable(inputs) => self.eval_date_is_selectable(inputs, args),
            DateAddDays(date, offset, fallback) | DateAddMonths(date, offset, fallback) => self
                .eval_date_shift(
                    date,
                    offset,
                    fallback,
                    matches!(expression.as_ref(), DateAddDays(..)),
                    args,
                ),
            TimeParseIso(text, fallback) => self.eval_time_parse_iso(text, fallback, args),
            TimeIsValidIso(text) => {
                let Value::String(text) = self.evaluate(text, args)? else {
                    return Err(evaluation("time validation requires a string"));
                };
                Ok(Value::Bool(xrack_runtime::Time::parse_iso(&text).is_some()))
            }
            TimeFormatIso(time, show_seconds) => {
                self.eval_time_format_iso(time, show_seconds, args)
            }
            TimeInRange(time, minimum, maximum) => {
                self.eval_time_in_range(time, minimum, maximum, args)
            }
            MakeTime([hour, minute, second]) => self.eval_make_time(hour, minute, second, args),
            MakeFont(fields) => self.eval_make_font(fields, args),
            Hit3DArray(items) => self.eval_hit_3d_array(items, args),
            PhysicsContact3DArray(items) => self.eval_physics_contact_3d_array(items, args),
            PhysicsHit3DArray(items) => self.eval_physics_hit_3d_array(items, args),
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
            Array(items) => self.eval_array(items, args),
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
