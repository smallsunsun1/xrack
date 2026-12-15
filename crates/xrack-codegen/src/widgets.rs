//! Adapt generated SDK entries for composition inside a native Rust view.
//! Property access, callback dispatch and rendering are the ordinary AOT code.
use crate::{
    Module, OperationKind, TokenStream, Type, format_ident, global_accessor, host_ty, ident, quote,
    rust_name,
};
use std::collections::BTreeMap;

#[doc(hidden)]
pub fn widget_extensions(
    module: &Module,
    slots: &BTreeMap<String, Vec<(String, String)>>,
) -> Result<TokenStream, String> {
    let mut out = TokenStream::new();
    for c in module
        .operations()
        .filter(|c| c.kind() == OperationKind::Component && c.attribute("exported") == Some("true"))
    {
        let name = c.attr("sym_name")?;
        let ty = ident(name);
        if c.attribute("global") == Some("true") {
            let accessor = global_accessor(name);
            out.extend(quote! {
                impl #ty {
                    pub fn new() -> Self { XrackWidgetGlobals::new().#accessor() }
                }
                impl ::core::default::Default for #ty {
                    fn default()->Self{Self::new()}
                }
            });
            continue;
        }
        if name == "XrackWidgetGlobals" {
            continue;
        }
        let builder = format_ident!("{}Builder", rust_name(name));
        let inputs = format_ident!("__Inputs_{}", rust_name(name));
        let mut methods = TokenStream::new();
        for property in c
            .children_of(OperationKind::Property)
            .filter(|p| p.host_writable())
        {
            let field = property.attr("name")?;
            let member = crate::property_field("root", field);
            let method = ident(field);
            let input = property
                .operand(0)
                .ok_or("missing widget input")?
                .xr_type()?;
            let param = host_ty(&input);
            let runtime = crate::ty(&input);
            let arg = if matches!(input, Type::String | Type::Brush) {
                quote!(impl ::xrack::ui::IntoBinding<#param>)
            } else {
                quote!(impl ::xrack::ui::IntoBinding<#param, ::xrack::ui::Exact>)
            };
            let value = crate::from_host(quote!(value), &input);
            let bound = crate::from_host(quote!(read()), &input);
            methods.extend(quote! {
                pub fn #method(mut self, input:#arg)->Self {
                    self.0.#member=Some(match input.into_binding() {
                        ::xrack::ui::Binding::Constant(value) => {
                            let property = ::xrack_runtime::InputProperty::<#runtime>::default();
                            property.set_if_changed_by(#value, |_,_|false);
                            property
                        }
                        ::xrack::ui::Binding::Reactive(read) =>
                            ::xrack_runtime::InputProperty::<#runtime>::bound(move || #bound),
                    });
                    self
                }
            });
            if property.attribute("visibility") == Some("in-out") && input.list_item().is_none() {
                let link = format_ident!("link_{}", rust_name(field));
                methods.extend(quote! {
                    pub fn #link(mut self,state:&::xrack::ui::State<#param>)->Self{
                        let read=state.clone();
                        let write=state.clone();
                        self.0.#member=Some(::xrack_runtime::InputProperty::linked(
                            move|| Some(read.get()),move|value|write.set(value)
                        ));
                        self
                    }
                });
            }
        }
        for callback in c.children_of(OperationKind::Callback) {
            if callback.attribute("xr.private") == Some("true")
                || callback.attribute("xr.method") == Some("true")
                || callback.attribute("xr.observe").is_some()
            {
                continue;
            }
            let field = callback.attr("name")?;
            let member = crate::callback_input_field(field);
            let method = format_ident!("on_{}", rust_name(field));
            let types = callback
                .parameters()?
                .into_iter()
                .map(|p| host_ty(&p.ty))
                .collect::<Vec<_>>();
            let (call_trait, returns, install) = if callback.attribute("xr.signal") == Some("true")
            {
                (
                    quote!(::core::ops::Fn),
                    TokenStream::new(),
                    quote!(self.0.#member.push(::std::rc::Rc::new(callback));),
                )
            } else {
                let returns =
                    if let Some(result) = callback.children_of(OperationKind::Return).next() {
                        let output = host_ty(
                            &result
                                .operand(0)
                                .ok_or("missing callback result")?
                                .xr_type()?,
                        );
                        quote!(-> #output)
                    } else {
                        TokenStream::new()
                    };
                let (call_trait, installed) = crate::component::callback_adapter(
                    callback.attribute("pure") == Some("true"),
                    types.len(),
                );
                (
                    call_trait,
                    returns,
                    quote!(self.0.#member=Some(::std::rc::Rc::new(#installed));),
                )
            };
            methods.extend(quote! {
                pub fn #method(mut self,callback:impl #call_trait(#(#types),*) #returns + 'static)->Self{
                    #install
                    self
                }
            });
        }
        out.extend(quote! {
            impl ::core::clone::Clone for #ty {
                fn clone(&self)->Self {Self{__state:self.__state.clone()}}
            }
            #[must_use]
            #[derive(Default)]
            pub struct #builder(#inputs);
            impl #builder {
                #methods
                pub fn build(self)->#ty {#ty::__new(self.0)}
            }
            impl #ty { pub fn builder()->#builder {#builder::default()} }
        });
        // A real window is its own Component host. Only embeddable views need
        // a native child adapter and local event routing.
        let root = c
            .children_of(OperationKind::Element)
            .next()
            .ok_or("missing widget root")?;
        if matches!(
            root.item_kind(),
            Some(crate::ItemKind::Window | crate::ItemKind::ApplicationWindow)
        ) {
            continue;
        }
        let mut view_type = quote!(::xrack::ui::ComponentView);
        let mut create = quote!(::xrack::ui::ComponentView::new(self.clone()));
        if let Some(placements) = slots.get(name) {
            let view = format_ident!("{}View", rust_name(name));
            let members = placements.iter().map(|(slot, container)| {
                let method = if slot.is_empty() {
                    format_ident!("child")
                } else {
                    ident(slot)
                };
                quote! {
                    pub fn #method(mut self,item:impl Into<::xrack::ui::Element>)->Self {
                        self.0=self.0.attach(#container,item);
                        self
                    }
                }
            });
            let dimensions=["x","y","width","height"].map(|key|{
                let method=ident(key);
                quote!(pub fn #method(mut self,value: impl ::xrack::ui::IntoBinding<::xrack::Length>)->Self{self.0=self.0.#method(value);self})
            });
            out.extend(quote!{
                #[must_use]
                pub struct #view(::xrack::ui::ComponentView);
                impl #view{
                    pub fn id(mut self,id:impl Into<::std::sync::Arc<str>>)->Self{self.0=self.0.id(id);self}
                    #(#dimensions)*
                    #(#members)*
                }
                impl From<#view> for ::xrack::ui::Element {
                    fn from(view:#view)->Self{view.0.into()}
                }
            });
            view_type = quote!(#view);
            create = quote!(#view(#create));
        }
        out.extend(quote! {
            impl #ty {
                pub fn view(&self)->#view_type{#create}
            }
            impl From<&#ty> for ::xrack::ui::Element {
                fn from(item:&#ty)->Self{item.view().into()}
            }
            impl From<#ty> for ::xrack::ui::Element {
                fn from(item:#ty)->Self{item.view().into()}
            }
        });
    }
    Ok(out)
}
