//! Generate the host-facing Rust API for development-mode components.

use crate::{Type, host_ty, ident, rust_name};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use xrack_mlir::OperationKind;
use xrack_mlir::{Module, OperationRef};

pub(crate) mod records;

pub fn generate_live(module: &Module, filename: &str, cargo: bool) -> Result<TokenStream, String> {
    module.verify()?;
    let public = xrack_mlir::HostInterface::from_module(module)?;
    let mut output = TokenStream::new();
    for op in module
        .operations()
        .filter(|op| op.kind() == OperationKind::RecordDecl)
    {
        let record = xrack_mlir::RecordDeclRef::from_operation(op)?;
        if public.includes_record(record.name) {
            crate::emit_record_type(&mut output, record.name, &record.fields, &record.variants)?;
            output.extend(records::codec(&record)?);
        }
    }
    let mut accessors = TokenStream::new();
    for global in module.operations().filter(|op| {
        op.kind() == OperationKind::Component
            && op.attribute("exported") == Some("true")
            && op.attribute("global") == Some("true")
    }) {
        let name = global.attr("sym_name")?;
        let method = crate::global_accessor(name);
        let ty = ident(name);
        accessors.extend(quote! {
            #[allow(non_snake_case)]
            pub fn #method(&self) -> #ty {
                self.0.global::<#ty>().unwrap_or_else(|error| {
                    ::core::panic!("XRack live global {}: {}", #name, error)
                })
            }
        });
    }
    for component in module.operations().filter(|op| {
        op.kind() == OperationKind::Component && op.attribute("exported") == Some("true")
    }) {
        let name = component.attr("sym_name")?;
        let is_global = component.attribute("global") == Some("true");
        let rust_name = ident(name);
        let open = if cargo {
            quote!(::xrack_preview::LiveComponent::open_bundled(
                #filename, #name, ::core::env!("XRACK_LIVE_COMPILER"), ::core::env!("CARGO_MANIFEST_DIR")
            ))
        } else {
            quote!(::xrack_preview::open_live(#filename, #name))
        };
        let mut methods = accessors.clone();
        let (contract, receiver) = if is_global {
            (
                quote! {
                    const GLOBAL_NAME: ::core::option::Option<&'static ::core::primitive::str> =
                        ::core::option::Option::Some(#name);
                },
                quote!(self.0.current()),
            )
        } else {
            let interface = public.live_component_json(name)?;
            methods.extend(quote! {
                pub fn try_new() -> ::core::result::Result<Self, ::std::string::String> {
                    let live: ::xrack_preview::LiveComponent<Self> = (#open)?;
                    ::core::result::Result::Ok(Self(live))
                }

                pub fn new() -> Self {
                    Self::try_new().unwrap_or_else(|error| ::core::panic!("XRack live reload: {}", error))
                }
            });
            output.extend(quote! {
                impl ::core::default::Default for #rust_name {
                    fn default() -> Self { Self::new() }
                }
            });
            (
                quote! {
                    const HOST_INTERFACE: ::core::option::Option<&'static ::core::primitive::str> =
                        ::core::option::Option::Some(#interface);
                },
                quote!(self.0.component()),
            )
        };
        for property in component.children_of(OperationKind::Property) {
            let visibility = property.attr("visibility")?;
            if visibility != "private" {
                methods.extend(property_methods(property, property.host_writable())?);
            }
        }
        for callback in component.children_of(OperationKind::Callback) {
            if callback.attribute("xr.private") == Some("true") {
                continue;
            }
            methods.extend(callback_methods(component, callback)?);
        }
        output.extend(quote! {
            pub struct #rust_name(::xrack_preview::LiveComponent<Self>);

            impl ::xrack_preview::LiveUi for #rust_name {
                #contract

                fn from_live(component: ::xrack_preview::LiveComponent<Self>) -> Self {
                    Self(component)
                }
            }

            #[allow(dead_code, clippy::clone_on_copy)]
            impl #rust_name {
                pub fn as_weak(&self) -> ::xrack_runtime::WeakComponent<Self> {
                    self.0.as_weak()
                }

                pub fn render(&self) -> ::xrack_runtime::Node {
                    ::xrack_runtime::Component::render(self)
                }

                // Resolve the view against the latest instance on every call.
                pub fn dynamic_container(&self, id: &str) -> ::core::option::Option<::std::rc::Rc<::xrack_runtime::DynamicChildren>> {
                    self.0.current().dynamic_container(id)
                }

                // A reload can remove a named stack or change its page list.
                pub fn stack_snapshot(&self, id: &str) -> ::core::option::Option<::std::sync::Arc<::xrack_runtime::StackSnapshot>> {
                    self.0.current().stack_snapshot(id).ok()
                }

                pub fn navigate_stack(&mut self, id: &str, action: ::xrack_runtime::StackNavigation<'_>) -> bool {
                    self.0.current().navigate_stack(id, action).unwrap_or(false)
                }

                fn __xr_component(&self) -> impl ::xrack_runtime::Component {
                    #receiver
                }

                #methods
            }

            impl ::xrack_runtime::Component for #rust_name {
                fn render(&self) -> ::xrack_runtime::Node {
                    self.__xr_component().render()
                }

                fn render_shared(&self) -> ::std::rc::Rc<::xrack_runtime::Node> {
                    self.__xr_component().render_shared()
                }

                fn scene_dirty(&self) -> ::core::primitive::bool {
                    self.__xr_component().scene_dirty()
                }

                ::xrack_runtime::component_capabilities!(
                    VirtualContent, WindowController, ComponentInspector, TableOperations
                );
                ::xrack_preview::__xr_forward_component_methods!(@core self, __xr_component);
            }

            impl ::xrack_runtime::capabilities::VirtualContent for #rust_name {
                ::xrack_preview::__xr_forward_component_methods!(@VirtualContent self, __xr_component);
            }

            impl ::xrack_runtime::capabilities::WindowController for #rust_name {
                ::xrack_preview::__xr_forward_component_methods!(@WindowController self, __xr_component);
                ::xrack_preview::__xr_forward_component_methods!(@context self, __xr_component);
            }

            impl ::xrack_runtime::capabilities::ComponentInspector for #rust_name {
                fn source_generation(&self) -> ::core::primitive::u64 {
                    ::xrack_runtime::ComponentExt::source_generation(&self.__xr_component())
                }
                fn window_inspector(&self, scene: &::std::rc::Rc<::xrack_runtime::Node>)
                    -> ::core::option::Option<::xrack_runtime::WindowInspector>
                {
                    ::xrack_runtime::ComponentExt::window_inspector(&self.__xr_component(), scene)
                }
            }

            impl ::xrack_runtime::capabilities::TableOperations for #rust_name {
                ::xrack_preview::__xr_forward_component_methods!(@TableOperations self, __xr_component);
            }
        });
    }
    Ok(output)
}

