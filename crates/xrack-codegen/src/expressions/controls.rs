//! Generate Rust expressions for controls.

use crate::{
    ExpressionContext, Generator, ItemKind, Literal, OperationKind, OperationRef, TokenStream,
    action_checked_method, action_ref, button_checked_method, element_key, focus_handle,
    format_ident, getter, global_accessor, has_button_check_state, ident, instance_field,
    mesh_loader_slot, native_dialog_member, navigation_choice_method, numeric_value_method, owner,
    quote, radio_choice_method, repeat_field, row_button_binding, rust_key, scale_rotate_handle,
    scene_children, swipe_handle, toggle_state_method, value_type,
};
impl<'a> Generator<'a> {
    pub(super) fn emit_read(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;

        let owner = owner(op);
        Ok(if let Some(global) = owner.strip_prefix("__global_") {
            let method = global_accessor(global);
            let getter = getter("root", value, &value_type(op)?);
            quote!(#receiver.#method().#getter())
        } else if let Some(&slot) = context.row_delegates.and_then(|rows| rows.get(owner)) {
            // A repeated component's placement can read its own inputs. The
            // instance belongs to this row, not the enclosing window state.
            let slot = Literal::usize_unsuffixed(slot);
            let getter = getter("root", value, &value_type(op)?);
            quote!(__xr_delegates.#slot.#getter())
        } else if self.instances.contains_key(owner) {
            let field = instance_field(owner);
            let getter = getter("root", value, &value_type(op)?);
            quote!(#receiver.__state.#field.#getter())
        } else {
            let getter = getter(owner, value, &value_type(op)?);
            quote!(#receiver.#getter())
        })
    }

    pub(super) fn emit_mesh_loader_read(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;

        let slot = mesh_loader_slot(owner(op));
        Ok(if matches!(value, "scene-model" | "world-bounds") {
            let placement = if op.operand_count() == 0 {
                quote!(::core::default::Default::default())
            } else {
                self.scene_mount_placement(op, context, 0)?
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
        })
    }

    pub(super) fn emit_native_dialog_read(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;
        Ok(match value {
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
        })
    }

    pub(super) fn emit_scale_rotate_read(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;

        let handle = scale_rotate_handle(owner(op));
        let metric = match value {
            "active" => quote!(active),
            "scale" => quote!(scale),
            "rotation" => quote!(rotation),
            "center-x" => quote!(center_x),
            "center-y" => quote!(center_y),
            _ => return Err("unknown scale/rotate metric".into()),
        };
        Ok(quote!(#receiver.__state.#handle.#metric()))
    }

    pub(super) fn emit_swipe_read(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;

        let handle = swipe_handle(owner(op));
        let metric = match value {
            "swiping" => quote!(swiping),
            "pressed-x" => quote!(pressed_x),
            "pressed-y" => quote!(pressed_y),
            "current-x" => quote!(current_x),
            "current-y" => quote!(current_y),
            _ => return Err("unknown swipe metric".into()),
        };
        Ok(quote!(#receiver.__state.#handle.#metric()))
    }

    pub(super) fn emit_focus_read(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;

        let handle = focus_handle(owner(op));
        let getter = match value {
            "has-focus" => quote!(has_focus),
            "visual-focus" => quote!(visual_focus),
            "input-method-composing" => quote!(input_method_composing),
            "focus-within" => quote!(focus_within),
            _ => return Err("unknown focus state property".into()),
        };
        Ok(quote!(#receiver.__state.#handle.#getter()))
    }

    pub(super) fn emit_area2_dread(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;

        let target = op.attr("owner")?;
        let getter = match value {
            "overlap-count" => quote!(area_2d_overlap_count),
            "overlap-handles" => quote!(area_2d_overlap_handles),
            "overlap-tags" => quote!(area_2d_overlap_tags),
            _ => return Err("unknown Area2D occupancy property".into()),
        };
        Ok(quote!(#receiver.__state.__binding_lifetime.item_mounts().#getter(#target)))
    }

    pub(super) fn emit_game_action_read(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let handle = focus_handle(owner(op));
        let method = ident(value);
        let action = arg(0)?;
        Ok(if value == "action-axis" {
            let positive = arg(1)?;
            quote!(#receiver.__state.#handle.#method(&(#action), &(#positive)))
        } else {
            quote!(#receiver.__state.#handle.#method(&(#action)))
        })
    }

    pub(super) fn emit_button_checked(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;

        let key = owner(op);
        let method = button_checked_method(key);
        Ok(if self.repeated_buttons.contains(key) {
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
        })
    }

    pub(super) fn emit_toggle_state_read(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;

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
        Ok(if value == "checked" {
            quote!(((#state) == ::xrack_runtime::CheckState::Checked))
        } else {
            state
        })
    }

    pub(super) fn emit_numeric_value_read(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;

        let key = owner(op);
        let control = self.elements[key];
        Ok(
            if let Some(link) = control
                .children_of(OperationKind::RowLink)
                .find(|link| link.attr("name") == Ok(value))
            {
                self.expr_in(self.operand(link, 0)?, context)?
            } else {
                let method = numeric_value_method(key, value);
                quote!(#receiver.#method())
            },
        )
    }

    pub(super) fn emit_radio_checked(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;

        let group = self.elements[value];
        let method = radio_choice_method(value);
        Ok(if group.require_item_kind() == Ok(ItemKind::RadioGroup) {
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
        })
    }

    pub(super) fn emit_navigation_count(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let group = self.elements[owner(op)];
        Ok(
            if let Some(page) = scene_children(group).next()
                && let Some(repeat) = page.children_of(OperationKind::Repeat).next()
            {
                if self.empty_repeat(page) {
                    quote!(0_i64)
                } else {
                    let model = self.expr_in(self.operand(repeat, 0)?, context)?;
                    let source = if let Some(repeat) = self.visuals.repeats.get(element_key(page)?)
                    {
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
            },
        )
    }

    pub(super) fn emit_navigation_active(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;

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
        Ok(quote!((#receiver.#method() == ::core::option::Option::Some(#index))))
    }

    pub(super) fn emit_text_accepts(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;

        let getter = format_ident!(
            "__xr_{}_{}",
            op.name().trim_start_matches("xr."),
            rust_key(owner(op))
        );
        Ok(quote!(#receiver.#getter()))
    }

    pub(super) fn emit_window_geometry_read(
        &self,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;

        use xrack_runtime::WindowGeometryProperty;
        let property = WindowGeometryProperty::parse(value)
            .ok_or("unknown native window geometry property")?;
        Ok(if property == WindowGeometryProperty::KeyboardVisible {
            quote!(#receiver.__state.__window.keyboard_visible())
        } else {
            let property = format_ident!("{property:?}");
            quote!(#receiver.__state.__window.geometry_length(::xrack_runtime::WindowGeometryProperty::#property))
        })
    }
}
