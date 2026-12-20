//! Create child instances and connect their handlers to the component.

use super::ComponentParts;
use crate::{
    Generator, Ident, OperationKind, OperationRef, TokenStream, callback_input_field,
    callback_method, element_key, format_ident, host_ty, ident, instance_field, parameter_ident,
    quote, rust_name, value_type,
};
impl<'a> Generator<'a> {
    pub(super) fn declare_instances(
        &self,
        parts: &mut ComponentParts,
        allocate: &Ident,
    ) -> Result<TokenStream, String> {
        let ComponentParts {
            fields,
            defaults,
            once_initializers,
            ..
        } = parts;
        let globals =
            (!self.globals.is_empty()).then(|| quote!(__globals: __inputs.__globals.clone(),));
        // With many siblings rustc at opt-level=0 can reserve stack slots
        // for every child input struct in the same Rc::new_cyclic closure.
        // Construct one child per call so those temporaries do not coexist
        // while descending into another subtree. Preserve declaration order.
        let isolate = self.instances.len() >= 32;
        if isolate {
            parts.methods.extend(quote! {
                #[inline(never)]
                fn __xr_build_child<T>(init:impl ::core::ops::FnOnce()->T)->T{init()}
            });
        }
        let mut instance_routes = TokenStream::new();
        let locale = self
            .with_locale
            .then(|| quote!(__locale: __inputs.__locale.clone(),));
        let appearance = self
            .with_appearance
            .then(|| quote!(__appearance: __inputs.__appearance.clone(),));
        for (&key, &instance) in &self.instances {
            let field = instance_field(key);
            let component_name = instance.attr("component")?;
            let component = ident(component_name);
            let child_inputs = format_ident!("__Inputs_{}", rust_name(component_name));
            let bindings = self.instance_inputs(instance, None, None)?;
            fields.extend(quote!(#field: ::xrack_runtime::LoaderChild<#component>,));
            let initializer = quote! {
                {
                    let __xr_child_inputs = #child_inputs {
                        #bindings
                        #locale
                        #appearance
                        #globals
                        ..::core::default::Default::default()
                    };
                    ::xrack_runtime::LoaderChild::new(move || #component::#allocate(__xr_child_inputs))
                }
            };
            let initializer = if isolate {
                quote!(Self::__xr_build_child(|| #initializer))
            } else {
                initializer
            };
            defaults.extend(quote!(#field:#initializer,));
            if self.initialize_once {
                once_initializers.extend(quote!(self.__state.#field.__initialize_once();));
            }
            instance_routes.extend(quote!(#key => self.__state.#field.__dispatch(id, event),));
        }

        Ok(instance_routes)
    }
    pub(super) fn declare_callbacks(
        &self,
        parts: &mut ComponentParts,
        component: OperationRef<'a>,
    ) -> Result<(), String> {
        let link = &self.link;
        let ComponentParts {
            fields,
            defaults,
            methods,
            input_fields,
            ..
        } = parts;
        for &(instance, repeat) in &self.instance_handlers {
            let owner = element_key(instance)?;
            for (ordinal, callback) in instance.children_of(OperationKind::Callback).enumerate() {
                methods.extend(self.callback_body(owner, callback, repeat, ordinal)?);
            }
        }
        for (owner, callback) in self.declared_callbacks(component) {
            let name = callback.attr("name")?;
            let invoke_internal = callback_method("invoke_cb", owner, name);
            let params = callback.parameters()?;
            let types: Vec<_> = params.iter().map(|p| host_ty(&p.ty)).collect();
            let args: Vec<_> = params.iter().map(|p| parameter_ident(&p.name)).collect();
            if callback.attribute("xr.signal") == Some("true") {
                let field = callback_method("callback_slot", owner, name);
                let body = self.statements(callback)?;
                if owner != "root" {
                    // Slotted components are inlined. Their listeners are local slot
                    // methods, with no public accessor or inputs on the parent.
                    fields.extend(quote!(#field: ::xrack_runtime::Signal<()>,));
                    defaults.extend(quote!(#field: ::xrack_runtime::Signal::new(),));
                    methods.extend(quote! {
                        #link fn #invoke_internal(&self #(, #args: #types)*) {
                            self.__state.#field.emit_dsl(#name, &(), || { #body });
                        }
                    });
                    continue;
                }
                let input_field = callback_input_field(name);
                let accessor = ident(name);
                let emit = crate::types::signal_emitter(component, name);
                let inputs = callback_method("listeners", owner, name);
                let payload = crate::types::signal_payload(&types);
                let event = crate::types::signal_payload(&args);
                let positions: Vec<_> = (0..args.len())
                    .map(|i| {
                        if args.len() == 1 {
                            quote!(__xr_event)
                        } else {
                            let index = proc_macro2::Literal::usize_unsuffixed(i);
                            quote!(__xr_event.#index)
                        }
                    })
                    .collect();
                let locals =
                    (!body.is_empty()).then(|| quote!(#(let #args = #positions.clone();)*));
                let listeners =
                    quote!(::std::vec::Vec<::std::rc::Rc<dyn ::core::ops::Fn(#(#types),*)>>);
                input_fields.extend(quote!(#link #input_field: #listeners,));
                fields.extend(quote! {
                    #field: ::xrack_runtime::Signal<#payload>,
                    #inputs: #listeners,
                });
                defaults.extend(quote! {
                    #field: ::xrack_runtime::Signal::new(),
                    #inputs: ::core::mem::take(&mut __inputs.#input_field),
                });
                methods.extend(quote! {
                    pub fn #accessor(&self) -> ::xrack_runtime::SignalReceiver<#payload> {
                        self.__state.#field.receiver()
                    }
                    pub fn #emit(&mut self #(, #args: #types)*) {
                        self.#invoke_internal(#(#args),*);
                    }
                    #link fn #invoke_internal(&self #(, #args: #types)*) {
                        let __xr_event = #event;
                        self.__state.#field.emit_dsl(#name, &__xr_event, || {
                            #locals
                            #body
                            for listener in &self.__state.#inputs {
                                listener(#(#positions.clone()),*);
                            }
                        });
                    }
                });
                continue;
            }
            let returns = self.callback_returns(callback)?;
            let public = owner == "root" && callback.attribute("xr.private") != Some("true");
            if public {
                let invoke = format_ident!("invoke_{}", rust_name(name));
                methods.extend(quote! {
                    pub fn #invoke(&mut self #(, #args: #types)*) #returns {
                        self.#invoke_internal(#(#args),*)
                    }
                });
            }
            if callback.attribute("xr.method") == Some("true") {
                let statements = self.statements(callback)?;
                let fallback = self.callback_fallback(callback)?;
                methods.extend(quote! {
                    #link fn #invoke_internal(&self #(, #args: #types)*) #returns { #statements #fallback }
                });
                continue;
            }
            let setter = callback_method("set_cb", owner, name);
            let input_field = callback_input_field(name);
            let pure = callback.attribute("pure") == Some("true");
            let handle = quote!(::std::rc::Rc<dyn ::core::ops::Fn(#(#types),*) #returns>);
            if public {
                let on = format_ident!("on_{}", rust_name(name));
                let (call_trait, installed) = super::callback_adapter(pure, params.len());
                input_fields.extend(quote!(#link #input_field: ::core::option::Option<#handle>,));
                methods.extend(quote! {
                    pub fn #on(&mut self, callback: impl #call_trait(#(#types),*) #returns + 'static) {
                        self.#setter(::std::rc::Rc::new(#installed));
                    }
                });
            }
            let (invoke_body, install) = if callback.attribute("alias_owner").is_some() {
                if callback.attribute("implementation") == Some("true") {
                    methods.extend(self.callback_body(owner, callback, None, 0)?);
                }
                let (target, name) = self
                    .callback_graph
                    .resolve(self.callback_graphs, (owner, name))?;
                (
                    self.callable_method(
                        "invoke_cb",
                        &quote!(self),
                        target,
                        name,
                        &quote!(#(#args),*),
                    ),
                    self.callable_method("set_cb", &quote!(self), target, name, &quote!(callback)),
                )
            } else {
                let field = callback_method("callback_slot", owner, name);
                let forwarded = self
                    .analysis
                    .callback_forwards
                    .get(&[(owner, name)][..])
                    .map(|forward| self.forwarded_callback(forward))
                    .transpose()?
                    .flatten();
                let incoming = match (public, forwarded) {
                    (true, Some(forwarded)) => {
                        quote!(__inputs.#input_field.take().or_else(|| #forwarded))
                    }
                    (true, None) => quote!(__inputs.#input_field.take()),
                    (false, Some(forwarded)) => forwarded,
                    (false, None) => quote!(::core::option::Option::None),
                };
                fields.extend(quote!(#field: ::xrack_runtime::CallbackSlot<#handle>,));
                defaults.extend(quote!(#field: ::xrack_runtime::CallbackSlot::new(#incoming),));
                let track = pure.then(|| quote!(self.__state.#field.track();));
                let override_result = quote! {
                    if let ::core::option::Option::Some(__callback) = self.__state.#field.get() {
                        return __callback(#(#args),*);
                    }
                };
                let statements = self.handler_statements(
                    callback,
                    crate::ExpressionContext::new(&quote!(self)),
                    &override_result,
                )?;
                let mut fallback = self.callback_fallback(callback)?;
                if pure
                    && params.is_empty()
                    && callback.cache_callback_default()
                    && let Some(result) = callback.children_of(OperationKind::Return).next()
                {
                    let cache = callback_method("default_cache", owner, name);
                    let ty = host_ty(&value_type(self.operand(result, 0)?)?);
                    fields.extend(quote!(#cache: ::xrack_runtime::Property<#ty>,));
                    defaults.extend(quote!(#cache: ::core::default::Default::default(),));
                    fallback = quote!(self.__state.#cache.get(|| { #fallback }));
                }
                (
                    quote! {
                        #track
                        #statements
                        if let ::core::option::Option::Some(__callback) = self.__state.#field.get() {
                            __callback(#(#args),*)
                        } else { #fallback }
                    },
                    quote!(self.__state.#field.set(callback);),
                )
            };
            let inline = callback
                .inline_callback_default()
                .then(|| quote!(#[inline(always)]));
            methods.extend(quote! {
                #link fn #setter(&self, callback: #handle) { #install }
                #inline
                #link fn #invoke_internal(&self #(, #args: #types)*) #returns { #invoke_body }
            });
        }

        Ok(())
    }
}