fn operand_type(op: OperationRef<'_>) -> Result<Type, String> {
    op.operand(0)
        .ok_or_else(|| format!("{} has no value operand", op.name()))?
        .xr_type()
}

fn value_variant(ty: &Type) -> Result<Ident, String> {
    // Built-ins share their Rust variant with xrack_runtime::Value. Record
    // names and DSL spelling aliases must never become generated identifiers.
    let variant = match ty {
        Type::SceneModel3D => "SceneObjects",
        Type::GradientStop => return Err("gradient stops are internal to brush expressions".into()),
        ty => ty.variant_name(),
    };
    Ok(format_ident!("{variant}"))
}

fn pack_value(ty: &Type, variant: &Ident, source: TokenStream) -> TokenStream {
    let source = if matches!(ty, Type::Transform3D | Type::MeshNode3D) {
        quote!(::std::sync::Arc::new(#source))
    } else if *ty == Type::TouchPoints {
        quote!(::xrack_runtime::TouchPoints::from(#source))
    } else if let Type::Record(_) = ty {
        quote!((#source).__xr_into_record())
    } else if let Type::RecordList(name) = ty {
        let record = ident(name);
        quote!(::xrack_runtime::RecordList::new(#name, (#source).into_iter().map(#record::__xr_into_record).collect()))
    } else if matches!(
        ty,
        Type::Hit3DList | Type::PhysicsContact3DList | Type::PhysicsHit3DList
    ) {
        quote!(::xrack_runtime::VecModel::from(#source))
    } else {
        source
    };
    quote!(::xrack_runtime::Value::#variant(#source))
}

fn unpack_value(ty: &Type, source: TokenStream) -> TokenStream {
    if matches!(ty, Type::Transform3D | Type::MeshNode3D) {
        return quote!((*#source).clone());
    }
    if *ty == Type::TouchPoints {
        return quote!((#source).into_snapshot());
    }
    if matches!(ty, Type::Record(_) | Type::RecordList(_)) {
        let decoded = records::unpack(ty, source);
        return quote!((#decoded).ok_or_else(|| ::std::string::String::from("incompatible XRack record payload"))?);
    }
    if matches!(
        ty,
        Type::Hit3DList | Type::PhysicsContact3DList | Type::PhysicsHit3DList
    ) {
        quote!((#source).into_snapshot())
    } else {
        source
    }
}

fn property_methods(property: OperationRef<'_>, writable: bool) -> Result<TokenStream, String> {
    let name = property.attr("name")?;
    let name_rust = rust_name(name);
    let ty = operand_type(property)?;
    let rust_type = host_ty(&ty);
    let variant = value_variant(&ty)?;
    let get = format_ident!("get_{name_rust}");
    let try_get = format_ident!("try_get_{name_rust}");
    let snapshot = unpack_value(&ty, quote!(value));
    let from_asset = (ty == Type::Image).then(|| {
        quote!(
            ::xrack_runtime::Value::ImageAsset(asset) => ::core::result::Result::Ok(asset.into()),
        )
    });
    let mut methods = quote! {
        pub fn #try_get(&self) -> ::core::result::Result<#rust_type, ::std::string::String> {
            let value = self.0.current().get_snapshot(#name)
                .map_err(|error| error.to_string())?;
            match value {
                ::xrack_runtime::Value::#variant(value) => ::core::result::Result::Ok(#snapshot),
                #from_asset
                _ => ::core::result::Result::Err(::std::format!("XRack live property {} has an incompatible value", #name)),
            }
        }

        pub fn #get(&self) -> #rust_type {
            self.#try_get().unwrap_or_else(|error| ::core::panic!("XRack live property {}: {}", #name, error))
        }
    };
    if writable {
        let set = format_ident!("set_{name_rust}");
        let reset = format_ident!("reset_{name_rust}");
        let packed = pack_value(&ty, &variant, quote!(value));
        methods.extend(quote! {
            pub fn #set(&mut self, value: #rust_type) {
                self.0.current().set(#name, #packed).unwrap();
            }

        });
        if property.attribute("mode") != Some("once") {
            methods.extend(quote! {
                pub fn #reset(&mut self) {
                    self.0.current().reset(#name).unwrap();
                }
            });
        }
    }
    if matches!(
        ty,
        Type::StringList
            | Type::IntList
            | Type::DateList
            | Type::Hit3DList
            | Type::PhysicsContact3DList
            | Type::PhysicsHit3DList
    ) {
        let model = format_ident!("model_{name_rust}");
        let (item, access, value) = if ty == Type::IntList {
            (
                quote!(::core::primitive::i64),
                quote!(int_model),
                quote!(::xrack_runtime::Value::IntModel(model)),
            )
        } else if ty == Type::DateList {
            (
                quote!(::xrack_runtime::Date),
                quote!(date_model),
                quote!(::xrack_runtime::Value::DateModel(model)),
            )
        } else if ty == Type::Hit3DList {
            (
                quote!(::xrack_runtime::Hit3D),
                quote!(hit3d_model),
                quote!(::xrack_runtime::Value::Hit3DList(model)),
            )
        } else if ty == Type::PhysicsContact3DList {
            (
                quote!(::xrack_runtime::PhysicsContact3D),
                quote!(physics_contact3d_model),
                quote!(::xrack_runtime::Value::PhysicsContact3DList(model)),
            )
        } else if ty == Type::PhysicsHit3DList {
            (
                quote!(::xrack_runtime::PhysicsHit3D),
                quote!(physics_hit3d_model),
                quote!(::xrack_runtime::Value::PhysicsHit3DList(model)),
            )
        } else {
            (
                quote!(::std::string::String),
                quote!(string_model),
                quote!(model.into()),
            )
        };
        methods.extend(quote! {
            pub fn #model(&self) -> ::xrack_runtime::VecModel<#item> {
                self.0.current().#access(#name).unwrap()
            }
        });
        if writable {
            let bind = format_ident!("bind_model_{name_rust}");
            methods.extend(quote! {
                pub fn #bind(&mut self, model: ::xrack_runtime::VecModel<#item>) {
                    self.0.current().set(#name, #value).unwrap();
                }
            });
        }
    }
    Ok(methods)
}

fn callback_methods(
    component: OperationRef<'_>,
    callback: OperationRef<'_>,
) -> Result<TokenStream, String> {
    let name = callback.attr("name")?;
    let parameters = callback.parameters()?;
    let types: Vec<_> = parameters
        .iter()
        .map(|parameter| host_ty(&parameter.ty))
        .collect();
    let variants = parameters
        .iter()
        .map(|parameter| value_variant(&parameter.ty))
        .collect::<Result<Vec<_>, _>>()?;
    let args: Vec<_> = (0..parameters.len())
        .map(|index| format_ident!("arg{index}"))
        .collect();
    let patterns: Vec<_> = parameters
        .iter()
        .zip(&variants)
        .zip(&args)
        .map(|((parameter, variant), arg)| {
            if parameter.ty == Type::Image {
                quote!(#arg)
            } else {
                quote!(::xrack_runtime::Value::#variant(#arg))
            }
        })
        .collect();
    let packed_args = parameters
        .iter()
        .zip(&args)
        .zip(&variants)
        .map(|((parameter, arg), variant)| pack_value(&parameter.ty, variant, quote!(#arg)));
    if callback.attribute("xr.signal") == Some("true") {
        let accessor = ident(name);
        let emit = crate::types::signal_emitter(component, name);
        let payload = crate::types::signal_payload(&types);
        let values = parameters
            .iter()
            .zip(&args)
            .map(|(param, arg)| {
                let value = quote!(#arg.clone());
                if param.ty == Type::Image {
                    quote!(#arg.host_image()?)
                } else if matches!(param.ty, Type::Record(_) | Type::RecordList(_)) {
                    let decoded = records::unpack(&param.ty, value);
                    quote!((#decoded)?)
                } else {
                    unpack_value(&param.ty, value)
                }
            })
            .collect::<Vec<_>>();
        let event = crate::types::signal_payload(&values);
        return Ok(quote! {
            pub fn #emit(&mut self #(, #args: #types)*) {
                self.0.current().emit_signal(#name,&[#(#packed_args),*])
                    .unwrap_or_else(|error| ::core::panic!("XRack live signal {}: {}",#name,error));
            }
            pub fn #accessor(&self) -> ::xrack_runtime::SignalReceiver<#payload> {
                self.0.current().signal(#name)
                    .unwrap_or_else(|error| ::core::panic!("XRack live signal {}: {}", #name, error))
                    .project(|args| {
                        let [#(#patterns),*] = args.as_slice() else {
                            return ::core::option::Option::None;
                        };
                        ::core::option::Option::Some(#event)
                    })
            }
        });
    }
    let name_rust = rust_name(name);
    let invoke = format_ident!("invoke_{name_rust}");
    let try_invoke = format_ident!("try_invoke_{name_rust}");
    let result = callback
        .children_of(OperationKind::Return)
        .next()
        .map(operand_type)
        .transpose()?;
    let returns = result.as_ref().map(host_ty).unwrap_or_else(|| quote!(()));
    let result = result
        .as_ref()
        .map(|ty| value_variant(ty).map(|variant| (ty, variant)))
        .transpose()?;
    let unpack = if let Some((ty, variant)) = &result {
        let snapshot = unpack_value(ty, quote!(value));
        let from_asset = (**ty == Type::Image).then(|| {
            quote!(
                ::core::option::Option::Some(::xrack_runtime::Value::ImageAsset(asset)) =>
                    ::core::result::Result::Ok(asset.into()),
            )
        });
        quote! {
            match result {
                ::core::option::Option::Some(::xrack_runtime::Value::#variant(value)) => ::core::result::Result::Ok(#snapshot),
                #from_asset
                _ => ::core::result::Result::Err(::std::format!("XRack live callback {} returned an incompatible value", #name)),
            }
        }
    } else {
        quote! { let _ = result; ::core::result::Result::Ok(()) }
    };
    let register = (callback.attribute("xr.method") != Some("true")).then(|| {
        let on = format_ident!("on_{name_rust}");
        let unpacked_args = parameters.iter().zip(&args).map(|(parameter, arg)| {
            if parameter.ty == Type::Image {
                quote!(#arg.host_image().ok_or_else(|| ::std::format!("XRack live callback {} expected an image", #name))?)
            } else {
                unpack_value(&parameter.ty, quote!(#arg.clone()))
            }
        });
        let args_value = quote!(#(#args),*);
        let (call, bind, bound) = if callback.attribute("pure") == Some("true") {
            (
                quote!(callback(#args_value)),
                TokenStream::new(),
                quote!(::core::ops::Fn),
            )
        } else {
            (
                quote! {
                    callback.try_call(|handler| handler(#args_value))
                        .map_err(|error| error.to_string())?
                },
                quote!(let callback = ::xrack_runtime::EffectfulCallback::new(callback);),
                quote!(::core::ops::FnMut),
            )
        };
        let invoke_handler = if let Some((ty, variant)) = &result {
            let packed = pack_value(ty, variant, quote!(value));
            quote! {
                let value = #call;
                ::core::result::Result::Ok(::core::option::Option::Some(#packed))
            }
        } else {
            quote! { #call; ::core::result::Result::Ok(::core::option::Option::None) }
        };
        quote! {
            pub fn #on(&mut self, callback: impl #bound(#(#types),*) -> #returns + 'static) {
                #bind
                self.0.on(#name, ::std::rc::Rc::new(move |arguments| {
                    let [#(#patterns),*] = arguments else {
                        return ::core::result::Result::Err(::std::format!("XRack live callback {} received incompatible arguments", #name));
                    };
                    #(let #args = #unpacked_args;)*
                    #invoke_handler
                })).unwrap();
            }
        }
    });
    Ok(quote! {
        #register
        pub fn #try_invoke(&mut self #(, #args: #types)*)
            -> ::core::result::Result<#returns, ::std::string::String>
        {
            let result = self.0.current()
                .invoke(#name, &[#(#packed_args),*])
                .map_err(|error| error.to_string())?;
            #unpack
        }

        pub fn #invoke(&mut self #(, #args: #types)*) -> #returns {
            self.#try_invoke(#(#args),*)
                .unwrap_or_else(|error| ::core::panic!("XRack live callback {}: {}", #name, error))
        }
    })
}
