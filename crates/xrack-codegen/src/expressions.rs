//! Emit Rust expressions from typed MLIR values.

use super::*;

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
            let receiver = self.visuals.receiver_in(context.receiver);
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
        if op.kind() == OperationKind::Local {
            let name = parameter_ident(op.attr("name")?);
            return Ok(quote!(#name.clone()));
        }
        let value = op.attr("value")?;
        let arg = |i| self.expr_in(self.operand(op, i)?, context);
        let scene_mount_placement = |offset| -> Result<_, String> {
            let position = arg(offset)?;
            let orientation = arg(offset + 1)?;
            let scale = arg(offset + 2)?;
            let pivot = arg(offset + 3)?;
            let (opacity, visible) = if op.operand_count() > offset + 4 {
                (arg(offset + 4)?, arg(offset + 5)?)
            } else {
                (quote!(1.0f64), quote!(true))
            };
            Ok(quote!(::xrack_runtime::scene3d::SceneMountPlacement {
                transform: ::xrack_runtime::scene3d::SceneLoaderTransform {
                    position: #position,
                    orientation: #orientation,
                    scale: #scale,
                    pivot: #pivot,
                },
                opacity: #opacity,
                visible: #visible,
            }))
        };
        Ok(match op.kind() {
            OperationKind::Literal => literal(value, value_type(op)?)?,
            OperationKind::SourceDirectory => {
                let (source, absolute, web) =
                    xrack_resources::visual::canvas_source_paths(op, self.entry_file);
                quote!({
                    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
                    let directory = #web.to_owned();
                    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                    let directory = ::xrack_runtime::canvas_source_directory(#source, #absolute);
                    directory
                })
            }
            OperationKind::SystemColorScheme
            | OperationKind::SystemLayoutDirection
            | OperationKind::SystemIncreasedContrast
            | OperationKind::SystemReduceMotion => {
                let property =
                    xrack_syntax::builtins::SystemAppearanceProperty::from_operation_kind(
                        op.kind(),
                    )
                    .ok_or("unknown system appearance operation")?;
                let method = ident(property.name());
                quote!(#receiver.__state.__appearance.#method())
            }
            OperationKind::Locale | OperationKind::FormatNumber | OperationKind::ParseNumber => {
                let catalog = if self.has_translation_catalog {
                    quote!(::core::option::Option::Some(__xr_catalog))
                } else {
                    quote!(::core::option::Option::None)
                };
                let binding = quote!(#receiver.__state.__locale);
                let call = match op.kind() {
                    OperationKind::Locale => quote!(#binding.locale(#catalog)),
                    OperationKind::FormatNumber => {
                        let (value, decimals) = (arg(0)?, arg(1)?);
                        let method = if value_type(self.operand(op, 0)?)? == Type::Int {
                            format_ident!("format_number_int")
                        } else {
                            format_ident!("format_number_float")
                        };
                        quote!(#binding.#method(#catalog, #value, #decimals))
                    }
                    _ => {
                        let (text, fallback) = (arg(0)?, arg(1)?);
                        quote!(#binding.parse_number(#catalog, &(#text), #fallback))
                    }
                };
                if self.has_translation_catalog {
                    quote!(__XR_TRANSLATIONS.with(|__xr_catalog| #call))
                } else {
                    call
                }
            }
            OperationKind::Translate => {
                let translation = TranslationRef::from_operation(op)?;
                let id = translation.id;
                let (names, values): (Vec<_>, Vec<_>) = translation
                    .arguments
                    .into_iter()
                    .map(|(name, value)| {
                        let value = value
                            .defining_operation()
                            .ok_or("translation argument has no definition")?;
                        Ok((name, self.expr_in(value, context)?))
                    })
                    .collect::<Result<Vec<_>, String>>()?
                    .into_iter()
                    .unzip();
                quote!(__XR_TRANSLATIONS.with(|catalog| catalog.translate(
                    &#receiver.__state.__locale, #id,
                    &[#((#names, ::xrack_runtime::TranslationValue::from(#values))),*],
                )))
            }
            OperationKind::Array
            | OperationKind::IntArray
            | OperationKind::DateArray
            | OperationKind::RecordArray
            | OperationKind::Hit3DArray
            | OperationKind::PhysicsContact3DArray
            | OperationKind::PhysicsHit3DArray => {
                let items = (0..op.operand_count())
                    .map(arg)
                    .collect::<Result<Vec<_>, _>>()?;
                quote!(::xrack_runtime::VecModel::from(::std::vec![#(#items),*]))
            }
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
            OperationKind::MakeRecord => {
                let Type::Record(name) = value_type(op)? else {
                    return Err("expected a record type".into());
                };
                let fields = self
                    .records
                    .get(name.as_ref())
                    .ok_or_else(|| format!("unknown record `{name}`"))?;
                if let Some(variants) = self.enums.get(name.as_ref()) {
                    let tag = self.operand(op, 0)?;
                    let variant = tag
                        .attribute("value")
                        .filter(|_| tag.kind() == OperationKind::Literal)
                        .and_then(|value| value.parse::<usize>().ok())
                        .and_then(|index| variants.get(index))
                        .ok_or("enum constructor requires a valid constant discriminant")?;
                    let name = ident(&name);
                    if !variant.fields.is_empty() {
                        return Err("legacy enum construction requires a unit variant".into());
                    }
                    let variant = ident(&variant.name);
                    return Ok(quote!(#name::#variant));
                }
                let name = ident(&name);
                let values = (0..op.operand_count())
                    .map(arg)
                    .collect::<Result<Vec<_>, _>>()?;
                let names = fields.iter().map(|field| ident(&field.name));
                quote!(#name { #(#names: #values),* })
            }
            OperationKind::UpdateRecord => {
                let record = ty(&value_type(op)?);
                let update = RecordUpdateRef::from_operation(op)?;
                let fields = update
                    .fields
                    .into_iter()
                    .map(|(name, value)| {
                        let name = ident(name);
                        let value = value
                            .defining_operation()
                            .ok_or("record field has no definition")?;
                        let value = self.expr_in(value, context)?;
                        Ok(quote!(#name: #value))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                let base = update
                    .base
                    .defining_operation()
                    .ok_or("record update base has no definition")?;
                let base = self.expr_in(base, context)?;
                quote!(#record { #(#fields,)* ..#base })
            }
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
                let from = arg(0)?;
                let to = arg(1)?;
                if op.kind() == OperationKind::DateMonths {
                    quote!((#from).months_through(#to))
                } else {
                    let date = arg(2)?;
                    quote!((#from).month_index(#to, #date))
                }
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
                let (date, offset, fallback) = (arg(0)?, arg(1)?, arg(2)?);
                let method = if op.kind() == OperationKind::DateAddDays {
                    quote!(add_days)
                } else {
                    quote!(add_months_clamped)
                };
                quote!((#date).#method(#offset).unwrap_or_else(|| #fallback))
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
            OperationKind::ImageDimension => {
                let image = arg(0)?;
                let axis = match value {
                    "width" => 0usize,
                    "height" => 1usize,
                    _ => return Err("invalid image dimension".into()),
                };
                quote!(::core::primitive::i64::from((#image).size()[#axis]))
            }
            OperationKind::GetField => {
                let record = arg(0)?;
                if value == xrack_syntax::ast::ENUM_TAG_FIELD
                    && matches!(value_type(self.operand(op, 0)?)?, Type::Record(name) if self.enums.contains_key(name.as_ref()))
                {
                    return Ok(quote!((#record).__xr_discriminant()));
                }
                let field = ident(value);
                quote!((#record).#field)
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
            | OperationKind::TouchPointField => {
                let record = arg(0)?;
                let field =
                    ident(xrack_resources::field::BuiltinField::from_operation(op)?.member());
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
                } else if op.kind() == OperationKind::MeshNode3DField
                    && matches!(value, "name" | "path")
                {
                    quote!((#record).#field.clone())
                } else if op.kind() == OperationKind::MeshMaterial3DField
                    && matches!(
                        value,
                        "slot" | "name" | "workflow" | "alpha-mode" | "base-color-map"
                    )
                {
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
                }
            }
            OperationKind::WalkResult3D => {
                let position = arg(0)?;
                let crossings = arg(1)?;
                quote!(::xrack_runtime::WalkResult3D {
                    position: #position,
                    crossings: #crossings,
                    collision_contacts: ::core::option::Option::None,
                    support: ::xrack_runtime::Hit3D::default(),
                    grounded: false,
                    hit_wall: false,
                    hit_ceiling: false,
                })
            }
            OperationKind::Markdown => {
                let name = self
                    .markdown
                    .get(value)
                    .ok_or_else(|| "missing compiled Markdown literal".to_string())?;
                quote!(#name.clone())
            }
            OperationKind::InstanceTableUrl => quote!(__xr_instance_table(#value)),
            OperationKind::TextFile => {
                let text = op.attr("contents")?;
                quote!(::std::string::String::from(#text))
            }
            OperationKind::MaterialShaderUrl => {
                let key = xrack_runtime::material_shader::resource_key(value);
                quote!(::std::string::String::from(#key))
            }
            OperationKind::ShaderUrl => {
                quote!(::std::string::String::from(__xr_scene_effect(#value)))
            }
            OperationKind::SkyShaderUrl => quote!(::std::string::String::from(#value)),
            OperationKind::ParticleShapeUrl => quote!(::std::string::String::from(#value)),
            OperationKind::TextureUrl | OperationKind::TextureMipUrl => {
                let mipmaps =
                    xrack_syntax::texture_source::TextureMipmaps::from_operation_kind(op.kind())
                        .ok_or("invalid texture URL operation")?;
                let key = xrack_runtime::scene3d::texture_resource_key(value, mipmaps);
                quote!(::std::string::String::from(#key))
            }
            OperationKind::EnvironmentUrl => {
                let key = xrack_runtime::scene3d::environment_resource_key(value);
                quote!(#key.to_owned())
            }
            OperationKind::MeshUrl
            | OperationKind::MeshLodUrl
            | OperationKind::MeshLightmapUrl
            | OperationKind::MeshLodLightmapUrl => {
                let options =
                    xrack_runtime::scene3d::MeshImportOptions::from_operation_kind(op.kind())
                        .ok_or_else(|| format!("invalid mesh import operation {}", op.name()))?;
                let key = xrack_runtime::scene3d::mesh_resource_key(value, options);
                quote!(#key.to_owned())
            }
            OperationKind::ImageUrl if value.is_empty() => quote!(::xrack_runtime::Image::Empty),
            OperationKind::ImageUrl => {
                let image = self
                    .images
                    .get(value)
                    .ok_or_else(|| format!("unresolved image {value:?}"))?;
                quote!(#image.clone())
            }
            OperationKind::NineSlice => {
                let source = arg(0)?;
                let xrack_runtime::NineSlice {
                    top,
                    right,
                    bottom,
                    left,
                } = xrack_resources::nine_slice_edges(op)?;
                quote! {
                    #source.with_nine_slice(::xrack_runtime::NineSlice {
                        top: #top, right: #right, bottom: #bottom, left: #left,
                    }).expect("verified image slice")
                }
            }
            OperationKind::Read => {
                let owner = owner(op);
                if let Some(global) = owner.strip_prefix("__global_") {
                    let method = global_accessor(global);
                    let getter = getter("root", value, &value_type(op)?);
                    quote!(#receiver.#method().#getter())
                } else if self.instances.contains_key(owner) {
                    let field = instance_field(owner);
                    let getter = getter("root", value, &value_type(op)?);
                    quote!(#receiver.__state.#field.#getter())
                } else {
                    let getter = getter(owner, value, &value_type(op)?);
                    quote!(#receiver.#getter())
                }
            }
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
            OperationKind::MeshLoaderRead => {
                let slot = mesh_loader_slot(owner(op));
                if matches!(value, "scene-model" | "world-bounds") {
                    let placement = if op.operand_count() == 0 {
                        quote!(::core::default::Default::default())
                    } else {
                        scene_mount_placement(0)?
                    };
                    let read = if value == "scene-model" {
                        ident("scene-model-placed")
                    } else {
                        ident(value)
                    };
                    quote!(#receiver.__state.#slot.#read(#placement))
                } else {
                    let read = ident(value);
                    quote!(#receiver.__state.#slot.#read())
                }
            }
            OperationKind::NativeDialogRead => match value {
                "pending" => {
                    let slot = native_dialog_member(owner(op), "slot");
                    quote!(#receiver.__state.#slot.pending())
                }
                "selected-file" | "selected-files" => {
                    let selection = native_dialog_member(owner(op), "selection");
                    let getter = ident(value);
                    quote!(#receiver.__state.#selection.#getter())
                }
                _ => return Err("unknown native dialog result property".into()),
            },
            OperationKind::ScrollControlRead if observed_scroll_read(op) => {
                let handle = geometry_handle(owner(op));
                let getter = format_ident!("scroll_{}", rust_name(value));
                quote!(#receiver.__state.#handle.#getter())
            }
            OperationKind::ScrollControlRead => {
                let getter = scroll_control_getter(owner(op), value);
                quote!(#receiver.#getter())
            }
            OperationKind::ScaleRotateRead => {
                let handle = scale_rotate_handle(owner(op));
                let metric = match value {
                    "active" => quote!(active),
                    "scale" => quote!(scale),
                    "rotation" => quote!(rotation),
                    "center-x" => quote!(center_x),
                    "center-y" => quote!(center_y),
                    _ => return Err("unknown scale/rotate metric".into()),
                };
                quote!(#receiver.__state.#handle.#metric())
            }
            OperationKind::SwipeRead => {
                let handle = swipe_handle(owner(op));
                let metric = match value {
                    "swiping" => quote!(swiping),
                    "pressed-x" => quote!(pressed_x),
                    "pressed-y" => quote!(pressed_y),
                    "current-x" => quote!(current_x),
                    "current-y" => quote!(current_y),
                    _ => return Err("unknown swipe metric".into()),
                };
                quote!(#receiver.__state.#handle.#metric())
            }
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
            OperationKind::FocusRead => {
                let handle = focus_handle(owner(op));
                let getter = match value {
                    "has-focus" => quote!(has_focus),
                    "focus-within" => quote!(focus_within),
                    _ => return Err("unknown focus state property".into()),
                };
                quote!(#receiver.__state.#handle.#getter())
            }
            OperationKind::Area2DRead => {
                let target = op.attr("owner")?;
                let getter = match value {
                    "overlap-count" => quote!(area_2d_overlap_count),
                    "overlap-handles" => quote!(area_2d_overlap_handles),
                    "overlap-tags" => quote!(area_2d_overlap_tags),
                    _ => return Err("unknown Area2D occupancy property".into()),
                };
                quote!(#receiver.__state.__binding_lifetime.item_mounts().#getter(#target))
            }
            OperationKind::GameClockRead => {
                let slot = timer_member(op.attr("owner")?, "slot");
                quote!(#receiver.__state.#slot.fixed_tick())
            }
            OperationKind::GameActionRead => {
                let handle = focus_handle(owner(op));
                let method = ident(value);
                let action = arg(0)?;
                if value == "action-axis" {
                    let positive = arg(1)?;
                    quote!(#receiver.__state.#handle.#method(&(#action), &(#positive)))
                } else {
                    quote!(#receiver.__state.#handle.#method(&(#action)))
                }
            }
            OperationKind::ComboPopupRead => {
                let handle = combo_popup_handle(owner(op));
                let getter = ident(value);
                quote!(#receiver.__state.#handle.#getter())
            }
            OperationKind::ButtonPressed => {
                let handle = button_press_handle(owner(op));
                quote!(#receiver.__state.#handle.pressed())
            }
            OperationKind::ButtonChecked => {
                let key = owner(op);
                let method = button_checked_method(key);
                if self.repeated_buttons.contains(key) {
                    let button = self.elements[key];
                    if let Some(action) = action_ref(button) {
                        let read = action_checked_method(action);
                        quote!(#receiver.#read(::core::option::Option::None))
                    } else if has_button_check_state(button) {
                        let read = row_button_binding(key, "checked");
                        quote!(#read())
                    } else {
                        quote!(false)
                    }
                } else {
                    quote!(#receiver.#method())
                }
            }
            OperationKind::ToggleStateRead => {
                let key = owner(op);
                let target = self.elements[key];
                let state = if context.row_toggle_owner == Some(key) {
                    quote!(__xr_read_toggle())
                } else if let Some(link) = target.children_of(OperationKind::RowLink).next() {
                    let field = self.expr_in(self.operand(link, 0)?, context)?;
                    quote!(::xrack_runtime::CheckState::from(#field))
                } else {
                    let method = toggle_state_method(key);
                    quote!(#receiver.#method())
                };
                if value == "checked" {
                    quote!(((#state) == ::xrack_runtime::CheckState::Checked))
                } else {
                    state
                }
            }
            OperationKind::NumericValueRead => {
                let key = owner(op);
                let control = self.elements[key];
                if let Some(link) = control
                    .children_of(OperationKind::RowLink)
                    .find(|link| link.attr("name") == Ok(value))
                {
                    self.expr_in(self.operand(link, 0)?, context)?
                } else {
                    let method = numeric_value_method(key, value);
                    quote!(#receiver.#method())
                }
            }
            OperationKind::ComboStateRead => {
                let method = combo_state_method(owner(op), value);
                quote!(#receiver.#method())
            }
            OperationKind::RangePositionRead => {
                let method = range_position_method(owner(op), value);
                quote!(#receiver.#method())
            }
            OperationKind::RadioChecked => {
                let group = self.elements[value];
                let method = radio_choice_method(value);
                if group.require_item_kind() == Ok(ItemKind::RadioGroup) {
                    let key = owner(op);
                    let declaration = scene_children(group)
                        .position(|child| element_key(child) == Ok(key))
                        .ok_or("unknown radio option")?;
                    let row = if self.elements[key]
                        .children_of(OperationKind::Repeat)
                        .next()
                        .is_some()
                    {
                        context.row_index()
                    } else {
                        quote!(0usize)
                    };
                    quote!((#receiver.#method() == ::core::option::Option::Some((#declaration, #row))))
                } else {
                    let index = context.row_index();
                    quote!((#receiver.#method() == ::core::option::Option::Some(#index)))
                }
            }
            OperationKind::NavigationCount => {
                let group = self.elements[owner(op)];
                if let Some(page) = scene_children(group).next()
                    && let Some(repeat) = page.children_of(OperationKind::Repeat).next()
                {
                    if self.empty_repeat(page) {
                        quote!(0_i64)
                    } else {
                        let model = self.expr_in(self.operand(repeat, 0)?, context)?;
                        let source =
                            if let Some(repeat) = self.visuals.repeats.get(element_key(page)?) {
                                let field = repeat_field(repeat.index());
                                let visuals = self.visuals.receiver_in(context.receiver);
                                quote!(&*#visuals.#field.resolve_model(|| #model))
                            } else {
                                quote!(&(#model))
                            };
                        quote!(::xrack_runtime::ListModel::row_count(#source).min(4096) as ::core::primitive::i64)
                    }
                } else {
                    let count = Literal::i64_suffixed(scene_children(group).count() as i64);
                    quote!(#count)
                }
            }
            OperationKind::NavigationIndex => {
                let method = navigation_choice_method(owner(op));
                quote!((#receiver.#method().map_or(-1_i64, |index| index as ::core::primitive::i64)))
            }
            OperationKind::NavigationActive => {
                let key = owner(op);
                let item = self.elements[key];
                let group = self.elements[value];
                let method = navigation_choice_method(value);
                let index = if item.children_of(OperationKind::Repeat).next().is_some() {
                    context.row_index()
                } else {
                    let slot = scene_children(group)
                        .position(|child| element_key(child) == Ok(key))
                        .ok_or("unknown navigation item")?;
                    quote!(#slot)
                };
                quote!((#receiver.#method() == ::core::option::Option::Some(#index)))
            }
            OperationKind::TextSelectionRead | OperationKind::TextCommandAvailable => {
                let handle = focus_handle(owner(op));
                let getter = ident(value);
                quote!(#receiver.__state.#handle.#getter())
            }
            OperationKind::TextAccepts | OperationKind::TextValidity => {
                let getter = format_ident!(
                    "__xr_{}_{}",
                    op.name().trim_start_matches("xr."),
                    rust_key(owner(op))
                );
                quote!(#receiver.#getter())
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
            OperationKind::WindowGeometryRead => {
                use xrack_runtime::WindowGeometryProperty;
                let property = WindowGeometryProperty::parse(value)
                    .ok_or("unknown native window geometry property")?;
                if property == WindowGeometryProperty::KeyboardVisible {
                    quote!(#receiver.__state.__window.keyboard_visible())
                } else {
                    let property = format_ident!("{property:?}");
                    quote!(#receiver.__state.__window.geometry_length(::xrack_runtime::WindowGeometryProperty::#property))
                }
            }
            OperationKind::CheckGroupRead => {
                let read = check_group_method(owner(op), "state");
                quote!(#receiver.#read())
            }
            OperationKind::ViewportRead | OperationKind::FlickMotionRead => {
                let handle = viewport_handle(owner(op));
                let getter = ident(value);
                quote!(#receiver.__state.#handle.#getter())
            }
            OperationKind::SceneViewQuery => {
                let handle = geometry_handle(owner(op));
                let kind = ident(value);
                let mut operands = (0..op.operand_count())
                    .map(arg)
                    .collect::<Result<Vec<_>, _>>()?;
                if let Some(selection) = operands.last_mut() {
                    match value {
                        "hit-subset"
                        | "ray-hit-subset"
                        | "hit-node-subset"
                        | "ray-hit-node-subset" => {
                            *selection = quote!(&(#selection).snapshot());
                        }
                        "hit-node"
                        | "ray-hit-node"
                        | "closest-point-node"
                        | "resolve-instance-reference"
                        | "hit-instance-reference"
                        | "ray-hit-instance-reference" => {
                            *selection = quote!(&(#selection));
                        }
                        _ => {}
                    }
                }
                match value {
                    "hit-item" => quote!(#receiver.__state.#handle.scene_item_hit(#(#operands),*)),
                    "hit-scene" => quote!(#receiver.__state.#handle.scene_hit(#(#operands),*)),
                    "hit-scene-all" => {
                        quote!(#receiver.__state.#handle.scene_hit_all(#(#operands),*))
                    }
                    "ray-hit-scene" => {
                        quote!(#receiver.__state.#handle.scene_ray_hit(#(#operands),*))
                    }
                    "ray-hit-scene-all" => {
                        quote!(#receiver.__state.#handle.scene_ray_hit_all(#(#operands),*))
                    }
                    "ray-hit-item" => {
                        quote!(#receiver.__state.#handle.scene_item_ray_hit(#(#operands),*))
                    }
                    "render-stats" => quote!(#receiver.__state.#handle.render_stats()),
                    _ => quote!(#receiver.__state.#handle.scene_view().#kind(#(#operands),*)),
                }
            }
            OperationKind::SpatialPoseQuery => {
                let handle = geometry_handle(owner(op));
                let method = ident(value);
                let point = arg(0)?;
                let camera = xrack_syntax::builtins::camera_viewport_method(value).is_some();
                let receiver = if camera {
                    quote!(#receiver.__state.#handle)
                } else {
                    quote!(#receiver.__state.#handle.spatial_pose())
                };
                let fallback = if op.operand_count() == 2 {
                    arg(1)?
                } else if camera {
                    quote!(::xrack_runtime::Point3D::default())
                } else {
                    quote!(__xr_coordinate)
                };
                quote!({
                    let __xr_coordinate = #point;
                    let __xr_fallback = #fallback;
                    #receiver.#method(__xr_coordinate).unwrap_or(__xr_fallback)
                })
            }
            OperationKind::Camera2DQuery => {
                let handle = geometry_handle(owner(op));
                let point = arg(0)?;
                let to_world = value == "map-to-world";
                let fallback = if op.operand_count() == 2 {
                    arg(1)?
                } else {
                    quote!(::xrack_runtime::Point2D::default())
                };
                quote!(#receiver.__state.#handle.camera_2d_map(#point, #to_world, #fallback))
            }
            OperationKind::GeometryRead => {
                let handle = geometry_handle(owner(op));
                if value == "screen-center" {
                    quote!(#receiver.__state.#handle.camera_2d_center())
                } else if value == "layout-ready" {
                    quote!(#receiver.__state.#handle.ready())
                } else if value == "preload-ready" {
                    quote!(#receiver.__state.#handle.preload_ready())
                } else if let Some(axis) = xrack_syntax::builtins::scene_texture_size_axis(value) {
                    quote!(#receiver.__state.#handle.scene_texture_size(#axis))
                } else if value == "node-reference" {
                    quote!(#receiver.__state.#handle.spatial_node_reference())
                } else if let Some(bounds) = SpatialBoundsProperty::from_name(value) {
                    let world = bounds == SpatialBoundsProperty::World;
                    quote!(#receiver.__state.#handle.spatial_bounds(#world))
                } else if xrack_syntax::builtins::scene_node_pose_property(value).is_some() {
                    let method = ident(value);
                    quote!(#receiver.__state.#handle.spatial_pose().#method())
                } else if xrack_syntax::builtins::character_state_property(value).is_some() {
                    let method = format_ident!("character_{}", ident(value));
                    quote!(#receiver.__state.#handle.#method())
                } else {
                    let metric = xrack_runtime::GeometryMetric::from_name(value)
                        .ok_or("unknown geometry metric")?;
                    let variant = format_ident!("{}", format!("{metric:?}"));
                    quote!(#receiver.__state.#handle.read(::xrack_runtime::GeometryMetric::#variant))
                }
            }
            OperationKind::Trigger3DRead => {
                let handle = geometry_handle(owner(op));
                let getter = match value {
                    "overlap-count" => quote!(trigger_overlap_count),
                    "overlap-handles" => quote!(trigger_overlap_handles),
                    _ => return Err("unknown Trigger3D occupancy property".into()),
                };
                quote!(#receiver.__state.#handle.#getter())
            }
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
            OperationKind::StackRead => {
                let snapshot = stack_snapshot_method(owner(op));
                let snapshot = quote!(#receiver.#snapshot());
                match StackRead::from_operation(op)? {
                    StackRead::CurrentPage => quote!(#snapshot.current_page()),
                    StackRead::RoutePath => quote!(#snapshot.route_path()),
                    StackRead::Depth => quote!(#snapshot.depth() as ::core::primitive::i64),
                    StackRead::CanGoBack => quote!(#snapshot.can_go_back()),
                    StackRead::PageActive(route) => quote!(#snapshot.page_active(#route)),
                    StackRead::PageIndex(route) => quote!(#snapshot.page_index(#route)),
                }
            }
            OperationKind::LoaderExternalScene => {
                let slot = external_loader_slot(owner(op));
                let source = arg(0)?;
                let method = if self
                    .elements
                    .get(owner(op))
                    .is_some_and(|element| element.item_kind() == Some(ItemKind::Loader3D))
                {
                    format_ident!("mounted_scene_model")
                } else {
                    format_ident!("scene_model")
                };
                quote!(#receiver.__state.__visuals.#slot.#method(&#source).unwrap_or_default())
            }
            OperationKind::Loader3DExternalScene => {
                let slot = external_loader_slot(owner(op));
                let source = arg(0)?;
                let placement = scene_mount_placement(1)?;
                quote!(#receiver.__state.__visuals.#slot.mounted_scene(&#source)
                    .map(|(scene, mount)| mount.place_scene_with_appearance(scene, #placement))
                    .unwrap_or_default())
            }
            OperationKind::Repeater3DScene => {
                let Some((repeat, row)) = self.scene_repeater(owner(op))? else {
                    return Ok(quote!(::core::default::Default::default()));
                };
                let field = repeat_field(repeat.index());
                let model = self.expr_in(self.operand(row, 0)?, context)?;
                let factory = self.repeat_delegate_factory_in(repeat, row, None, receiver)?;
                let placement = if op.operand_count() == 0 {
                    quote!(::core::option::Option::None)
                } else {
                    let placement = scene_mount_placement(0)?;
                    quote!(::core::option::Option::Some(#placement))
                };
                quote!(#receiver.__state.__visuals.#field.scene_model_placed(
                    || #model,
                    #factory,
                    |delegates| ::xrack_runtime::Component::exported_scene3d(&delegates.0),
                    #placement,
                ))
            }
            OperationKind::LoaderScene | OperationKind::Loader3DScene => {
                let owner = owner(op);
                let slot = loader_slot(owner);
                let selection = arg(0)?;
                let explicit_placement = op.kind() == OperationKind::Loader3DScene;
                let export = if explicit_placement
                    || self
                        .elements
                        .get(owner)
                        .is_some_and(|element| element.item_kind() == Some(ItemKind::Loader3D))
                {
                    let placement = if explicit_placement {
                        scene_mount_placement(1)?
                    } else {
                        quote!(::core::default::Default::default())
                    };
                    quote!(|delegates| {
                        let scene = ::xrack_runtime::Component::exported_scene3d(&delegates.0)?;
                        Some(
                            delegates
                                .0
                                .__state
                                .__binding_lifetime
                                .loader_mount()
                                .place_scene_with_appearance(scene, #placement),
                        )
                    })
                } else {
                    quote!(|delegates| ::xrack_runtime::Component::exported_scene3d(&delegates.0))
                };
                let cases = self.visuals.repeats.values().filter_map(|repeat| {
                    let (loader, index) = repeat.loader?;
                    if loader != owner {
                        return None;
                    }
                    let storage = repeat.storage_type(&rust_name(self.component_name));
                    let selection = Literal::i64_unsuffixed(index as i64);
                    Some(quote! {
                        #selection => #receiver.__state.__visuals.#slot.read_mounted::<#storage>(#index)
                            .and_then(|repeater| repeater.with_event_row(
                                || 1, 0, ::xrack_runtime::ListModel::row_key(&1i64, 0), false,
                                #export,
                            ).flatten()),
                    })
                });
                quote!((match #selection { #(#cases)* _ => ::core::option::Option::None }).unwrap_or_default())
            }
            OperationKind::TableSelectionRead
            | OperationKind::TableSortRead
            | OperationKind::TableHistoryRead => {
                let key = owner(op);
                if self.trees.contains_key(key) {
                    let method = tree_selection_info_method(key);
                    let count = quote!(#receiver.#method(::core::option::Option::None).0);
                    return match TableRead::from_operation(op)? {
                        TableRead::SelectionCount => Ok(count),
                        TableRead::HasSelection => Ok(quote!(#count != 0)),
                        _ => Err("unsupported tree selection query".into()),
                    };
                }
                if self.elements.get(key).is_some_and(|view| {
                    matches!(
                        view.require_item_kind(),
                        Ok(ItemKind::ListView | ItemKind::GridView | ItemKind::StandardListView)
                    )
                }) {
                    let method = list_selection_info_method(key);
                    return match TableRead::from_operation(op)? {
                        TableRead::SelectionCount => Ok(quote!(#receiver.#method(-1).0)),
                        TableRead::HasSelection => Ok(quote!(#receiver.#method(-1).0 != 0)),
                        _ => Err("unsupported list selection query".into()),
                    };
                }
                let snapshot = table_selection_snapshot_method(key);
                let selection = table_selection_field(key);
                let field = table_sort_field(key);
                let sort = quote!(#receiver.__state.#field.get(|| None));
                match TableRead::from_operation(op)? {
                    TableRead::CurrentColumn => {
                        quote!(#receiver.#snapshot().current_column_index())
                    }
                    TableRead::SelectionCount => quote!(#receiver.#snapshot().selection_count()),
                    TableRead::HasSelection => quote!(!#receiver.#snapshot().is_empty()),
                    TableRead::SelectionActive => quote!(
                        #receiver.__state.#selection.dragging() || #receiver.#snapshot().drag_range().is_some()
                    ),
                    TableRead::SelectionDragging => quote!(#receiver.__state.#selection.dragging()),
                    TableRead::SortColumn => {
                        quote!(::xrack_runtime::TableSort::column_index(#sort))
                    }
                    TableRead::SortDescending => {
                        quote!(::xrack_runtime::TableSort::is_descending(#sort))
                    }
                    TableRead::History { redo } => {
                        let table = *self.elements.get(key).ok_or("missing history table")?;
                        if table_history_item(table)?.is_some() {
                            let method = table_history_method(key, "available");
                            quote!(#receiver.#method(#redo))
                        } else {
                            quote!(false)
                        }
                    }
                }
            }
            OperationKind::ListRowSelected => {
                let method = list_selection_info_method(owner(op));
                let row = arg(0)?;
                quote!(#receiver.#method(#row).1)
            }
            OperationKind::TreeSelectionKeys | OperationKind::ListSelectionKeys => {
                let method = if op.kind() == OperationKind::TreeSelectionKeys {
                    tree_selection_keys_method(owner(op))
                } else {
                    list_selection_keys_method(owner(op))
                };
                quote!(#receiver.#method())
            }
            OperationKind::SplitStateRead => {
                let save = split_save_method(owner(op));
                quote!(#receiver.#save())
            }
            OperationKind::SplitResizing => {
                let state = split_state_field(owner(op));
                quote!(#receiver.__state.#state.handle().resizing())
            }
            OperationKind::TreeQuery => {
                if matches!(value, "is-row-selected" | "is-key-selected") {
                    let method = tree_selection_info_method(owner(op));
                    let lookup = if value == "is-row-selected" {
                        quote!(Row)
                    } else {
                        quote!(Key)
                    };
                    let index = arg(0)?;
                    return Ok(quote!(#receiver.#method(::core::option::Option::Some(
                        ::xrack_runtime::TreeSelectionLookup::#lookup(#index)
                    )).1));
                }
                let snapshot = tree_snapshot_method(owner(op));
                let key = arg(0)?;
                let method = match value {
                    "is-expanded" => quote!(is_expanded),
                    "depth" => quote!(query_depth),
                    "row-for-key" => quote!(query_row),
                    _ => return Err("unknown tree query".into()),
                };
                quote!({
                    let __xr_key = #key;
                    #receiver.#snapshot().#method(__xr_key)
                })
            }
            OperationKind::ListSelectionRead => {
                let method = list_selected_index_method(owner(op));
                quote!(#receiver.#method())
            }
            OperationKind::ViewCount => {
                let method = view_count_method(owner(op));
                let source = value == "source-row-count";
                quote!(#receiver.#method(#source))
            }
            OperationKind::ViewIndex => {
                if value == "view-index-for-key" {
                    let method = list_key_index_method(owner(op));
                    let key = arg(0)?;
                    return Ok(quote!(#receiver.#method(#key)));
                }
                let method = view_index_method(owner(op));
                let index = arg(0)?;
                let direction =
                    xrack_runtime::ViewIndex::parse(value).ok_or("unknown view index query")?;
                let direction = format_ident!("{direction:?}");
                quote! {
                    ::xrack_runtime::ViewIndex::#direction.query(#index, |index, direction| #receiver.#method(index, direction))
                }
            }
            OperationKind::Call => {
                from_host(self.callback_call(op, value, context)?, &value_type(op)?)
            }
            OperationKind::LoopParam => {
                let name = parameter_ident(value);
                quote!(#name.clone())
            }
            OperationKind::Param => {
                let name = parameter_ident(value);
                if context.repeat_parameters || context.combo_option && value == "option-data" {
                    quote!(#name())
                } else {
                    from_host(quote!(#name.clone()), &value_type(op)?)
                }
            }
            OperationKind::Cast => {
                let arg = arg(0)?;
                quote!((#arg as ::core::primitive::f64))
            }
            OperationKind::PhysicsFunction => {
                let kind = PhysicsFunction::parse(value).ok_or("unknown physics function")?;
                let mut args = (0..op.operand_count())
                    .map(arg)
                    .collect::<Result<Vec<_>, _>>()?;
                let group_index = match (kind, args.len()) {
                    (PhysicsFunction::SyncScene | PhysicsFunction::SyncOwnedScene, 4) => Some(3),
                    (
                        PhysicsFunction::SyncBodies
                        | PhysicsFunction::SyncOwnedBodies
                        | PhysicsFunction::BodyById
                        | PhysicsFunction::JointById,
                        3,
                    ) => Some(2),
                    _ => None,
                };
                if let Some(index) = group_index {
                    let group = &args[index];
                    args[index] = quote!(&(#group));
                }
                if kind.syncs_body_declarations() {
                    let ty = value_type(self.operand(op, 1)?)?;
                    let fields = self.scene_record_fields(&ty);
                    let shapes = fields
                        .iter()
                        .find(|field| field.name == "shapes")
                        .ok_or("missing body collision shapes")?;
                    let [position, size, angles, mesh] =
                        physics_shape_fields(self.scene_record_fields(&shapes.ty));
                    let body_kind = ident("body-kind");
                    let rotation = scene_field(
                        fields,
                        "rotation",
                        "row",
                        quote!(::xrack_runtime::Vector3D::default()),
                    );
                    let has_field = |name| fields.iter().any(|field| field.name == name);
                    let orientation = if has_field("orientation") {
                        quote!(::core::option::Option::Some(row.orientation))
                    } else {
                        quote!(::core::option::Option::None)
                    };
                    let optional_pair = |first, second, first_default, second_default| {
                        if has_field(first) || has_field(second) {
                            let first = scene_field(fields, first, "row", first_default);
                            let second = scene_field(fields, second, "row", second_default);
                            quote!(::core::option::Option::Some((#first, #second)))
                        } else {
                            quote!(::core::option::Option::None)
                        }
                    };
                    let collision = optional_pair(
                        "collision-layer",
                        "collision-mask",
                        quote!(1i64),
                        quote!(4294967295i64),
                    );
                    let axis_locks = optional_pair(
                        "linear-axis-lock",
                        "angular-axis-lock",
                        quote!(0i64),
                        quote!(0i64),
                    );
                    let mass = scene_field(fields, "mass", "row", quote!(1.0));
                    let friction = scene_field(fields, "friction", "row", quote!(0.5));
                    let restitution = scene_field(fields, "restitution", "row", quote!(0.0));
                    let model = args.get(1).ok_or("missing body declarations")?;
                    args[1] = quote!((#model).inspect_rows(0, ::core::primitive::usize::MAX, |row| {
                        ::xrack_runtime::PhysicsBodySpec {
                            id: row.id.clone(),
                            kind: row.#body_kind.clone(),
                            position: row.position,
                            rotation: #rotation,
                            orientation: #orientation,
                            collision: #collision,
                            axis_locks: #axis_locks,
                            shapes: row.shapes.inspect_rows(0, ::core::primitive::usize::MAX, |shape| {
                                ::xrack_runtime::PhysicsShapeSpec {
                                    shape: shape.shape.clone(),
                                    position: #position,
                                    size: #size,
                                    angles: #angles,
                                    mesh: (#mesh).to_owned(),
                                }
                            }).1,
                            mass: #mass,
                            friction: #friction,
                            restitution: #restitution,
                        }
                    }).1);
                    if kind.syncs_joint_declarations() {
                        let ty = value_type(self.operand(op, 2)?)?;
                        let fields = self.scene_record_fields(&ty);
                        let joint_kind = ident("joint-kind");
                        let first_anchor = ident("first-anchor");
                        let second_anchor = ident("second-anchor");
                        let rotation = |name| {
                            scene_field(
                                fields,
                                name,
                                "row",
                                quote!(::xrack_runtime::Vector3D::default()),
                            )
                        };
                        let bound = |name| {
                            if fields.iter().any(|field| field.name == name) {
                                let field = ident(name);
                                quote!(::core::option::Option::Some(row.#field))
                            } else {
                                quote!(::core::option::Option::None)
                            }
                        };
                        let first_rotation = rotation("first-rotation");
                        let second_rotation = rotation("second-rotation");
                        let min = bound("min");
                        let max = bound("max");
                        let model = args.get(2).ok_or("missing joint declarations")?;
                        args[2] = quote!((#model).inspect_rows(0, ::core::primitive::usize::MAX, |row| {
                            ::xrack_runtime::PhysicsJointSpec {
                                id: row.id.clone(), kind: row.#joint_kind.clone(),
                                first: row.first.clone(), second: row.second.clone(),
                                first_anchor: row.#first_anchor, second_anchor: row.#second_anchor,
                                first_rotation: #first_rotation, second_rotation: #second_rotation,
                                min: #min, max: #max,
                            }
                        }).1);
                    }
                    args.push(quote!(__xr_scene_mesh));
                } else if matches!(kind, PhysicsFunction::BodyById | PhysicsFunction::JointById) {
                    let id = args.get(1).ok_or("missing physics declaration id")?;
                    args[1] = quote!(&(#id));
                } else if kind.uses_shape_list() {
                    let ty = value_type(self.operand(op, 3)?)?;
                    let schema = self.scene_record_fields(&ty);
                    let model = args.get(3).ok_or("missing collision shapes")?;
                    let [position, size, angles, mesh] = physics_shape_fields(schema);
                    args[3] = quote!(::xrack_runtime::PhysicsCollider3D::prepare(&(#model), |shape| {
                        ::xrack_runtime::PhysicsShape3D::new_with_mesh(
                            &shape.shape, #position, #size, #angles, &#mesh, __xr_scene_mesh,
                        )
                    }));
                    if let Some(filter_offset) = kind.query_filter_offset() {
                        let filter_args = args.split_off(filter_offset);
                        args.push(
                            quote!(::xrack_runtime::PhysicsQueryFilter3D::new(#(#filter_args),*)),
                        );
                    }
                }
                if kind == PhysicsFunction::SightExposure {
                    let [
                        world,
                        origin,
                        forward,
                        fov,
                        distance,
                        samples,
                        mask,
                        ignore,
                        target,
                    ] = args.as_slice()
                    else {
                        return Err("invalid sight exposure arguments".into());
                    };
                    quote!({
                        let __xr_samples = #samples;
                        if __xr_samples.len() > ::xrack_runtime::MAX_PHYSICS_SIGHT_SAMPLES {
                            0.0
                        } else {
                            (#world).sight_exposure(
                                #origin, #forward, [#fov, #distance],
                                __xr_samples.snapshot().into_iter().map(
                                    |row| ::xrack_runtime::PhysicsSightSample3D {
                                        position: row.position,
                                        weight: row.weight,
                                    }),
                                ::xrack_runtime::PhysicsQueryFilter3D::new(#mask, #ignore, false),
                                #target,
                            )
                        }
                    })
                } else if kind == PhysicsFunction::ApplyBuoyancy {
                    quote!({
                        let (__xr_world, __xr_body, center, size, density, drag, flow, __xr_samples) =
                            (#(#args),*);
                        if __xr_samples.len() > ::xrack_runtime::MAX_BUOYANCY_SAMPLES {
                            -1.0
                        } else {
                            __xr_world.apply_buoyancy(
                                __xr_body,
                                ::xrack_runtime::PhysicsFluid3D { center, size, density, drag, flow },
                                __xr_samples.snapshot().into_iter().map(
                                    |row| ::xrack_runtime::PhysicsBuoyancySample3D {
                                        position: row.position, height: row.height, volume: row.volume,
                                    }),
                            )
                        }
                    })
                } else if kind == PhysicsFunction::RestoreMotion {
                    quote!({
                        let (__xr_world, __xr_bodies) = (#(#args),*);
                        let __xr_motions: ::std::vec::Vec<_> = __xr_bodies.snapshot().into_iter().map(|row| {
                            ::xrack_runtime::PhysicsBodyMotion3D {
                                body: row.body,
                                position: row.position,
                                orientation: row.orientation,
                                velocity: row.velocity,
                                angular_velocity: row.angular_velocity,
                            }
                        }).collect();
                        __xr_world.restore_motion(&__xr_motions)
                    })
                } else if kind == PhysicsFunction::SetForceFields {
                    quote!({
                        let (__xr_world, __xr_fields) = (#(#args),*);
                        __xr_fields.len() <= ::xrack_runtime::MAX_PHYSICS_FORCE_FIELDS
                            && __xr_world.set_force_fields(
                                __xr_fields.snapshot().into_iter().map(|row| {
                                    ::xrack_runtime::PhysicsForceField3D {
                                        center: row.center, size: row.size, rotation: row.rotation,
                                        radius: row.radius, acceleration: row.acceleration,
                                        attraction: row.attraction, drag: row.drag,
                                        group_mask: row.group_mask, priority: row.priority,
                                        replace_gravity: row.replace_gravity,
                                    }
                                }),
                            )
                    })
                } else if kind == PhysicsFunction::CaptureGroupMotion {
                    let [world, group] = args.as_slice() else {
                        return Err("invalid group motion capture arguments".into());
                    };
                    quote!(::xrack_runtime::VecModel::from((#world).capture_group_motion(&(#group))))
                } else if kind == PhysicsFunction::RestoreGroupMotion {
                    let [world, group, tokens] = args.as_slice() else {
                        return Err("invalid group motion restore arguments".into());
                    };
                    quote!((#world).restore_group_motion(&(#group), &(#tokens).snapshot()))
                } else if kind == PhysicsFunction::New {
                    quote!(::xrack_runtime::PhysicsWorld3D::new(#(#args),*))
                } else if kind == PhysicsFunction::SyncOwnedBodies {
                    let (world, inputs) =
                        args.split_first().ok_or("missing owned physics world")?;
                    quote!(#receiver.__state.__binding_lifetime.sync_owned_bodies(&(#world), #(#inputs),*))
                } else if kind == PhysicsFunction::SyncOwnedScene {
                    let (world, inputs) =
                        args.split_first().ok_or("missing owned physics world")?;
                    quote!(#receiver.__state.__binding_lifetime.sync_owned_scene(&(#world), #(#inputs),*))
                } else {
                    let (world, inputs) = args.split_first().ok_or("missing physics world")?;
                    let method = if group_index.is_some() {
                        ident(&format!("{}_in_group", kind.name().replace('-', "_")))
                    } else if kind == PhysicsFunction::WarpBody && inputs.len() == 4 {
                        ident("warp_body_through")
                    } else {
                        ident(&kind.name().replace('-', "_"))
                    };
                    let call = quote!((#world).#method(#(#inputs),*));
                    if kind.result().list_item().is_some() {
                        quote!(::xrack_runtime::VecModel::from(#call))
                    } else {
                        call
                    }
                }
            }
            OperationKind::GeometryFunction => {
                let kind = GeometryFunction::parse(value).ok_or("unknown geometry function")?;
                let args = (0..op.operand_count())
                    .map(arg)
                    .collect::<Result<Vec<_>, _>>()?;
                use GeometryFunction::*;
                let instance_pose = |fields: &[Parameter]| {
                    let field = |name, default| scene_field(fields, name, "row", default);
                    let position = field("position", quote!(defaults.position));
                    let scale = field("scale", quote!(defaults.scale));
                    let rotation = field("rotation", quote!(defaults.rotation));
                    let orientation = if fields.iter().any(|field| field.name == "orientation") {
                        quote!(::core::option::Option::Some(row.orientation))
                    } else {
                        quote!(::core::option::Option::None)
                    };
                    quote!(position: #position, scale: #scale, rotation: #rotation, orientation: #orientation,)
                };
                let optional_layers = |tail: &[TokenStream]| {
                    tail.first().map_or_else(
                        || quote!(::core::option::Option::None),
                        |mask| quote!(::core::option::Option::Some(#mask)),
                    )
                };
                let query_model = |model: &TokenStream, cameras_only| {
                    let ty = value_type(self.operand(op, 0)?)?;
                    if ty == Type::SceneModel3D {
                        return Ok::<TokenStream, String>(quote!((#model)));
                    }
                    Ok(project_scene_objects(
                        model,
                        &ty,
                        self.scene_record_fields(&ty),
                        self.records,
                        cameras_only,
                        kind == Fragment3D,
                        kind == Prepare3D,
                    ))
                };
                match (kind, args.as_slice()) {
                    (GridIndices3D, [columns, count]) => {
                        quote!(::xrack_runtime::scene3d::grid_indices(#columns, #count))
                    }
                    (QuaternionIdentity, []) => quote!(::xrack_runtime::Quaternion3D::IDENTITY),
                    (QuaternionNew, [x, y, z, w]) => {
                        quote!(::xrack_runtime::Quaternion3D::new(#x, #y, #z, #w))
                    }
                    (QuaternionAxisAngle, [axis, degrees]) => {
                        quote!(::xrack_runtime::Quaternion3D::from_axis_angle(#axis, #degrees))
                    }
                    (QuaternionEuler, [angles]) => {
                        quote!(::xrack_runtime::Quaternion3D::from_euler(#angles))
                    }
                    (QuaternionLookRotation, [forward, up @ ..]) => {
                        let up = up.first().cloned().unwrap_or_else(|| {
                            quote!(::xrack_runtime::Vector3D::new(0.0, 1.0, 0.0))
                        });
                        quote!(::xrack_runtime::Quaternion3D::look_rotation(#forward, #up))
                    }
                    (QuaternionLookAt, [from, target, up @ ..]) => {
                        let up = up.first().cloned().unwrap_or_else(|| {
                            quote!(::xrack_runtime::Vector3D::new(0.0, 1.0, 0.0))
                        });
                        quote!(::xrack_runtime::Quaternion3D::look_at(#from, #target, #up))
                    }
                    (QuaternionCompose, [first, next]) => quote!((#first).then(#next)),
                    (QuaternionInverse, [rotation]) => quote!((#rotation).inverse()),
                    (QuaternionSlerp, [from, to, progress]) => {
                        quote!((#from).slerp(#to, #progress))
                    }
                    (QuaternionRotate, [rotation, vector]) => quote!((#rotation).rotate(#vector)),
                    (QuaternionTrack, [keys]) => quote! {
                        __XR_SCENE_PROJECTIONS.with(|cache| cache.rotation_track(&(#keys), |key| {
                            ::core::option::Option::Some((key.time, key.orientation))
                        }))
                    },
                    (QuaternionTrackKeys, keys) => {
                        let (pairs, remainder) = keys.as_chunks::<2>();
                        if pairs.is_empty() || !remainder.is_empty() {
                            return Err("invalid rotation track key pairs".into());
                        }
                        let pairs = pairs
                            .iter()
                            .map(|[time, orientation]| quote!((#time, #orientation)));
                        quote!(::xrack_runtime::RotationTrack3D::new(
                            ::std::vec![#(#pairs),*]
                        ))
                    }
                    (QuaternionSample, [track, time]) => quote!((#track).sample(#time)),
                    (MaterialMapNames3D, [material]) => quote!((#material).map_names()),
                    (MaterialMap3D, [material, role]) => quote!((#material).map(&(#role))),
                    (MaterialWithMap3D, [material, role, map]) => {
                        quote!((#material).with_map(&(#role), &(#map)))
                    }
                    (MaterialWithoutMap3D, [material, role]) => {
                        quote!((#material).without_map(&(#role)))
                    }
                    (CreateMaterial3D | MaterialWithProperties3D, [base @ .., properties]) => {
                        let ty = value_type(self.operand(op, base.len())?)?;
                        let style =
                            project_scene_material_value(quote!(&(#properties)), &ty, self.records)
                                .ok_or("missing 3D material property record")?;
                        match base {
                            [] => quote!(::xrack_runtime::MeshMaterial3D::from_style(#style)),
                            [material] => quote!((#material).with_style(#style)),
                            _ => return Err("invalid 3D material property arguments".into()),
                        }
                    }
                    (MeshMaterial3D, [asset, slot, variant @ ..]) => {
                        let variant = variant
                            .first()
                            .map_or_else(|| quote!(""), |value| quote!(&(#value)));
                        if value_type(self.operand(op, 0)?)? == Type::String {
                            quote!({
                                let __key = #asset;
                                let __slot = &(#slot);
                                let __variant = #variant;
                                __xr_scene_mesh(&__key).map_or_else(
                                    ::core::default::Default::default,
                                    |asset| asset.material(__slot, __variant),
                                )
                            })
                        } else {
                            quote!((#asset).material(&(#slot), #variant))
                        }
                    }
                    (MeshAnimationNode3D, [asset, clip, time, selector]) => {
                        if value_type(self.operand(op, 0)?)? == Type::String {
                            quote!({
                                let __key = #asset;
                                let __clip = #clip;
                                let __time = #time;
                                let __selector = #selector;
                                __xr_scene_mesh(&__key).map_or_else(
                                    ::core::default::Default::default,
                                    |asset| asset.animation_node(&__clip, __time, &__selector),
                                )
                            })
                        } else {
                            quote!((#asset).animation_node(&(#clip), #time, &(#selector)))
                        }
                    }
                    (kind, [asset, selector @ ..]) if kind.uses_mesh_asset() => {
                        let static_key = value_type(self.operand(op, 0)?)? == Type::String;
                        let optional = |fallback| {
                            selector
                                .first()
                                .map_or_else(|| quote!(#fallback), |value| quote!(&(#value)))
                        };
                        let (method, input) = match (kind, selector) {
                            (MeshNodeIndices3D, _) => (quote!(node_indices), Some(optional("all"))),
                            (MeshNode3D, [value]) => {
                                if value_type(self.operand(op, 1)?)? == Type::Int {
                                    (quote!(node_at), Some(quote!(#value)))
                                } else {
                                    (quote!(node), Some(quote!(&(#value))))
                                }
                            }
                            (MeshMaterialSlots3D, _) => {
                                (quote!(material_slot_selectors), Some(optional("")))
                            }
                            (MeshMaterialVariants3D, []) => {
                                (quote!(material_variant_selectors), None)
                            }
                            (MeshAnimationClips3D, []) => (quote!(animation_clip_selectors), None),
                            (MeshTextureSelectors3D, []) => (quote!(texture_selectors), None),
                            (MeshTexture3D, [selector]) => {
                                (quote!(texture), Some(quote!(&(#selector))))
                            }
                            (MeshAnimationDuration3D, [clip]) => {
                                (quote!(animation_duration), Some(quote!(&(#clip))))
                            }
                            _ => return Err("invalid mesh asset query".into()),
                        };
                        if static_key {
                            let (binding, argument) = input.map_or_else(
                                || (TokenStream::new(), TokenStream::new()),
                                |input| (quote!(let __selector = #input;), quote!(__selector)),
                            );
                            quote!({
                                let __key = #asset;
                                #binding
                                __xr_scene_mesh(&__key).map_or_else(::core::default::Default::default, |asset| {
                                    asset.#method(#argument)
                                })
                            })
                        } else {
                            quote!((#asset).#method(#input))
                        }
                    }
                    (SceneNode3D, [model, object, selector]) => {
                        let scene = query_model(model, false)?;
                        if value_type(self.operand(op, 2)?)? == Type::Int {
                            quote!((#scene).scene_node_at(&(#object), #selector))
                        } else {
                            quote!((#scene).scene_node(&(#object), &(#selector)))
                        }
                    }
                    (GeometryStatus3D, [model, object]) => {
                        quote!(::std::string::String::from((#model).geometry_status(&(#object))))
                    }
                    (GeometryError3D, [model, object]) => {
                        quote!(::std::string::String::from((#model).geometry_error(&(#object))))
                    }
                    (Bounds3D, [model, layers @ ..]) => {
                        let scene = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        quote!((#scene).bounds(#layers))
                    }
                    (VectorDot3D, [left, right]) => quote!((#left).dot(#right)),
                    (VectorAngle3D, [left, right]) => quote!((#left).angle_between(#right)),
                    (VectorCross3D, [left, right]) => quote!((#left).cross(#right)),
                    (VectorNormalized3D, [vector]) => quote!((#vector).normalized()),
                    (PlaneHit3D, [ray, point, normal]) => quote!((#ray).plane_hit(#point, #normal)),
                    (SubtreeBounds3D, [model, target, layers @ ..]) => {
                        let scene = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        quote!((#scene).subtree_bounds(&(#target), #layers))
                    }
                    (Combine3D, [shared, local]) => quote!(
                        __XR_SCENE_PROJECTIONS.with(|cache| cache.combine_scenes(&(#shared), &(#local)))
                    ),
                    (NodeReference3D, [model, row]) => quote!((#model).node_reference(#row)),
                    (ResolveSurfaceAnchor3D, [model, anchor]) => {
                        quote!(::xrack_runtime::scene3d::resolve_surface_anchor(&(#model), #anchor))
                    }
                    (ResolveNode3D, [model, reference]) => {
                        quote!((#model).resolve_node(&(#reference)))
                    }
                    (Prepare3D | Fragment3D, [model]) => query_model(model, false)?,
                    (Mount3D, [fragment, key, position, options @ ..]) => {
                        let active = options.first().cloned().unwrap_or_else(|| quote!(true));
                        let orientation = options
                            .get(1)
                            .cloned()
                            .unwrap_or_else(|| quote!(::xrack_runtime::Quaternion3D::IDENTITY));
                        let scale = options.get(2).cloned().unwrap_or_else(|| {
                            quote!(::xrack_runtime::Vector3D::new(1.0, 1.0, 1.0))
                        });
                        quote!((#fragment).mount_fragment(&(#key), #position, #orientation, #scale, #active))
                    }
                    (Attach3D, [scene, parent, child, key, options @ ..]) => {
                        let active = options.first().cloned().unwrap_or_else(|| quote!(true));
                        quote!(__XR_SCENE_PROJECTIONS.with(|cache| cache.attach_scene(
                            &(#scene), &(#parent), &(#child), &(#key), #active,
                        )))
                    }
                    (Repeat3D, [fragment, keys, placements]) => {
                        quote!((#fragment).repeat_fragment(&(#keys).snapshot(), &(#placements)))
                    }
                    (RepeatRows3D, [fragment, model]) => {
                        let ty = value_type(self.operand(op, 1)?)?;
                        let fields = self.scene_record_fields(&ty);
                        let field = |name, default| scene_field(fields, name, "row", default);
                        let pose = instance_pose(fields);
                        let key = if fields.iter().any(|field| field.name == "key") {
                            quote!(::core::option::Option::Some(row.key.as_str()))
                        } else {
                            quote!(::core::option::Option::None)
                        };
                        let active = field("active", quote!(true));
                        quote! {
                            __XR_SCENE_PROJECTIONS.with(|cache| cache.repeat_fragment_rows(
                                &(#fragment), &(#model), |row| {
                                    let defaults = ::xrack_runtime::scene3d::InstanceTableRow::default();
                                    ::xrack_runtime::scene3d::FragmentPlacementRow {
                                        key: #key,
                                        active: #active,
                                        pose: ::xrack_runtime::scene3d::InstanceTableRow {
                                            #pose
                                            ..defaults
                                        },
                                    }
                                }
                            ))
                        }
                    }
                    (Prepare3D, [model, world]) => {
                        let scene = query_model(model, false)?;
                        quote!((#scene).resolve_physics(&(#world)))
                    }
                    (SliceInstanceTable3D, [table, start, count]) => {
                        quote!((#table).slice(#start, #count))
                    }
                    (TableInstance3D, [table, index]) => quote!((#table).instance(#index)),
                    (RandomInstanceTable3D, [settings]) => {
                        let Type::Record(name) = value_type(self.operand(op, 0)?)? else {
                            return Err("expected random instance settings".into());
                        };
                        let fields = self
                            .records
                            .get(name.as_ref())
                            .ok_or("missing random instance settings")?;
                        let random =
                            project_random_instances(settings.clone(), fields, self.records);
                        quote!(::xrack_runtime::InstanceTable3D::from_random(#random))
                    }
                    (PathContains, [path, point, rule]) => {
                        quote!(::xrack_runtime::canvas_path_contains(&(#path), #point, #rule))
                    }
                    (CanvasGradientEmpty, []) => quote!(::xrack_runtime::Brush::canvas_gradient()),
                    (CanvasGradientStop, [gradient, offset, color]) => {
                        quote!((#gradient).with_canvas_stop(#offset, #color))
                    }
                    (Matrix2D, [a, b, c, d, x, y]) => {
                        quote!(::xrack_runtime::Transform2D::from_coefficients(
                            [#a, #b, #c, #d, (#x).0, (#y).0]
                        ))
                    }
                    (TextureTransparent, [width, height]) => {
                        quote!(::xrack_runtime::TextureData2D::transparent(#width, #height))
                    }
                    (CanvasPutImageRegion, [pixels, x, y, width, height]) => {
                        quote!(::xrack_runtime::canvas_put_image_region(&(#pixels), [#x, #y, #width, #height]))
                    }
                    (CanvasImageUrl, [directory, source]) => {
                        quote!(::xrack_runtime::canvas_image_url(&(#directory), &(#source)))
                    }
                    (CanvasFrameHandle, []) => quote!(::xrack_runtime::canvas_next_frame_handle()),
                    (CanvasFrameTimestamp, []) => {
                        quote!(::xrack_runtime::canvas_frame_timestamp_millis())
                    }
                    (CanvasFrameCutoff, []) => {
                        quote!(::xrack_runtime::canvas_frame_delivery_cutoff())
                    }
                    (kind @ (CanvasPinSource | CanvasSourceItemSize), [source]) => {
                        let Type::Record(record) = value_type(self.operand(op, 0)?)? else {
                            return Err("invalid Canvas snapshot source".into());
                        };
                        let (convert, _) = self.canvas_snapshot_readers(record)?;
                        let function = match kind {
                            CanvasPinSource => quote!(::xrack_runtime::canvas_pin_source_viewport),
                            _ => quote!(::xrack_runtime::canvas_snapshot_source_item_size),
                        };
                        quote!(#function((#convert)(#source)))
                    }
                    (CanvasImageData, [source]) => {
                        quote!(::xrack_runtime::canvas_image_data((#source).into()))
                    }
                    (
                        kind @ (CanvasReadPixels | CanvasReadViewportPixels),
                        [drawing, sources, x, y, width, height, extra @ ..],
                    ) => {
                        let (setup, capture, coordinates) = match (kind, extra) {
                            (CanvasReadPixels, [content]) => (
                                quote!(let __xr_content = #content;),
                                quote!(::xrack_runtime::canvas_read_pixels),
                                quote!(__xr_content,),
                            ),
                            (CanvasReadViewportPixels, []) => (
                                TokenStream::new(),
                                quote!(::xrack_runtime::canvas_read_viewport_pixels),
                                TokenStream::new(),
                            ),
                            _ => return Err("invalid Canvas pixel coordinates".into()),
                        };
                        let (drawing_source, secondary_source, read) =
                            self.canvas_pixel_readers(op)?;
                        quote!({
                            let __xr_drawing = #drawing;
                            let __xr_sources = #sources;
                            let __xr_rect = [#x, #y, #width, #height];
                            #setup
                            #capture(
                                (#drawing_source)(__xr_drawing), __xr_sources.snapshot().into_iter().map(#secondary_source),
                                __xr_rect, #coordinates #read
                            )
                        })
                    }
                    (
                        kind @ (CanvasDataUrl | CanvasSave),
                        [drawing, sources, destination, extra @ ..],
                    ) => {
                        let (drawing_source, secondary_source, read) =
                            self.canvas_pixel_readers(op)?;
                        let (target, result) = match (kind, extra) {
                            (CanvasDataUrl, []) => (
                                quote!(::xrack_runtime::CanvasExportTarget::DataUrl(
                                    &__xr_destination
                                )),
                                quote!(unwrap_or_else(|| ::std::string::String::from("data:,"))),
                            ),
                            (CanvasSave, [width, height]) => (
                                quote!(::xrack_runtime::CanvasExportTarget::File {
                                    path: &__xr_destination, size: [#width, #height],
                                }),
                                quote!(is_some()),
                            ),
                            _ => return Err("invalid Canvas export arguments".into()),
                        };
                        quote!({
                            let __xr_drawing = #drawing;
                            let __xr_sources = #sources;
                            let __xr_destination = #destination;
                            let __xr_target = #target;
                            ::xrack_runtime::canvas_export(
                                (#drawing_source)(__xr_drawing), __xr_sources.snapshot().into_iter().map(#secondary_source),
                                __xr_target, #read
                            ).#result
                        })
                    }
                    (CanvasTextWidth, [text, font]) => {
                        quote!(::xrack_runtime::canvas_text_width(&(#text), &(#font)))
                    }
                    (CanvasTextWidth, [text, font, small_caps]) => {
                        quote!(::xrack_runtime::canvas_text_width_with_small_caps(&(#text), &(#font), #small_caps))
                    }
                    (CanvasTextWidth, [text, font, small_caps, oblique]) => {
                        quote!(::xrack_runtime::canvas_text_width_styled(&(#text), &(#font), #small_caps, #oblique))
                    }
                    (CanvasTextOutline, [text, font]) => {
                        quote!(::xrack_runtime::canvas_text_outline(&(#text), &(#font)))
                    }
                    (CanvasTextOutline, [text, font, small_caps]) => {
                        quote!(::xrack_runtime::canvas_text_outline_with_small_caps(&(#text), &(#font), #small_caps))
                    }
                    (CanvasTextOutline, [text, font, small_caps, oblique]) => {
                        quote!(::xrack_runtime::canvas_text_outline_styled(&(#text), &(#font), #small_caps, #oblique))
                    }
                    (PathTransform, [path, transform]) => {
                        quote!(::xrack_runtime::canvas_transform_path(&(#path), #transform))
                    }
                    (PathTransform, [path, transform, continuation]) => {
                        quote!({
                            let path = #path;
                            let transform = #transform;
                            if #continuation {
                                ::xrack_runtime::canvas_transform_path_continuation(&path, transform)
                            } else {
                                ::xrack_runtime::canvas_transform_path(&path, transform)
                            }
                        })
                    }
                    (PathArc, [center, radius, start, end, clockwise, join]) => {
                        quote!(::xrack_runtime::canvas_arc(#center, #radius, #start, #end, #clockwise, #join))
                    }
                    (PathTangentArc, [current, corner, next, radius]) => {
                        quote!(::xrack_runtime::canvas_tangent_arc(#current, #corner, #next, #radius))
                    }
                    (PathLastPoint, [path]) => {
                        quote!(::xrack_runtime::canvas_path_last_point(&(#path)))
                    }
                    (TileCell, [tiles, columns, column, row]) => {
                        quote!(::xrack_runtime::tile_cell(::xrack_runtime::TileCells::Model(&(#tiles)), #columns, #column, #row))
                    }
                    (TileCellIndex, [tiles, columns, width, height, point]) => {
                        quote!(::xrack_runtime::tile_cell_index(::xrack_runtime::TileCells::Model(&(#tiles)), #columns, [#width, #height], #point))
                    }
                    (
                        kind @ (TileVisibilityPath | TileVisibleCells),
                        [tiles, columns, width, height, source, radius, blocking],
                    ) => {
                        let function = if kind == TileVisibilityPath {
                            quote!(::xrack_runtime::tile_visibility_path)
                        } else {
                            quote!(::xrack_runtime::tile_visible_cells)
                        };
                        quote!(#function(
                            ::xrack_runtime::TileCells::Model(&(#tiles)), #columns, [#width, #height],
                            #source, #radius, ::xrack_runtime::TileCells::Model(&(#blocking)),
                        ))
                    }
                    (TileFogTexture, [states, columns, hidden, remembered]) => {
                        quote!(::xrack_runtime::tile_fog_texture(
                            ::xrack_runtime::TileCells::Model(&(#states)), #columns, #hidden, #remembered,
                        ))
                    }
                    (
                        TileLineOfSight,
                        [tiles, columns, width, height, source, target, blocking],
                    ) => {
                        quote!(::xrack_runtime::tile_line_of_sight(
                            ::xrack_runtime::TileCells::Model(&(#tiles)), #columns, [#width, #height],
                            #source, #target, ::xrack_runtime::TileCells::Model(&(#blocking)),
                        ))
                    }
                    (TileFindPath, [tiles, columns, start, goal, blocking, optional @ ..])
                        if optional.len() <= 2 =>
                    {
                        let diagonal = optional.first().cloned().unwrap_or_else(|| quote!(false));
                        let costs = optional.get(1).map_or_else(
                            || quote!(::xrack_runtime::TileCells::Slice(&[])),
                            |costs| quote!(::xrack_runtime::TileCells::Model(&(#costs))),
                        );
                        quote!(::xrack_runtime::find_tile_path_with_costs(
                            ::xrack_runtime::TileCells::Model(&(#tiles)), #columns, #start, #goal,
                            ::xrack_runtime::TileCells::Model(&(#blocking)), #diagonal, #costs,
                        ))
                    }
                    (
                        TileFindLinkedPath,
                        [tiles, columns, start, goal, blocking, links, optional @ ..],
                    ) if optional.len() <= 2 => {
                        let costs = optional.first().map_or_else(
                            || quote!(::xrack_runtime::TileCells::Slice(&[])),
                            |costs| quote!(::xrack_runtime::TileCells::Model(&(#costs))),
                        );
                        let enter_goal = optional.get(1).cloned().unwrap_or_else(|| quote!(false));
                        quote!(::xrack_runtime::find_linked_tile_path(
                            ::xrack_runtime::TileCells::Model(&(#tiles)), #columns, [#start, #goal],
                            ::xrack_runtime::TileCells::Model(&(#blocking)),
                            ::xrack_runtime::TileCells::Model(&(#links)), #costs, #enter_goal,
                        ))
                    }
                    (
                        kind @ (TileCheckStageRoute | TileFindStageRoute),
                        [tiles, columns, start, goal, links, doors, switches],
                    ) => {
                        let function = if kind == TileCheckStageRoute {
                            quote!(::xrack_runtime::check_stage_route)
                        } else {
                            quote!(::xrack_runtime::find_stage_route)
                        };
                        quote!(#function(
                            ::xrack_runtime::TileCells::Model(&(#tiles)), #columns, [#start, #goal],
                            ::xrack_runtime::TileCells::Model(&(#links)),
                            ::xrack_runtime::TileCells::Model(&(#doors)),
                            ::xrack_runtime::TileCells::Model(&(#switches)),
                        ))
                    }
                    (TileFlowField, [tiles, columns, goals, blocking, optional @ ..])
                        if optional.len() <= 2 =>
                    {
                        let diagonal = optional.first().cloned().unwrap_or_else(|| quote!(false));
                        let costs = optional.get(1).map_or_else(
                            || quote!(::xrack_runtime::TileCells::Slice(&[])),
                            |costs| quote!(::xrack_runtime::TileCells::Model(&(#costs))),
                        );
                        quote!(::xrack_runtime::tile_flow_field(
                            ::xrack_runtime::TileCells::Model(&(#tiles)), #columns,
                            ::xrack_runtime::TileCells::Model(&(#goals)),
                            ::xrack_runtime::TileCells::Model(&(#blocking)), #diagonal, #costs,
                        ))
                    }
                    (
                        TilePlanTraffic,
                        [
                            tiles,
                            columns,
                            starts,
                            goals,
                            blocking,
                            horizon,
                            optional @ ..,
                        ],
                    ) if optional.len() <= 1 => {
                        let budget = optional
                            .first()
                            .cloned()
                            .unwrap_or_else(|| quote!(::xrack_runtime::DEFAULT_TRAFFIC_BUDGET));
                        quote!(::xrack_runtime::plan_tile_traffic(
                            ::xrack_runtime::TileCells::Model(&(#tiles)), #columns,
                            ::xrack_runtime::TileCells::Model(&(#starts)),
                            ::xrack_runtime::TileCells::Model(&(#goals)),
                            ::xrack_runtime::TileCells::Model(&(#blocking)), [#horizon, #budget],
                        ))
                    }
                    (TileReachCosts, [tiles, columns, start, budget, blocking, optional @ ..])
                        if optional.len() <= 2 =>
                    {
                        let model = |index| {
                            optional.get(index).map_or_else(
                                || quote!(::xrack_runtime::TileCells::Slice(&[])),
                                |model| quote!(::xrack_runtime::TileCells::Model(&(#model))),
                            )
                        };
                        let costs = model(0);
                        let occupied = model(1);
                        quote!(::xrack_runtime::tile_reach_costs(
                            ::xrack_runtime::TileCells::Model(&(#tiles)), #columns, #start, #budget,
                            ::xrack_runtime::TileCells::Model(&(#blocking)), #costs, #occupied,
                        ))
                    }
                    (
                        kind @ (FindNavigationPath3D | NearestReachableWaypoint3D),
                        [points, links, start, target @ ..],
                    ) => {
                        let (function, argument) = match (kind, target) {
                            (FindNavigationPath3D, [goal]) => (
                                quote!(::xrack_runtime::scene3d::find_navigation_path),
                                quote!(#goal),
                            ),
                            (NearestReachableWaypoint3D, [position, distance]) => (
                                quote!(
                                    ::xrack_runtime::scene3d::nearest_reachable_navigation_point
                                ),
                                quote!(#position, #distance),
                            ),
                            _ => return Err("invalid navigation query arguments".into()),
                        };
                        let ty = value_type(self.operand(op, 1)?)?;
                        let fields = self.scene_record_fields(&ty);
                        let enabled = scene_field(fields, "enabled", "row", quote!(true));
                        let two_way = scene_field(fields, "two-way", "row", quote!(true));
                        let penalty = scene_field(fields, "penalty", "row", quote!(0.0));
                        quote!(#function(
                            (#points).snapshot().into_iter().map(|point| ::core::option::Option::Some(point.position)),
                            (#links).snapshot().into_iter().map(|row| ::xrack_runtime::scene3d::NavigationEdge3D {
                                from: row.from_node, to: row.to_node, enabled: #enabled, two_way: #two_way, penalty: #penalty,
                            }), #start, #argument,
                        ))
                    }
                    (
                        kind @ (TileMoveBox | TileContactCell),
                        [
                            tiles,
                            columns,
                            width,
                            height,
                            center,
                            half,
                            motion,
                            blocking,
                            options @ ..,
                        ],
                    ) if options.len() <= 4 => {
                        let function = if kind == TileContactCell {
                            quote!(tile_terrain_contact_cell)
                        } else {
                            quote!(move_tile_terrain_box)
                        };
                        let model = |index| {
                            options.get(index).map_or_else(
                                || quote!(::xrack_runtime::TileCells::Slice(&[])),
                                |tiles| quote!(::xrack_runtime::TileCells::Model(&(#tiles))),
                            )
                        };
                        let one_way = model(0);
                        let ignored = options.get(1).cloned().unwrap_or_else(|| quote!(-1));
                        let rise_right = model(2);
                        let rise_left = model(3);
                        quote!(::xrack_runtime::#function(
                            ::xrack_runtime::TileCells::Model(&(#tiles)), #columns, [#width, #height],
                            #center, #half, #motion, ::xrack_runtime::TileTerrain {
                                surfaces: ::xrack_runtime::TileSurfaces {
                                    blocking: ::xrack_runtime::TileCells::Model(&(#blocking)),
                                    one_way: #one_way, ignored_platform_row: #ignored,
                                },
                                rise_right: #rise_right, rise_left: #rise_left,
                            },
                        ))
                    }
                    (
                        TileBoxClear,
                        [
                            tiles,
                            columns,
                            width,
                            height,
                            center,
                            half,
                            blocking,
                            slopes @ ..,
                        ],
                    ) if slopes.len() <= 2 => {
                        let model = |index| {
                            slopes.get(index).map_or_else(
                                || quote!(::xrack_runtime::TileCells::Slice(&[])),
                                |tiles| quote!(::xrack_runtime::TileCells::Model(&(#tiles))),
                            )
                        };
                        let rise_right = model(0);
                        let rise_left = model(1);
                        quote!(::xrack_runtime::tile_box_clear(
                            ::xrack_runtime::TileCells::Model(&(#tiles)), #columns, [#width, #height],
                            #center, #half, ::xrack_runtime::TileTerrain {
                                surfaces: ::xrack_runtime::TileSurfaces {
                                    blocking: ::xrack_runtime::TileCells::Model(&(#blocking)),
                                    one_way: ::xrack_runtime::TileCells::Slice(&[]),
                                    ignored_platform_row: -1,
                                },
                                rise_right: #rise_right, rise_left: #rise_left,
                            },
                        ))
                    }
                    (TextureRgba8, [width, height, pixels]) => {
                        quote!(::xrack_runtime::TextureData2D::from_model(#width, #height, &(#pixels)))
                    }
                    (TexturePixel, [texture, x, y]) => {
                        quote!((#texture).pixel(#x, #y))
                    }
                    (TextureRgbaBytes, [texture]) => quote!((#texture).rgba_bytes()),
                    (VolumeRgba8, [width, height, depth, voxels]) => {
                        quote!(::xrack_runtime::TextureData3D::from_model(#width, #height, #depth, &(#voxels)))
                    }
                    (PrepareInstanceTable3D, [model]) => {
                        let ty = value_type(self.operand(op, 0)?)?;
                        let fields = self.scene_record_fields(&ty);
                        let field = |name, default| scene_field(fields, name, "row", default);
                        let pose = instance_pose(fields);
                        let color = field("color", quote!(defaults.color));
                        let data = ["data-x", "data-y", "data-z", "data-w"]
                            .map(|name| field(name, quote!(0.0)));
                        quote! {
                            __XR_SCENE_PROJECTIONS.with(|cache| cache.instance_table(&(#model), |row| {
                                let defaults = ::xrack_runtime::scene3d::InstanceTableRow::default();
                                ::xrack_runtime::scene3d::InstanceTableRow {
                                    #pose
                                    color: #color,
                                    data: [#(#data),*],
                                }
                            }))
                        }
                    }
                    (Point, [x, y]) => quote!(::xrack_runtime::Point2D::new(#x, #y)),
                    (Point3D, [x, y, z]) => quote!(::xrack_runtime::Point3D::new(#x, #y, #z)),
                    (Vector3D, [x, y, z]) => quote!(::xrack_runtime::Vector3D::new(#x, #y, #z)),
                    (RayHit3D | RayHitAll3D, [model, origin, direction, distance, layers @ ..]) => {
                        let query = if kind == RayHitAll3D {
                            quote!(ray_hit_all)
                        } else {
                            quote!(ray_hit_model)
                        };
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        quote!(::xrack_runtime::scene3d::#query(&#objects, #origin, #direction, #distance, #layers))
                    }
                    (
                        HitInstance3D,
                        [
                            model,
                            yaw,
                            pitch,
                            distance,
                            viewport,
                            pointer,
                            row,
                            node,
                            instance,
                            layers @ ..,
                        ],
                    ) => {
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        quote!(::xrack_runtime::scene3d::hit_instance(&#objects, [#yaw, #pitch, #distance],
                            #viewport, #pointer, [#row, #node, #instance], #layers))
                    }
                    (
                        HitInstanceCamera3D,
                        [
                            model,
                            camera,
                            viewport,
                            pointer,
                            row,
                            node,
                            instance,
                            layers @ ..,
                        ],
                    ) => {
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        quote!(::xrack_runtime::scene3d::hit_instance_camera(&#objects, &#camera,
                            #viewport, #pointer, [#row, #node, #instance], #layers))
                    }
                    (
                        RayHitInstance3D,
                        [
                            model,
                            origin,
                            direction,
                            distance,
                            row,
                            node,
                            instance,
                            layers @ ..,
                        ],
                    ) => {
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        quote!(::xrack_runtime::scene3d::ray_hit_instance(&#objects, #origin,
                            #direction, #distance, [#row, #node, #instance], #layers))
                    }
                    (
                        HitRow3D | HitSubset3D,
                        [
                            model,
                            yaw,
                            pitch,
                            distance,
                            viewport,
                            pointer,
                            selector,
                            layers @ ..,
                        ],
                    ) => {
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        let (function, selector) = if kind == HitRow3D {
                            (quote!(hit_row), quote!(#selector))
                        } else {
                            (quote!(hit_subset), quote!(&(#selector).snapshot()))
                        };
                        quote!(::xrack_runtime::scene3d::#function(&#objects, [#yaw, #pitch, #distance],
                            #viewport, #pointer, #selector, #layers))
                    }
                    (
                        HitRowCamera3D | HitSubsetCamera3D,
                        [model, camera, viewport, pointer, selector, layers @ ..],
                    ) => {
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        let (function, selector) = if kind == HitRowCamera3D {
                            (quote!(hit_row_camera), quote!(#selector))
                        } else {
                            (quote!(hit_subset_camera), quote!(&(#selector).snapshot()))
                        };
                        quote!(::xrack_runtime::scene3d::#function(&#objects, &#camera,
                            #viewport, #pointer, #selector, #layers))
                    }
                    (
                        RayHitRow3D | RayHitSubset3D,
                        [model, origin, direction, distance, selector, layers @ ..],
                    ) => {
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        let (function, selector) = if kind == RayHitRow3D {
                            (quote!(ray_hit_row), quote!(#selector))
                        } else {
                            (quote!(ray_hit_subset), quote!(&(#selector).snapshot()))
                        };
                        quote!(::xrack_runtime::scene3d::#function(&#objects, #origin,
                            #direction, #distance, #selector, #layers))
                    }
                    (
                        PickInRect3D,
                        [
                            model,
                            yaw,
                            pitch,
                            distance,
                            viewport,
                            start,
                            end,
                            layers @ ..,
                        ],
                    ) => {
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        quote!(::xrack_runtime::scene3d::pick_in_rect(&#objects, #yaw, #pitch,
                            #distance, #viewport, [#start, #end], #layers))
                    }
                    (PickInRectCamera3D, [model, camera, viewport, start, end, layers @ ..]) => {
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        quote!(::xrack_runtime::scene3d::pick_in_rect_camera(&#objects, &#camera,
                            #viewport, [#start, #end], #layers))
                    }
                    (ClosestPoint3D, [model, origin, radius, layers @ ..])
                    | (ClosestPointOn3D, [model, _, origin, radius, layers @ ..]) => {
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        if kind == ClosestPointOn3D {
                            let object_id = &args[1];
                            quote!(::xrack_runtime::scene3d::closest_point_on(&#objects, &#object_id, #origin, #radius, #layers))
                        } else {
                            quote!(::xrack_runtime::scene3d::closest_point(&#objects, #origin, #radius, #layers))
                        }
                    }
                    (SphereCast3D, [model, origin, direction, distance, radius, layers @ ..]) => {
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        quote!(::xrack_runtime::scene3d::sphere_cast(&#objects, #origin, #direction, #distance, #radius, #layers))
                    }
                    (SphereOverlap3D, [model, center, radius, layers @ ..]) => {
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        quote!(::xrack_runtime::scene3d::sphere_overlap(&#objects, #center, #radius, #layers))
                    }
                    (SphereSlide3D, [model, origin, displacement, radius, layers @ ..]) => {
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        quote!(::xrack_runtime::scene3d::sphere_slide(&#objects, #origin, #displacement, #radius, #layers))
                    }
                    (
                        SphereWalk3D,
                        [
                            model,
                            origin,
                            displacement,
                            radius,
                            step,
                            snap,
                            slope,
                            layers @ ..,
                        ],
                    ) => {
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        quote!(::xrack_runtime::scene3d::sphere_walk(
                            &#objects, #origin, #displacement,
                            ::xrack_runtime::scene3d::WalkOptions {
                                radius: #radius, step_height: #step, snap_distance: #snap, max_slope: #slope,
                            }, #layers,
                        ))
                    }
                    (
                        CapsuleCast3D,
                        [
                            model,
                            origin,
                            direction,
                            distance,
                            radius,
                            height,
                            layers @ ..,
                        ],
                    ) => {
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        quote!(::xrack_runtime::scene3d::capsule_cast(&#objects, #origin, #direction, #distance, #radius, #height, #layers))
                    }
                    (
                        CapsuleSupports3D,
                        [
                            model,
                            origin,
                            depth,
                            radius,
                            height,
                            slope,
                            limit,
                            layers @ ..,
                        ],
                    ) => {
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        quote!(::xrack_runtime::scene3d::capsule_supports(
                            &#objects, #origin,
                            ::xrack_runtime::scene3d::CapsuleSupportOptions {
                                depth: #depth, radius: #radius, segment_height: #height, max_slope: #slope, limit: #limit,
                            },
                            #layers,
                        ))
                    }
                    (CapsuleOverlap3D, [model, center, radius, height, layers @ ..]) => {
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        quote!(::xrack_runtime::scene3d::capsule_overlap(&#objects, #center, #radius, #height, #layers))
                    }
                    (CapsuleTriggerOverlap3D, [model, center, radius, height, layers @ ..]) => {
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        quote!(::xrack_runtime::scene3d::capsule_trigger_overlap(&#objects, #center, #radius, #height, #layers))
                    }
                    (CapsuleTriggerCrossings3D, [model, from, to, radius, height, layers @ ..]) => {
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        quote!(::xrack_runtime::scene3d::capsule_trigger_crossings(&#objects, #from, #to, #radius, #height, #layers))
                    }
                    (
                        CapsuleSlide3D,
                        [model, origin, displacement, radius, height, layers @ ..],
                    ) => {
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        quote!(::xrack_runtime::scene3d::capsule_slide(&#objects, #origin, #displacement, #radius, #height, #layers))
                    }
                    (
                        kind @ (CapsuleWalk3D | CapsuleWalkResult3D | CapsuleWalkWithContacts3D),
                        [
                            model,
                            origin,
                            displacement,
                            radius,
                            height,
                            step,
                            snap,
                            slope,
                            layers @ ..,
                        ],
                    ) => {
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        let walk = match kind {
                            CapsuleWalk3D => quote!(capsule_walk),
                            CapsuleWalkWithContacts3D => quote!(capsule_walk_with_contacts),
                            _ => quote!(capsule_walk_result),
                        };
                        quote!(::xrack_runtime::scene3d::#walk(
                            &#objects, #origin, #displacement, #height,
                            ::xrack_runtime::scene3d::WalkOptions {
                                radius: #radius, step_height: #step, snap_distance: #snap, max_slope: #slope,
                            }, #layers,
                        ))
                    }
                    (Project3D, [yaw, pitch, distance, viewport, point]) => {
                        quote!(::xrack_runtime::scene3d::project(#yaw, #pitch, #distance, #viewport, #point))
                    }
                    (Unproject3D, [yaw, pitch, distance, viewport, point, depth, fallback]) => {
                        quote!(::xrack_runtime::scene3d::unproject(#yaw, #pitch, #distance, #viewport, #point, #depth, #fallback))
                    }
                    (ProjectCamera3D, [model, camera, viewport, point]) => {
                        let objects = query_model(model, true)?;
                        quote!(::xrack_runtime::scene3d::project_camera(&#objects, &(#camera), #viewport, #point))
                    }
                    (UnprojectCamera3D, [model, camera, viewport, point, depth, fallback]) => {
                        let objects = query_model(model, true)?;
                        quote!(::xrack_runtime::scene3d::unproject_camera(&#objects, &(#camera), #viewport, #point, #depth, #fallback))
                    }
                    (
                        kind @ (MapPosition3D | MapDirection3D | MapVector3D),
                        [model, from, to, value, fallback],
                    ) => {
                        let objects = query_model(model, true)?;
                        let method = match kind {
                            MapPosition3D => quote!(map_position),
                            MapDirection3D => quote!(map_direction),
                            _ => quote!(map_vector),
                        };
                        quote!((#objects).#method(&(#from), &(#to), #value).unwrap_or(#fallback))
                    }
                    (
                        kind @ (NodePosition3D | NodeOrientation3D | NodeScale3D | NodeTransform3D),
                        [model, node, fallback],
                    ) => {
                        let objects = query_model(model, true)?;
                        let method = match kind {
                            NodePosition3D => quote!(node_position),
                            NodeOrientation3D => quote!(node_orientation),
                            NodeTransform3D => quote!(node_transform),
                            _ => quote!(node_scale),
                        };
                        quote!((#objects).#method(&(#node)).unwrap_or(#fallback))
                    }
                    (PathLength3D, [model, path]) => {
                        quote!((#model).path_length(&(#path)))
                    }
                    (
                        kind @ (PathPosition3D | PathTangent3D),
                        [model, path, progress, fallback],
                    ) => {
                        let method = if kind == PathPosition3D {
                            quote!(path_position)
                        } else {
                            quote!(path_tangent)
                        };
                        quote!((#model).#method(&(#path), #progress).unwrap_or(#fallback))
                    }
                    (SceneInstance3D, [model, row, node, instance]) => {
                        let objects = query_model(model, false)?;
                        quote!((#objects).instance([#row, #node, #instance]))
                    }
                    (SceneInstanceCamera3D, [model, camera, viewport, row, node, instance]) => {
                        let objects = query_model(model, false)?;
                        quote!((#objects).instance_camera(&(#camera), #viewport, [#row, #node, #instance]))
                    }
                    (
                        SceneInstanceOrbit3D,
                        [model, yaw, pitch, distance, viewport, row, node, instance],
                    ) => {
                        let objects = query_model(model, false)?;
                        quote!((#objects).instance_orbit([#yaw, #pitch, #distance], #viewport, [#row, #node, #instance]))
                    }
                    (Vector, [x, y]) => quote!(::xrack_runtime::Vector2D::new(#x, #y)),
                    (IdentityTransform3D, []) => quote!(::xrack_runtime::Transform3D::IDENTITY),
                    (BasisTransform3D, [origin, x, y, z]) => {
                        quote!(::xrack_runtime::Transform3D::from_basis(#origin, #x, #y, #z))
                    }
                    (TrsTransform3D, [position, orientation, scale]) => {
                        quote!(::xrack_runtime::Transform3D::from_trs(#position, #orientation, #scale))
                    }
                    (ComposeTransform3D, [a, b]) => quote!((#a).then(#b)),
                    (InverseTransform3D, [transform, fallback]) => {
                        quote!((#transform).inverse().unwrap_or(#fallback))
                    }
                    (InvertibleTransform3D, [transform]) => quote!((#transform).is_invertible()),
                    (DeterminantTransform3D, [transform]) => quote!((#transform).determinant()),
                    (MapPointTransform3D, [transform, point]) => {
                        quote!((#transform).map_point(#point))
                    }
                    (MapVectorTransform3D, [transform, vector]) => {
                        quote!((#transform).map_vector(#vector))
                    }
                    (MapNormalTransform3D, [transform, normal, fallback]) => {
                        quote!((#transform).map_normal(#normal).unwrap_or(#fallback))
                    }
                    (Identity, []) => quote!(::xrack_runtime::Transform2D::IDENTITY),
                    (Translation, [x, y]) => {
                        quote!(::xrack_runtime::Transform2D::translation(#x, #y))
                    }
                    (Rotation, [degrees]) => {
                        quote!(::xrack_runtime::Transform2D::rotation(#degrees))
                    }
                    (Scale, [x, y]) => quote!(::xrack_runtime::Transform2D::scale(#x, #y)),
                    (Compose, [a, b]) => quote!((#a).then(#b)),
                    (Around, [transform, point]) => quote!((#transform).around(#point)),
                    (MapPoint, [transform, point]) => quote!((#transform).map_point(#point)),
                    (Inverse2D, [transform]) => quote!((#transform).inverse().unwrap_or_default()),
                    (IsInvertible2D, [transform]) => quote!((#transform).inverse().is_some()),
                    (IsNonsingular2D, [transform]) => quote!((#transform).is_nonsingular()),
                    (MapVector, [transform, vector]) => quote!((#transform).map_vector(#vector)),
                    (UnmapDirection2D, [transform, vector]) => {
                        quote!((#transform).unmap_direction(#vector))
                    }
                    (
                        PickCamera3D | HitCamera3D | HitAllCamera3D,
                        [model, camera, viewport, pointer, layers @ ..],
                    ) => {
                        let query = match kind {
                            HitAllCamera3D => quote!(hit_all_camera),
                            HitCamera3D => quote!(hit_camera),
                            _ => quote!(pick_camera),
                        };
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        quote!(::xrack_runtime::scene3d::#query(&#objects, &(#camera), #viewport, #pointer, #layers))
                    }
                    (
                        Pick3D | Hit3D | HitAll3D,
                        [model, yaw, pitch, distance, viewport, pointer, layers @ ..],
                    ) => {
                        let query = match kind {
                            HitAll3D => quote!(hit_all_objects),
                            Hit3D => quote!(hit_model),
                            _ => quote!(pick_model),
                        };
                        let objects = query_model(model, false)?;
                        let layers = optional_layers(layers);
                        quote!(::xrack_runtime::scene3d::#query(&#objects, #yaw, #pitch, #distance, #viewport, #pointer, #layers))
                    }
                    _ => return Err("invalid geometry operands".into()),
                }
            }
            OperationKind::MathFunction => {
                let kind = MathFunction::parse(value).ok_or("unknown math function")?;
                let input_type = value_type(self.operand(op, 0)?)?;
                let unwrap = matches!(input_type, Type::Length | Type::Percent);
                let operand = |index| -> Result<TokenStream, String> {
                    let operand = arg(index)?;
                    Ok(if unwrap {
                        quote!((#operand).0)
                    } else {
                        operand
                    })
                };
                let a = operand(0)?;
                let expression = match kind {
                    MathFunction::Min => {
                        let b = operand(1)?;
                        if input_type == Type::Int {
                            quote!((#a).min(#b))
                        } else {
                            quote!(::xrack_runtime::min_float(#a, #b))
                        }
                    }
                    MathFunction::Max => {
                        let b = operand(1)?;
                        if input_type == Type::Int {
                            quote!((#a).max(#b))
                        } else {
                            quote!(::xrack_runtime::max_float(#a, #b))
                        }
                    }
                    MathFunction::Clamp => {
                        let (b, c) = (operand(1)?, operand(2)?);
                        if input_type == Type::Int {
                            quote!(::xrack_runtime::clamp_int(#a, #b, #c))
                        } else {
                            quote!(::xrack_runtime::clamp_float(#a, #b, #c))
                        }
                    }
                    MathFunction::Mod => {
                        let b = operand(1)?;
                        if input_type == Type::Int {
                            quote!(::xrack_runtime::modulo_int(#a, #b))
                        } else {
                            quote!((#a).rem_euclid(#b))
                        }
                    }
                    MathFunction::BitAnd => {
                        let b = operand(1)?;
                        quote!((#a) & (#b))
                    }
                    MathFunction::BitOr => {
                        let b = operand(1)?;
                        quote!((#a) | (#b))
                    }
                    MathFunction::Sign => quote!(::xrack_runtime::number_sign(#a)),
                    MathFunction::Sqrt => quote!((#a).sqrt()),
                    MathFunction::Pow => {
                        let b = operand(1)?;
                        quote!((#a).powf(#b))
                    }
                    MathFunction::Exp => quote!((#a).exp()),
                    MathFunction::Ln => quote!((#a).ln()),
                    MathFunction::Log => {
                        let b = operand(1)?;
                        quote!((#a).log(#b))
                    }
                    MathFunction::Sin => quote!((#a).sin()),
                    MathFunction::Cos => quote!((#a).cos()),
                    MathFunction::Tan => quote!((#a).tan()),
                    MathFunction::Asin => quote!((#a).asin()),
                    MathFunction::Acos => quote!((#a).acos()),
                    MathFunction::Atan => quote!((#a).atan()),
                    MathFunction::Atan2 => {
                        let b = operand(1)?;
                        quote!((#a).atan2(#b))
                    }
                    MathFunction::Hypot => {
                        let b = operand(1)?;
                        quote!((#a).hypot(#b))
                    }
                    MathFunction::ToRadians => quote!((#a).to_radians()),
                    MathFunction::ToDegrees => quote!((#a).to_degrees()),
                    MathFunction::IsFinite => quote!((#a).is_finite()),
                    MathFunction::Abs if input_type == Type::Int => quote!((#a).saturating_abs()),
                    MathFunction::Abs => quote!((#a).abs()),
                    MathFunction::Floor => quote!(::xrack_runtime::floor_to_int(#a)),
                    MathFunction::Ceil => quote!(::xrack_runtime::ceil_to_int(#a)),
                };
                if unwrap {
                    let wrapper = ty(&input_type);
                    quote!(#wrapper(#expression))
                } else {
                    expression
                }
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
            OperationKind::StringFunction => {
                let text = |index| self.text_fragment(self.operand(op, index)?, context);
                let a = text(0)?;
                match StringFunction::parse(value).ok_or("unknown string function")? {
                    StringFunction::Trim => quote!((#a).as_ref().trim().to_owned()),
                    StringFunction::IsEmpty => quote!((#a).as_ref().is_empty()),
                    StringFunction::Contains => {
                        let b = text(1)?;
                        quote!((#a).as_ref().contains((#b).as_ref()))
                    }
                    StringFunction::StartsWith => {
                        let b = text(1)?;
                        quote!((#a).as_ref().starts_with((#b).as_ref()))
                    }
                    StringFunction::EndsWith => {
                        let b = text(1)?;
                        quote!((#a).as_ref().ends_with((#b).as_ref()))
                    }
                    StringFunction::ReplaceAll => {
                        let (from, to) = (text(1)?, text(2)?);
                        quote!((#a).as_ref().replace((#from).as_ref(), (#to).as_ref()))
                    }
                    StringFunction::Lowercase => quote!((#a).as_ref().to_lowercase()),
                    StringFunction::Uppercase => quote!((#a).as_ref().to_uppercase()),
                    StringFunction::IsInt => {
                        quote!(::xrack_runtime::parse_int((#a).as_ref()).is_some())
                    }
                    StringFunction::IsFloat => {
                        quote!(::xrack_runtime::parse_float((#a).as_ref()).is_some())
                    }
                    StringFunction::ToInt | StringFunction::ToFloat => {
                        let fallback = arg(1)?;
                        let parse = if value == "to-int" {
                            quote!(::xrack_runtime::parse_int)
                        } else {
                            quote!(::xrack_runtime::parse_float)
                        };
                        quote!(#parse((#a).as_ref()).unwrap_or(#fallback))
                    }
                    StringFunction::CharacterCount => {
                        quote!(::xrack_runtime::character_count((#a).as_ref()))
                    }
                    StringFunction::Split | StringFunction::Join => {
                        return Err("invalid scalar string function".into());
                    }
                }
            }
            OperationKind::ModelCount => {
                let model = arg(0)?;
                quote!(((#model).len() as ::core::primitive::i64))
            }
            OperationKind::ModelIsEmpty => {
                let model = arg(0)?;
                quote!((#model).is_empty())
            }
            OperationKind::ModelAt => {
                let (model, index, fallback) = (arg(0)?, arg(1)?, arg(2)?);
                quote!((#model).row_at(#index).unwrap_or_else(|| #fallback))
            }
            OperationKind::ModelSumPrefix
            | OperationKind::ModelNumericBound
            | OperationKind::ModelNearestIndex
            | OperationKind::ModelIndexOf => {
                let Type::RecordList(record) = value_type(self.operand(op, 0)?)? else {
                    return Err("model query requires a record model".into());
                };
                let row_ty = ty(&Type::Record(record.clone()));
                let read = |path: &str| {
                    let path = field_access(path.split('.'));
                    quote!(row #path)
                };
                let model = arg(0)?;
                let operation = op.kind();
                if operation == OperationKind::ModelIndexOf {
                    let field = read(value);
                    let key = arg(1)?;
                    quote!({
                        let __xr_model = #model;
                        let __xr_key = #key;
                        __xr_model.first_index(|row: &#row_ty| {
                            ::core::convert::AsRef::<str>::as_ref(&#field)
                                == ::core::convert::AsRef::<str>::as_ref(&__xr_key)
                        })
                    })
                } else {
                    let projection = if let Some(count) = value.strip_suffix("[]") {
                        let field = read(count);
                        quote!(#field.len() as ::core::primitive::f64)
                    } else if let Some((list, path)) = value.split_once("[].") {
                        let field = read(list);
                        let Type::RecordList(inner) = self.record_field_type(record, list)? else {
                            return Err("invalid numeric model projection".into());
                        };
                        let inner = ty(&Type::Record(inner));
                        let path = field_access(path.split('.'));
                        let number = quote!(|item: &#inner| item #path as ::core::primitive::f64);
                        if operation == OperationKind::ModelSumPrefix {
                            quote!(#field.sum_prefix(::core::primitive::i64::MAX, __xr_option, #number))
                        } else {
                            quote!(#field.numeric_bound(__xr_option, #number))
                        }
                    } else {
                        let field = read(value);
                        quote!(#field as ::core::primitive::f64)
                    };
                    let project = quote!(|row: &#row_ty| #projection);
                    let parameter = arg(1)?;
                    match operation {
                        OperationKind::ModelSumPrefix => {
                            let sign = arg(2)?;
                            quote!({
                                let __xr_model = #model;
                                let __xr_end = #parameter;
                                let __xr_option = #sign;
                                __xr_model.sum_prefix(__xr_end, __xr_option, #project)
                            })
                        }
                        OperationKind::ModelNumericBound => {
                            let upper = arg(2)?;
                            quote!({
                                let __xr_model = #model;
                                let __xr_fallback = #parameter;
                                let __xr_option = #upper;
                                let __xr_bound = __xr_model.numeric_bound(__xr_option, #project);
                                if __xr_bound.is_finite() { __xr_bound } else { __xr_fallback }
                            })
                        }
                        _ => quote!((#model).nearest_index(#parameter, #project)),
                    }
                }
            }
            OperationKind::ColorFunction => {
                let a = arg(0)?;
                let b = arg(1)?;
                match ColorFunction::parse(value).ok_or("unknown color function")? {
                    ColorFunction::Rgb | ColorFunction::Rgba => {
                        let c = arg(2)?;
                        let alpha = if value == "rgb" { quote!(1.0) } else { arg(3)? };
                        quote!(::xrack_runtime::Color::from_rgba(#a, #b, #c, #alpha))
                    }
                    ColorFunction::WithAlpha => quote!((#a).with_alpha(#b)),
                    ColorFunction::Mix => {
                        let amount = arg(2)?;
                        quote!((#a).mix(#b, #amount))
                    }
                }
            }
            OperationKind::FormatFixed => {
                let number = arg(0)?;
                let precision = value
                    .parse::<usize>()
                    .map_err(|_| "invalid fixed precision")?;
                if value_type(self.operand(op, 0)?)? == Type::Int {
                    quote!(::xrack_runtime::format_fixed_int(#number, #precision))
                } else {
                    quote!(::xrack_runtime::format_fixed_float(#number, #precision))
                }
            }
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
                let GradientRef { angle, stops } = GradientRef::from_operation(op)?;
                let operand = |value: ValueRef<'a>| {
                    let expression = value
                        .defining_operation()
                        .ok_or("gradient operand has no definition")?;
                    self.expr_in(expression, context)
                };
                let stops = stops
                    .into_iter()
                    .map(|(color, offset)| {
                        let (color, offset) = (operand(color)?, operand(offset)?);
                        Ok(quote!(::xrack_runtime::GradientStop { color: #color, offset: #offset }))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                let brush = if let Some(angle) = angle {
                    let angle = operand(angle)?;
                    quote!(::xrack_runtime::Brush::Linear {
                        angle_degrees: #angle,
                        stops: ::std::sync::Arc::from([#(#stops),*]),
                    })
                } else {
                    quote!(::xrack_runtime::Brush::Radial {
                        stops: ::std::sync::Arc::from([#(#stops),*]),
                    })
                };
                if self.use_visual_plan
                    && let Some(group) = GradientRef::static_group(op)
                {
                    let cache = format_ident!("__XR_GRADIENT_{group}");
                    quote!(#cache.get_or_init(|| #brush).clone())
                } else {
                    brush
                }
            }
            OperationKind::Unary => {
                let arg = arg(0)?;
                match UnaryOperator::from_operation(op)? {
                    UnaryOperator::Positive => arg,
                    UnaryOperator::Negate if value_type(op)? == Type::Int => {
                        quote!(::core::primitive::i64::wrapping_neg(#arg))
                    }
                    UnaryOperator::Negate if value_type(op)? == Type::Length => {
                        quote!(::xrack_runtime::Length(-(#arg).0))
                    }
                    UnaryOperator::Negate => quote!((-#arg)),
                    UnaryOperator::Not => quote!((!#arg)),
                }
            }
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
            OperationKind::Binary => {
                let scalar = |index| {
                    let definition = self.operand(op, index)?;
                    let expression = self.expr_in(definition, context)?;
                    Ok::<_, String>(if value_type(definition)? == Type::Length {
                        quote!((#expression).0)
                    } else {
                        expression
                    })
                };
                let (left, right) = (scalar(0)?, scalar(1)?);
                let operator = binary_operator(BinaryOperator::from_operation(op)?);
                let expression = quote!((#left #operator #right));
                if value_type(op)? == Type::Length {
                    quote!(::xrack_runtime::Length(#expression))
                } else {
                    expression
                }
            }
            OperationKind::SceneMeasurePath => {
                let Type::RecordList(record) = value_type(op)? else {
                    return Err("scene measurement requires a record model".into());
                };
                let row_ty = ty(&Type::Record(record));
                let scene = arg(0)?;
                let points = arg(1)?;
                quote!(::xrack_runtime::scene3d::measure_path(
                    &(#scene),
                    &(#points),
                    |row: &#row_ty| if row.follow {
                        ::xrack_runtime::scene3d::MeasurePoint3D::Surface(row.anchor.clone())
                    } else {
                        ::xrack_runtime::scene3d::MeasurePoint3D::Fixed(row.position)
                    },
                    |mut row, measured| {
                        row.position = measured.position;
                        row.valid = measured.valid;
                        row.segment = measured.segment;
                        row.distance = measured.distance;
                        row
                    },
                ))
            }
            OperationKind::ModelFilter
            | OperationKind::ModelLookup
            | OperationKind::ModelSortBy => {
                let Type::RecordList(record) = value_type(op)? else {
                    return Err("model projection requires a record model".into());
                };
                let field_ty = self.record_field_type(record.clone(), value)?;
                let row_ty = ty(&Type::Record(record));
                let path: Vec<_> = value.split('.').map(ident).collect();
                let model = arg(0)?;
                let option = arg(1)?;
                if op.kind() != OperationKind::ModelSortBy {
                    if field_ty != Type::String {
                        return Err("model filter requires a string field".into());
                    }
                    if op.kind() == OperationKind::ModelLookup {
                        quote!((#model).lookup_text(#value, &(#option), |row: &#row_ty| Some(row.#(#path).*.as_str())))
                    } else {
                        quote!((#model).filter_text_indexed(#value, &(#option), |row: &#row_ty| Some(row.#(#path).*.as_str())))
                    }
                } else {
                    if !matches!(field_ty, Type::Int | Type::String) {
                        return Err("model sort requires an int or string field".into());
                    }
                    if field_ty == Type::String {
                        quote!((#model).sorted_text_indexed(#value, #option, |row: &#row_ty| Some(row.#(#path).*.as_str())))
                    } else {
                        quote!((#model).sorted(#option, |a: &#row_ty, b: &#row_ty| a.#(#path).*.cmp(&b.#(#path).*)))
                    }
                }
            }
            OperationKind::EnumConstruct => {
                let Type::Record(name) = value_type(op)? else {
                    return Err("expected an enum type".into());
                };
                let variant = op
                    .integer_attribute("tag")
                    .and_then(|tag| usize::try_from(tag).ok())
                    .and_then(|tag| self.enums.get(name.as_ref())?.get(tag))
                    .ok_or("unknown enum variant")?;
                let fields = op
                    .string_array_attribute("fields")
                    .ok_or("missing enum payload fields")?;
                let values = fields
                    .into_iter()
                    .enumerate()
                    .map(|(index, field)| Ok((ident(field), arg(index)?)))
                    .collect::<Result<Vec<_>, String>>()?;
                enum_variant_tokens(&ident(&name), variant, &values)?
            }
            OperationKind::EnumParameter => {
                let member = enum_binding_ident(value);
                quote!(#member.clone())
            }
            OperationKind::EnumMatch => {
                let operand = self.operand(op, 0)?;
                let Type::Record(name) = value_type(operand)? else {
                    return Err("expected an enum scrutinee".into());
                };
                let variants = self.enums.get(name.as_ref()).ok_or("unknown enum schema")?;
                let subject = arg(0)?;
                let name = ident(&name);
                let arms = op
                    .children_of(OperationKind::EnumCase)
                    .map(|case| {
                        let ordinal = case
                            .integer_attribute("ordinal")
                            .and_then(|index| usize::try_from(index).ok())
                            .ok_or("invalid enum case ordinal")?;
                        let variant = variants.get(ordinal).ok_or("unknown enum case variant")?;
                        let scope = case.attr("name")?;
                        let fields = variant
                            .fields
                            .iter()
                            .enumerate()
                            .map(|(index, field)| {
                                let binding = enum_binding_ident(&format!("{scope}_{index}"));
                                (ident(&field.name), quote!(#binding))
                            })
                            .collect::<Vec<_>>();
                        let pattern = enum_variant_tokens(&name, variant, &fields)?;
                        let result = case
                            .children_of(OperationKind::EnumResult)
                            .next()
                            .ok_or("missing enum case result")?;
                        let body = self.expr_in(self.operand(result, 0)?, context)?;
                        Ok(quote!(#pattern => #body,))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                quote!(match #subject { #(#arms)* })
            }
            OperationKind::MatchEnum => {
                let discriminant = arg(0)?;
                let branches = (1..op.operand_count())
                    .map(arg)
                    .collect::<Result<Vec<_>, _>>()?;
                let mut cases = branches.iter().enumerate();
                let (_, fallback) = cases.next().ok_or("enum match has no arms")?;
                let cases = cases.map(|(index, code)| {
                    let index = Literal::i64_unsuffixed(index as i64);
                    quote!(#index => #code,)
                });
                quote!(match #discriminant { #(#cases)* _ => #fallback })
            }
            OperationKind::Select => {
                let (condition, yes, no) = (arg(0)?, arg(1)?, arg(2)?);
                quote!((if #condition { #yes } else { #no }))
            }
            _ => return Err(format!("unsupported expression {}", op.name())),
        })
    }
}
