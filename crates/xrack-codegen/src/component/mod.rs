//! Assemble a generated component in declaration and initialization order.

use crate::{
    Generator, ItemKind, OperationKind, OperationRef, TokenStream, dynamic_children, format_ident,
    ident, quote, rust_name,
};
mod callbacks;
mod controls;
mod events;
mod implementation;
mod properties;
mod render;
mod views;
mod window;

/// Shared by the host setter and the initial inputs of a widget builder.
/// Effectful callbacks keep the same mutable reentry checks in both cases.
pub(super) fn callback_adapter(pure: bool, parameter_count: usize) -> (TokenStream, TokenStream) {
    if pure {
        (quote!(::core::ops::Fn), quote!(callback))
    } else {
        let arguments: Vec<_> = (0..parameter_count)
            .map(|index| format_ident!("__xr_arg_{index}"))
            .collect();
        (
            quote!(::core::ops::FnMut),
            quote!({
                let callback = ::xrack_runtime::EffectfulCallback::new(callback);
                move |#(#arguments),*| {
                    callback.try_call(|handler| handler(#(#arguments),*))
                        .unwrap_or_else(|error| ::core::panic!("{}", error))
                }
            }),
        )
    }
}

/// Token buffers shared by declaration passes in construction order.
#[derive(Default)]
struct ComponentParts {
    fields: TokenStream,
    defaults: TokenStream,
    methods: TokenStream,
    input_fields: TokenStream,
    viewport_initializers: TokenStream,
    once_initializers: TokenStream,
}
impl<'a> Generator<'a> {
    pub(super) fn component(
        &self,
        component: OperationRef<'a>,
        api: &mut TokenStream,
    ) -> Result<TokenStream, String> {
        if component.kind() != OperationKind::Component {
            return Err(format!(
                "unexpected top-level operation {}",
                component.name()
            ));
        }
        let allocate = if self.initialize_once {
            format_ident!("__allocate")
        } else {
            format_ident!("__new")
        };
        let component_name = component.attr("sym_name")?;
        let name = ident(component_name);
        let state = format_ident!("__State_{}", rust_name(component_name));
        let inputs = format_ident!("__Inputs_{}", rust_name(component_name));
        let link = &self.link;
        let visibility = if component.attr("exported")? == "true" {
            quote!(pub)
        } else {
            link.clone()
        };
        let root = component
            .children_of(OperationKind::Element)
            .next()
            .ok_or("component has no root element")?;
        let mut visual_declarations = TokenStream::new();
        let component_key = rust_name(component_name);
        self.visuals
            .declare(&component_key, &mut visual_declarations);
        let visuals = self.visuals.state_name(&component_key);
        // The unoptimized Rc::new_cyclic constructor may retain multiple
        // copies of its return value while recursively creating children.
        // Keep large visual caches out of that aggregate, and leave small
        // components and repeated rows free of extra allocations.
        let visuals = if self.visuals.split_visuals() {
            quote!(::std::boxed::Box<#visuals>)
        } else {
            quote!(#visuals)
        };
        let fields = quote! {
            #link __binding_lifetime: ::xrack_runtime::ComponentLifetime,
            __scene: ::xrack_runtime::Property<::std::rc::Rc<::xrack_runtime::Node>>,
            __visuals: #visuals,
        };
        let defaults = quote! {
            __binding_lifetime: ::core::default::Default::default(),
            __scene: ::core::default::Default::default(),
            __visuals: ::core::default::Default::default(),
        };

        let mut parts = ComponentParts {
            fields,
            defaults,
            methods: self.loader_item_accessor()?,
            ..Default::default()
        };
        let slots = component.render_slot_count();
        if self.use_visual_plan && slots != 0 {
            parts.fields.extend(quote! {
                __render_slots: ::std::boxed::Box<[::xrack_runtime::Property<::xrack_runtime::Node>]>,
            });
            parts.defaults.extend(quote! {
                __render_slots: (0..#slots).map(|_| ::xrack_runtime::Property::default()).collect(),
            });
        }
        let mut containers = TokenStream::new();
        for (&owner, element) in &self.elements {
            if element.item_kind() == Some(ItemKind::DynamicContainer) {
                let slot = dynamic_children(owner);
                parts
                    .fields
                    .extend(quote!(#slot: ::std::rc::Rc<::xrack_runtime::DynamicChildren>,));
                if let Some(id) = xrack_mlir::host_element_id(owner, element.attr("id")?) {
                    containers.extend(
                        quote!(#id => ::core::option::Option::Some(self.__state.#slot.clone()),),
                    );
                }
                parts
                    .defaults
                    .extend(quote!(#slot: ::core::default::Default::default(),));
            }
        }

        if !containers.is_empty() {
            parts.methods.extend(quote! {
                pub fn dynamic_container(&self, id: &str) -> ::core::option::Option<::std::rc::Rc<::xrack_runtime::DynamicChildren>> {
                    match id { #containers _ => ::core::option::Option::None }
                }
            });
        }
        self.declare_templates(&mut parts)?;
        self.declare_control_reads(&mut parts)?;
        self.declare_geometry(&mut parts)?;
        self.declare_context(&mut parts, component)?;
        let global_handle = (component.attribute("global") == Some("true")).then(|| {
            quote! {
                __global_context: ::core::option::Option<::std::rc::Rc<__XrGlobals>>,
            }
        });
        let init_handle = global_handle
            .as_ref()
            .map(|_| quote!(__global_context: None,));
        let weak_handle = global_handle
            .as_ref()
            .map(|_| quote!(__global_context: __state.__globals.upgrade(),));
        let scalar_inputs = self.declare_properties(&mut parts, component, weak_handle.as_ref())?;
        self.declare_control_bindings(&mut parts)?;
        self.declare_actions(&mut parts)?;
        self.declare_dialogs(&mut parts)?;
        self.declare_playback_and_timers(&mut parts)?;
        self.declare_tables(&mut parts)?;
        self.declare_splits_and_pickers(&mut parts)?;
        self.declare_trees(&mut parts)?;
        self.declare_stacks(&mut parts)?;

        let instance_routes = self.declare_instances(&mut parts, &allocate)?;
        self.declare_callbacks(&mut parts, component)?;
        let (mut hooks, window) = self.window_hooks(&mut parts, component, root)?;
        hooks.extend(scalar_inputs);
        let (render, exclusive_dispatch) = self.declare_render(&mut parts, component, root)?;
        self.declare_virtual_rows(&mut parts)?;
        let (delegate_routes, table_routes) = self.declare_delegate_routes(&mut parts, root)?;
        let input = self.declare_input(root, instance_routes, exclusive_dispatch, table_routes)?;
        let ComponentParts {
            fields,
            defaults,
            methods,
            input_fields,
            once_initializers,
            viewport_initializers,
        } = parts;

        let finalize_construction = self.initialize_once.then(|| quote! {
            #link fn __new(__inputs: #inputs) -> Self {
                let component = Self::__allocate(__inputs);
                component.__finish_construction();
                component
            }

            #link fn __finish_construction(&self) {
                if let ::core::option::Option::Some(build) = ::xrack_runtime::LoaderBuild::current() {
                    let weak = self.as_weak();
                    build.complete(move || {
                        if let ::core::option::Option::Some(component) = weak.upgrade() {
                            component.__initialize_once();
                        }
                        Ok(())
                    });
                } else {
                    self.__initialize_once();
                }
            }

            #link fn __initialize_once(&self) {
                if self.__state.__once_initialized.replace(true) {
                    return;
                }
                #once_initializers
            }
        });

        let constructor = (component.attribute("global") != Some("true")).then(|| {
            quote! {
                pub fn new() -> Self {
                    Self::__new(::core::default::Default::default())
                }
            }
        });
        let default = constructor.as_ref().map(|_| {
            quote! {
                impl ::core::default::Default for #name {
                    fn default() -> Self { Self::new() }
                }
            }
        });
        let mut input_decl = quote! {
            #[allow(non_camel_case_types)]
            #[derive(::core::default::Default)]
            #link struct #inputs { #input_fields }
        };
        let panel = if self
            .panel_plan
            .is_some_and(|p| p.boundaries.contains(component_name))
        {
            self.panel_contract(component, ::std::mem::take(&mut input_decl), api)?
        } else {
            TokenStream::new()
        };
        let runtime_impl =
            implementation::runtime_impl(&name, &init_handle, hooks, window, table_routes);
        Ok(quote! {
            #visual_declarations

            #[allow(non_camel_case_types, dead_code)]
            #visibility struct #name {
                #link __state: ::std::rc::Rc<#state>,
                #global_handle
            }

            #[allow(non_camel_case_types, non_snake_case)]
            #link struct #state { #fields }

            #input_decl
            #panel

            #default

            // Expressions that can trap remain lazy even when a pass exposes
            // their constant operands to rustc.
            #[allow(arithmetic_overflow, unconditional_panic)]
            #[allow(dead_code, unused_mut, unused_variables, unused_parens, clippy::clone_on_copy)]
            impl #name {
                #constructor

                pub fn as_weak(&self) -> ::xrack_runtime::WeakComponent<Self> {
                    ::xrack_runtime::WeakComponent::new(
                        &self.__state, &self.__state.__binding_lifetime, |__state| Self { #weak_handle __state }
                    )
                }

                #finalize_construction

                #link fn #allocate(mut __inputs: #inputs) -> Self {
                    let __component = Self {
                        #init_handle
                        __state: ::std::rc::Rc::new_cyclic(
                            |__parent: &::std::rc::Weak<#state>| #state { #defaults },
                        ),
                    };
                    #viewport_initializers
                    __component
                }

                #methods

                #render
                #delegate_routes
                #input
            }
            #runtime_impl
        })
    }
}
