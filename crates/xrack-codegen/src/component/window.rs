//! Window and exported scene hooks for the runtime Component trait.

use super::ComponentParts;
use crate::{
    GAMEPAD_CHANGED, Generator, ItemKind, OperationKind, OperationRef, TokenStream, Type,
    element_key, instance_field, parameter_ident, quote, secondary_window_member, value_type,
};
impl<'a> Generator<'a> {
    pub(super) fn window_hooks(
        &self,
        parts: &mut ComponentParts,
        component: OperationRef<'a>,
        root: OperationRef<'a>,
    ) -> Result<(TokenStream, TokenStream), String> {
        let ComponentParts {
            fields,
            defaults,
            methods,
            ..
        } = parts;
        let secondary_windows = if self.secondary_windows.is_empty() {
            TokenStream::new()
        } else {
            let mut registrations = TokenStream::new();
            for &window in &self.secondary_windows {
                let key = element_key(window)?;
                let child = window
                    .children_of(OperationKind::Instance)
                    .next()
                    .ok_or("missing secondary window component")?;
                let via_panel = self
                    .panel_plan
                    .map(|plan| plan.crosses(self.component_name, child.attr("component")?))
                    .transpose()?
                    .unwrap_or(false);
                let child = instance_field(element_key(child)?);
                let (close, mount) = if via_panel {
                    (
                        quote!(self.__state.#child.__request_close()),
                        quote!(self.__state.#child.__weak_window()),
                    )
                } else {
                    (
                        quote!(self.__state.#child.__state.__window.request_close()),
                        quote!({
                            let child=self.__state.#child.as_weak();
                            move || child.upgrade().map(|child| ::std::boxed::Box::new(child) as ::std::boxed::Box<dyn ::xrack_runtime::Component>)
                        }),
                    )
                };
                let slot = secondary_window_member(key, "slot");
                let register = secondary_window_member(key, "register");
                let visibility = secondary_window_member(key, "visible");
                let command = secondary_window_member(key, "command");
                let visible = self.control_value(window, "visible", Type::Bool)?;
                let set = self.set_control_property(window, "visible", &quote!(visible))?;
                fields.extend(quote!(#slot: ::xrack_runtime::SecondaryWindowSlot,));
                defaults.extend(quote!(#slot: ::core::default::Default::default(),));
                methods.extend(quote! {
                    fn #visibility(&self, visible: ::core::primitive::bool) { #set }

                    fn #command(&self, command: ::xrack_runtime::SecondaryWindowCommand) {
                        command.apply(
                            || #visible,
                            |visible| self.#visibility(visible),
                            || #close,
                        );
                    }

                    fn #register(&self) -> ::core::option::Option<::xrack_runtime::SecondaryWindowRegistration> {
                        if !(#visible) { return None; }
                        let mount = #mount;
                        let owner = self.as_weak();
                        Some(self.__state.#slot.register(
                            mount,
                            move || { if let Some(owner) = owner.upgrade() { owner.#visibility(false); } },
                        ))
                    }
                });
                registrations.extend(quote!(windows.extend(self.#register());));
            }
            fields.extend(quote!(__secondary_windows: ::xrack_runtime::Property<::std::rc::Rc<[::xrack_runtime::SecondaryWindowRegistration]>>,));
            defaults.extend(quote!(__secondary_windows: ::core::default::Default::default(),));
            quote! {
                fn secondary_windows(&self) -> ::core::option::Option<::std::rc::Rc<[::xrack_runtime::SecondaryWindowRegistration]>> {
                    Some(self.__state.__secondary_windows.get(|| {
                        let mut windows = ::std::vec::Vec::new();
                        #registrations
                        windows.into()
                    }))
                }
            }
        };

        let window_lifecycle = if root
            .require_item_kind()
            .is_ok_and(|kind| matches!(kind.behavior(), xrack_runtime::ControlBehavior::Window))
        {
            let link = &self.link;
            fields.extend(quote! {
                #link __window: ::xrack_runtime::WindowLifecycle,
            });
            defaults.extend(quote! {
                __window: ::core::default::Default::default(),
            });
            let close = if let Some(handler) = root
                .children_of(OperationKind::Handler)
                .find(|handler| handler.attr("name") == Ok("close-requested"))
            {
                let statements = self.statements(handler)?;
                let result = handler
                    .children_of(OperationKind::Return)
                    .next()
                    .ok_or("missing close-requested result")?;
                let value = self.handler_result(
                    handler,
                    result,
                    crate::ExpressionContext::new(&quote!(self)),
                )?;
                quote!(#statements #value)
            } else {
                quote!(true)
            };
            let application_state_event =
                self.typed_event(root, "application-state-changed", &quote!(__xr_state))?;
            let gamepad = if let Some(handler) = root
                .children_of(OperationKind::Handler)
                .find(|handler| handler.attr("name") == Ok(GAMEPAD_CHANGED))
            {
                let parameters: Vec<_> = handler
                    .parameters()?
                    .iter()
                    .map(|parameter| parameter_ident(&parameter.name))
                    .collect();
                let fields = [
                    quote!(device),
                    quote!(connected),
                    quote!(left_stick),
                    quote!(right_stick),
                    quote!(buttons),
                    quote!(left_trigger),
                    quote!(right_trigger),
                ];
                let statements = self.statements(handler)?;
                quote! {
                    fn accepts_gamepad(&self) -> ::core::primitive::bool { true }

                    #[allow(unused_parens, unused_variables)]
                    fn gamepad_changed(&mut self, __gamepad: ::xrack_runtime::GamepadEvent) {
                        #(let #parameters = __gamepad.#fields;)*
                        #statements
                    }
                }
            } else {
                TokenStream::new()
            };
            quote! {
                #gamepad

                #[allow(unused_parens)]
                fn close_requested(&mut self) -> ::core::primitive::bool {
                    #close
                }

                fn take_window_close_request(&mut self) -> ::core::primitive::bool {
                    self.__state.__window.take_close_request()
                }

                fn take_window_commands(&mut self) -> ::std::vec::Vec<::xrack_runtime::WindowCommand> {
                    self.__state.__window.take_commands()
                }

                fn has_window_commands(&self) -> ::core::primitive::bool {
                    self.__state.__window.has_commands()
                }

                fn publish_window_status(&self, status: ::xrack_runtime::WindowStatus) {
                    self.__state.__window.publish(status);
                }

                fn publish_application_state(&mut self, __xr_state: ::xrack_runtime::ApplicationState, notify: ::core::primitive::bool) {
                    if self.__state.__window.publish_application_state(__xr_state) && notify {
                        #application_state_event
                    }
                }

                fn publish_window_geometry(&self, geometry: ::xrack_runtime::WindowGeometry) {
                    self.__state.__window.publish_geometry(geometry);
                }
            }
        } else {
            TokenStream::new()
        };

        let exported_scene = component.children_of(OperationKind::Property)
            .find(|property| property.attribute("name") == Some("scene")
                && property.attribute("visibility") != Some("private"))
            .map(|property| self.operand(property, 0).and_then(value_type))
            .transpose()?
            .filter(|ty| *ty == Type::SceneModel3D)
            .map(|_| quote! {
                fn exported_scene3d(&self) -> ::core::option::Option<::std::sync::Arc<::xrack_runtime::scene3d::SceneModel>> {
                    ::core::option::Option::Some(self.get_scene())
                }
            })
            .or_else(|| (root.item_kind() == Some(ItemKind::SceneView3D)).then(|| quote! {
                fn exported_scene3d(&self) -> ::core::option::Option<::std::sync::Arc<::xrack_runtime::scene3d::SceneModel>> {
                    ::xrack_runtime::Component::render_shared(self).export_live_spatial_scene(self.as_weak())
                }
            }));
        let set_appearance_context = self.with_appearance.then(|| {
            quote! {
                fn set_system_appearance_context(&self, context: ::xrack_runtime::SystemAppearanceContext) {
                    self.__state.__appearance.set_context(context);
                }
            }
        });
        let set_locale_context = self.with_locale.then(|| {
            quote! {
                fn set_locale_context(&self, context: ::xrack_runtime::LocaleContext) {
                    self.__state.__locale.set_context(context);
                }
            }
        });

        Ok((
            quote!(#exported_scene),
            quote!(#set_locale_context #set_appearance_context #window_lifecycle #secondary_windows),
        ))
    }
}
