//! Host inputs, global context and reactive property access.

use super::ComponentParts;
use crate::{
    Generator, Ident, OperationKind, OperationRef, TokenStream, Type, control_field, format_ident,
    from_host, getter, global_accessor, host_ty, ident, property_field, property_method, quote,
    rust_key, rust_name, ty, value_type, write_cached_property,
};
impl<'a> Generator<'a> {
    pub(super) fn declare_context(
        &self,
        parts: &mut ComponentParts,
        component: OperationRef<'a>,
        allocate: &Ident,
    ) -> Result<(), String> {
        let link = &self.link;
        let ComponentParts {
            fields,
            defaults,
            methods,
            input_fields,
            ..
        } = parts;
        if !self.globals.is_empty() {
            let context = if component.attribute("global") == Some("true") {
                quote!(::std::rc::Weak<__XrGlobals>)
            } else {
                quote!(::std::rc::Rc<__XrGlobals>)
            };
            let retain = if component.attribute("global") == Some("true") {
                quote!(::std::rc::Rc::downgrade(&__inputs.__globals))
            } else {
                quote!(__inputs.__globals.clone())
            };
            fields.extend(quote!(__globals: #context,));
            input_fields.extend(quote!(__globals: ::std::rc::Rc<__XrGlobals>,));
            defaults.extend(quote!(__globals: #retain,));
            for &global in self.globals {
                let name = global.attr("sym_name")?;
                let method = global_accessor(name);
                let ty = ident(name);
                let cell = format_ident!("__{}", rust_key(name));
                let inputs = format_ident!("__Inputs_{}", rust_name(name));
                let registry = if component.attribute("global") == Some("true") {
                    // Public handles retain the registry. Internally allocated
                    // globals only have a weak back-reference to avoid a cycle.
                    quote! {
                        let ::core::option::Option::Some(registry) = self.__global_context.clone()
                            .or_else(|| self.__state.__globals.upgrade())
                        else {
                            ::core::unreachable!("a mounted global must have a live UI registry");
                        };
                    }
                } else {
                    quote!(let registry = self.__state.__globals.clone();)
                };
                let locale = self
                    .with_locale
                    .then(|| quote!(__locale: self.__state.__locale.clone(),));
                let appearance = self
                    .with_appearance
                    .then(|| quote!(__appearance: self.__state.__appearance.clone(),));
                let public = if global.attribute("exported") == Some("true") {
                    quote!(pub)
                } else {
                    TokenStream::new()
                };
                let handle = quote!(#ty { __state: global.__state.clone(), __global_context: Some(registry) });
                let handle = if self.initialize_once {
                    quote!(let global = #handle; global.__finish_construction(); global)
                } else {
                    handle
                };
                methods.extend(quote! {
                    #[allow(non_snake_case)]
                    #public fn #method(&self) -> #ty {
                        #registry
                        let global = registry.#cell.get_or_init(|| #ty::#allocate(#inputs {
                            __globals: registry.clone(),
                            #locale
                            #appearance
                            ..::core::default::Default::default()
                        }));
                        #handle
                    }
                });
            }
        }
        if self.with_appearance {
            fields.extend(quote!(__appearance: ::xrack_runtime::SystemAppearanceBinding,));
            defaults.extend(quote!(__appearance: __inputs.__appearance.clone(),));
            input_fields
                .extend(quote!(#link __appearance: ::xrack_runtime::SystemAppearanceBinding,));
        }
        if self.with_locale {
            fields.extend(quote!(__locale: ::xrack_runtime::LocaleBinding,));
            defaults.extend(quote!(__locale: __inputs.__locale.clone(),));
            input_fields.extend(quote!(#link __locale: ::xrack_runtime::LocaleBinding,));
            if component.attribute("global") != Some("true") {
                let construct = if self.initialize_once {
                    quote!(Self::__allocate(::core::default::Default::default()))
                } else {
                    quote!(Self::new())
                };
                let finish = self
                    .initialize_once
                    .then(|| quote!(component.__finish_construction();));
                methods.extend(quote! {
                    pub fn new_with_locale(context: ::xrack_runtime::LocaleContext) -> Self {
                        let component = #construct;
                        ::xrack_runtime::Component::set_locale_context(&component, context);
                        #finish
                        component
                    }
                });
            }
        }

        Ok(())
    }
    pub(super) fn declare_properties(
        &self,
        parts: &mut ComponentParts,
        component: OperationRef<'a>,
    ) -> Result<TokenStream, String> {
        let mut reads = TokenStream::new();
        let mut writes = TokenStream::new();
        let link = &self.link;
        let ComponentParts {
            fields,
            defaults,
            methods,
            input_fields,
            once_initializers,
            ..
        } = parts;
        let properties = component
            .children_of(OperationKind::Property)
            .map(|p| ("root", p))
            .chain(self.element_properties.iter().copied());
        for (owner, property) in properties {
            let property_name = property.attr("name")?;
            let field = property_field(owner, property_name);
            let init = self.operand(property, 0)?;
            let value_type = value_type(init)?;
            let label = format!("{owner}.{property_name}");
            let describe = match value_type {
                Type::Int | Type::Float | Type::Bool => {
                    quote!(|v| ::core::option::Option::Some(::std::string::ToString::to_string(v)))
                }
                _ => quote!(|_| ::core::option::Option::None),
            };
            let getter = getter(owner, property_name, &value_type);
            let visibility = property.attr("visibility")?;
            let getter_visibility = if owner == "root"
                && visibility != "private"
                && value_type.list_item().is_none()
                && !matches!(value_type, Type::Record(_))
            {
                quote!(pub)
            } else {
                link.clone()
            };
            let rust_type = ty(&value_type);
            let host_type = host_ty(&value_type);
            let expression = if let Some(call) = self.root_call(property, &quote!(self)) {
                call
            } else {
                self.expr(init)?
            };
            let protected = matches!(property.attribute("mode"), Some("formula" | "bound-input"));
            let once = property.attribute("mode") == Some("once");
            let writable = owner == "root" && property.host_writable();
            let write_method = property_method("write", owner, property_name);
            let reset_method = property_method("reset", owner, property_name);
            let mut shared_read = quote!(::std::rc::Rc::new(self.#getter()));
            let (read, write, clear) = if property.attribute("alias") == Some("true") {
                let (target, name) = self
                    .alias_graph
                    .resolve(self.alias_graphs, (owner, property_name))?;
                let (write, clear) = if self
                    .unlinked_controls
                    .iter()
                    .any(|&(key, prop, _)| (key, prop) == (target, name))
                {
                    let field = control_field(target, name);
                    (
                        self.set_control_property(self.elements[target], name, &quote!(value))?,
                        quote!(self.__state.#field.reset();),
                    )
                } else {
                    (
                        self.set_property(target, name, &quote!(value)),
                        self.property_call(
                            "reset",
                            &quote!(self),
                            target,
                            name,
                            &TokenStream::new(),
                        ),
                    )
                };
                (expression, write, clear)
            } else {
                let incoming = self.forwarded_input((owner, property_name));
                let has_input = writable || incoming.is_some();
                if has_input {
                    fields.extend(quote!(#field: ::xrack_runtime::InputProperty<#rust_type>,));
                    let incoming = match (writable, incoming) {
                        (true, Some(aliases)) => quote!(__inputs.#field.take().or(#aliases)),
                        (true, None) => quote!(__inputs.#field.take()),
                        (false, Some(aliases)) => aliases,
                        (false, None) => unreachable!(),
                    };
                    defaults
                        .extend(quote!(#field: (#incoming).unwrap_or_default().traced(#label,#describe).protect_binding(),));
                    if self.initialize_once {
                        once_initializers.extend(quote!(self.__state.#field.freeze_initial();));
                    }
                } else {
                    fields.extend(quote!(#field: ::xrack_runtime::Property<#rust_type>,));
                    defaults.extend(quote!(#field: ::xrack_runtime::Property::<#rust_type>::default().traced(#label,#describe),));
                }
                let mut read = quote!(self.__state.#field.get(|| #expression));
                shared_read = quote!(self.__state.#field.get_shared(|| #expression));
                if once {
                    let seed = if has_input {
                        let seed = format_ident!("__once_{}", field);
                        fields.extend(quote!(#seed: ::xrack_runtime::Property<#rust_type>,));
                        defaults.extend(quote!(#seed: ::core::default::Default::default(),));
                        seed
                    } else {
                        field.clone()
                    };
                    let initial = quote!(self.__state.#seed.get_once(|| #expression));
                    once_initializers.extend(quote!(let _ = #initial;));
                    if has_input {
                        read = quote!(self.__state.#field.get(|| #initial));
                        shared_read = quote!(self.__state.#field.get_shared(|| #initial));
                    } else {
                        shared_read = quote!(::std::rc::Rc::new(#initial));
                        read = initial;
                    }
                }
                let write = if protected {
                    quote!(let _ = value;)
                } else {
                    write_cached_property(&field, &quote!(value), Some(&value_type))
                };
                let clear = (!protected && !once).then(|| quote!(self.__state.#field.reset();));
                (read, write, clear.unwrap_or_default())
            };
            if owner == "root" && value_type == Type::String {
                let read = property_method("get_shared", owner, property_name);
                methods.extend(quote! {
                    #link fn #read(&self) -> ::std::rc::Rc<::std::string::String> { #shared_read }
                });
            }
            methods.extend(quote! {
                #getter_visibility fn #getter(&self) -> #rust_type { #read }
                #link fn #write_method(&self, value: #rust_type) { #write }
                #link fn #reset_method(&self) { #clear }
            });
            if owner == "root" && property.host_storage() {
                let capture = format_ident!("__xr_host_capture_{}", rust_name(property_name));
                let restore = format_ident!("__xr_host_restore_{}", rust_name(property_name));
                methods.extend(quote! {
                    #[doc(hidden)]
                    pub(crate) fn #capture(&self) -> #rust_type { self.#getter() }
                    #[doc(hidden)]
                    pub(crate) fn #restore(&self, value:#rust_type) { self.#write_method(value); }
                });
            }
            if owner == "root" && visibility != "private" && matches!(value_type, Type::Record(_)) {
                let get = format_ident!("get_{}", rust_name(property_name));
                let value = if writable {
                    quote!(self.#getter())
                } else {
                    quote!({
                        let mut value = self.#getter();
                        ::xrack_runtime::ReadOnlyRecord::make_read_only(&mut value);
                        value
                    })
                };
                methods.extend(quote! {
                    pub fn #get(&self) -> #rust_type { #value }
                });
            }
            if owner == "root" && visibility != "private" && value_type.list_item().is_some() {
                let snapshot = format_ident!("get_{}", rust_name(property_name));
                let model = format_ident!("model_{}", rust_name(property_name));
                let restrict = match &value_type {
                    Type::RecordList(_) if !writable => quote!(.read_only_records()),
                    ty if !writable && *ty != Type::TouchPoints => quote!(.read_only()),
                    _ => TokenStream::new(),
                };
                methods.extend(quote! {
                    pub fn #model(&self) -> #rust_type { self.#getter()#restrict }
                    pub fn #snapshot(&self) -> #host_type { self.#model().snapshot() }
                });
            }
            if writable {
                let setter = format_ident!("set_{}", rust_name(property_name));
                let variant = match value_type {
                    Type::Bool => Some(quote!(Bool)),
                    Type::Int => Some(quote!(Int)),
                    Type::Float => Some(quote!(Float)),
                    Type::String => Some(quote!(String)),
                    Type::Color => Some(quote!(Color)),
                    Type::Length => Some(quote!(Length)),
                    Type::Percent => Some(quote!(Percent)),
                    _ => None,
                };
                if let Some(variant) = variant {
                    reads.extend(quote! {
                        #property_name => ::core::option::Option::Some(::xrack_runtime::Value::#variant(self.#getter())),
                    });
                    writes.extend(quote! {
                        (#property_name, ::xrack_runtime::Value::#variant(value)) => self.#setter(value),
                    });
                }
                let reset = format_ident!("reset_{}", rust_name(property_name));
                input_fields.extend(quote! {
                    #link #field: ::core::option::Option<::xrack_runtime::InputProperty<#rust_type>>,
                });
                let input = from_host(quote!(value), &value_type);
                methods.extend(quote! {
                    pub fn #setter(&mut self, value: #host_type) {
                        self.#write_method(#input);
                    }
                });
                if !once {
                    methods.extend(quote! {
                        pub fn #reset(&mut self) {
                            self.#reset_method();
                        }
                    });
                }
                if value_type.list_item().is_some() {
                    let bind_model = format_ident!("bind_model_{}", rust_name(property_name));
                    methods.extend(quote! {
                        pub fn #bind_model(&mut self, model: #rust_type) {
                            self.#write_method(model);
                        }
                    });
                }
            }
        }

        if reads.is_empty() {
            return Ok(TokenStream::new());
        }
        Ok(quote! {
            fn input_scalar(&self, name:&::core::primitive::str)->::core::option::Option<::xrack_runtime::Value>{
                match name {#reads _=>::core::option::Option::None}
            }
            fn set_input_scalar(&mut self,name:&::core::primitive::str,value: ::xrack_runtime::Value)->::core::primitive::bool{
                match (name,value) {#writes _=>return false}
                true
            }
        })
    }
}
