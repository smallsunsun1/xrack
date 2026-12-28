//! Native panel boundaries. A parent sees the input record, public members
//! and event routing interface. Only the launcher imports the concrete panel.
//! The factory is a plain Rust function. Each handle owns the same Rc state
//! as the inline component, including the binding lifetime and repeat keys.
use super::*;

impl CompilationPlan {
    pub fn with_panels(mut self, module: &Module, names: &[String]) -> Result<Self, String> {
        if names.is_empty() {
            return Ok(self);
        }
        for key in names {
            if !self.units.iter().any(|u| &u.name == key) || !self.panels.insert(key.clone()) {
                return Err(format!("Unknown or repeated AOT panel {key}"));
            }
        }
        if !self.separate_values {
            return Err("Native panels require separate AOT values".into());
        }
        for op in module
            .operations()
            .filter(|op| op.kind() == OperationKind::Component)
        {
            let caller = op.attr("sym_name")?;
            let mut used = Source::default();
            collect(op, &mut used)?;
            for child in used.imports {
                if self.crosses(caller, &child)? {
                    self.boundaries.insert(child);
                }
            }
        }
        Ok(self)
    }

    pub fn panels(&self) -> &BTreeSet<String> {
        &self.panels
    }

    pub(crate) fn crosses(&self, caller: &str, child: &str) -> Result<bool, String> {
        let Some(key) = self.owner(child)? else {
            return Ok(false);
        };
        Ok(self.panels.contains(key) && self.owner(caller)? != Some(key))
    }
}

/// The implementation and the contract are generated from the same typed
/// IR and the same input fields. Private helpers never enter this interface.
impl<'a> Generator<'a> {
    pub(crate) fn delegate_borrow(
        &self,
        symbol: &str,
        handle: TokenStream,
    ) -> Result<TokenStream, String> {
        if let Some(plan) = self.panel_plan
            && plan.crosses(self.component_name, symbol)?
        {
            return Ok(quote!(&mut *#handle.__state));
        }
        Ok(quote!(&mut #handle))
    }

    pub(crate) fn panel_contract(
        &self,
        op: OperationRef<'a>,
        inputs_decl: TokenStream,
        api: &mut TokenStream,
    ) -> Result<TokenStream, String> {
        let symbol = self.component_name;
        let name = ident(symbol);
        let suffix = rust_name(symbol);
        let inputs = format_ident!("__Inputs_{suffix}");
        let contract = format_ident!("__Panel_{suffix}");
        let factory = format_ident!("__PANEL_{suffix}");
        let register = format_ident!("__register_{suffix}");
        let mut methods = TokenStream::new();
        let mut forwarding = TokenStream::new();
        // Keep concrete function signatures checked by the Rust compiler.
        let mut method = |id: Ident, params: Vec<(Ident, TokenStream)>, ret: TokenStream| {
            let (args, types): (Vec<_>, Vec<_>) = params.into_iter().unzip();
            methods.extend(quote!(fn #id(&self #(,#args:#types)*) #ret;));
            forwarding.extend(quote! {
                fn #id(&self #(,#args:#types)*) #ret { #name::#id(self #(,#args)*) }
            });
        };
        macro_rules! route {
            ($id:ident ($($arg:ident : $ty:ty),* $(,)?) $(-> $out:ty)?)=>{
                method(
                    format_ident!("{}",stringify!($id)),
                    vec![$((format_ident!("{}",stringify!($arg)),quote!($ty))),*],
                    quote!($(-> $out)?),
                );
            }
        }
        route!(
            __dispatch(
                id: &::core::primitive::str,
                event: &::core::primitive::str,
            ) -> ::core::primitive::bool
        );
        route!(
            __dispatch_path(
                path: &[::core::primitive::usize],
                event: &::core::primitive::str,
                input: ::xrack_runtime::InputRoute<'_>,
            ) -> ::core::primitive::bool
        );
        route!(
            __control_path(
                path: &[::core::primitive::usize],
                node: &::xrack_runtime::Node,
                action: ::xrack_runtime::ControlAction,
                input: ::xrack_runtime::InputRoute<'_>,
            ) -> ::core::primitive::bool
        );
        route!(
            __focus_path(
                path: &[::core::primitive::usize],
                event: ::xrack_runtime::FocusEvent,
            ) -> ::core::primitive::bool
        );
        route!(
            __key_path(
                path: &[::core::primitive::usize],
                phase: ::xrack_runtime::KeyPhase,
                event: &::xrack_runtime::KeyEvent,
            ) -> ::xrack_runtime::EventResult
        );
        route!(
            __wheel_path(
                path: &[::core::primitive::usize],
                event: &::xrack_runtime::WheelEvent,
            ) -> ::xrack_runtime::EventResult
        );
        route!(
            __pointer_path(
                path: &[::core::primitive::usize],
                event: &::xrack_runtime::PointerEvent,
            ) -> ::core::primitive::bool
        );
        route!(
            __drag_path(
                path: &[::core::primitive::usize],
                event: &::xrack_runtime::DragEvent,
            ) -> ::core::primitive::bool
        );
        route!(
            __range_path(
                path: &[::core::primitive::usize],
                node: &::xrack_runtime::Node,
                action: ::xrack_runtime::RangeAction,
                input: ::xrack_runtime::InputRoute<'_>,
            ) -> ::core::primitive::bool
        );
        route!(
            __edit_path(
                path: &[::core::primitive::usize],
                node: &::xrack_runtime::Node,
                text: ::std::string::String,
                input: ::xrack_runtime::InputRoute<'_>,
            ) -> ::core::primitive::bool
        );
        if op.attribute("xr.object") == Some("true") {
            route!(__observe_component(node: &mut ::xrack_runtime::Node));
            route!(
                __object_timers(timers: &mut ::std::vec::Vec<::xrack_runtime::TimerRegistration>)
            );
        }
        if self.initialize_once {
            route!(__initialize_once());
            route!(__finish_construction());
        }
        for prop in op.children_of(OperationKind::Property) {
            if prop.attr("visibility")? == "private" {
                continue;
            }
            let key = prop.attr("name")?;
            let kind = value_type(self.operand(prop, 0)?)?;
            let ty = ty(&kind);
            method(getter("root", key, &kind), vec![], quote!(->#ty));
            method(
                property_method("write", "root", key),
                vec![(format_ident!("value"), ty.clone())],
                quote!(),
            );
            method(property_method("reset", "root", key), vec![], quote!());
            if kind == Type::String {
                method(
                    property_method("get_shared", "root", key),
                    vec![],
                    quote!(->::std::rc::Rc<::std::string::String>),
                );
            }
        }
        for cb in op.children_of(OperationKind::Callback) {
            if cb.attribute("xr.private") == Some("true") {
                continue;
            }
            let args = cb
                .parameters()?
                .iter()
                .map(|p| (parameter_ident(&p.name), host_ty(&p.ty)))
                .collect();
            method(
                callback_method("invoke_cb", "root", cb.attr("name")?),
                args,
                self.callback_returns(cb)?,
            );
        }
        if op
            .children_of(OperationKind::Element)
            .next()
            .is_some_and(|root| {
                matches!(
                    root.item_kind(),
                    Some(ItemKind::Window | ItemKind::ApplicationWindow)
                )
            })
        {
            let mount = quote!(
                ::std::boxed::Box<
                    dyn ::core::ops::Fn() -> ::core::option::Option<
                            ::std::boxed::Box<dyn ::xrack_runtime::Component>,
                        >,
                >
            );
            methods.extend(quote! {
                fn __request_close(&self);
                fn __weak_window(&self)->#mount;
            });
            forwarding.extend(quote!{
                fn __request_close(&self){self.__state.__window.request_close();}
                fn __weak_window(&self)->#mount{
                    let weak=self.as_weak();
                    ::std::boxed::Box::new(move||weak.upgrade().map(|window|
                        ::std::boxed::Box::new(window) as ::std::boxed::Box<dyn ::xrack_runtime::Component>))
                }
            });
        }
        let initialize = self.initialize_once.then(|| {
            quote!(if finish {
                component.__finish_construction();
            })
        });
        let allocate = if self.initialize_once {
            format_ident!("__allocate")
        } else {
            format_ident!("__new")
        };
        api.extend(quote!{
            #inputs_decl
            #[doc(hidden)]
            #[allow(non_camel_case_types,non_snake_case)]
            pub trait #contract: ::xrack_runtime::Component{
                fn __clone_handle(&self)->::std::boxed::Box<dyn #contract>;
                #methods
            }
            impl ::core::clone::Clone for ::std::boxed::Box<dyn #contract>{
                fn clone(&self)->Self{ self.__clone_handle() }
            }
            #[doc(hidden)]
            #[allow(non_upper_case_globals)]
            pub static #factory: ::std::sync::OnceLock<fn(#inputs, ::core::primitive::bool)->::std::boxed::Box<dyn #contract>>=::std::sync::OnceLock::new();
            #[allow(non_camel_case_types)]
            pub struct #name {pub __state: ::std::boxed::Box<dyn #contract>}
            impl ::core::ops::Deref for #name{
                type Target=dyn #contract;
                fn deref(&self)->&Self::Target{&*self.__state}
            }
            impl #name{
                fn __mount(inputs:#inputs,finish: ::core::primitive::bool)->Self{
                    match #factory.get(){
                        ::core::option::Option::Some(new)=>Self{__state:new(inputs,finish)},
                        ::core::option::Option::None=>::core::panic!("Missing AOT panel registration: {}",#symbol)
                    }
                }
                pub fn __allocate(inputs:#inputs)->Self{Self::__mount(inputs,false)}
                pub fn __new(inputs:#inputs)->Self{Self::__mount(inputs,true)}
            }
        });
        Ok(quote! {
            #[allow(non_snake_case)]
            impl #contract for #name{
                fn __clone_handle(&self)->::std::boxed::Box<dyn #contract>{
                    ::std::boxed::Box::new(Self{__state:self.__state.clone()})
                }
                #forwarding
            }
            #[doc(hidden)]
            #[allow(non_snake_case,unused_variables)]
            pub fn #register()->::core::result::Result<(),&'static ::core::primitive::str>{
                #factory.set(|inputs,finish|{
                    let component=#name::#allocate(inputs);
                    #initialize
                    ::std::boxed::Box::new(component)
                }).map_err(|_|"AOT panel already installed")
            }
        })
    }
}

impl GeneratedUnits {
    pub(super) fn emit_mounts(&mut self, prefix: &::core::primitive::str) -> Result<(), String> {
        if self.plan.panels.is_empty() {
            return Ok(());
        }
        let mut setup = TokenStream::new();
        if self.plan.split_root && !self.registration.is_empty() {
            let common = &self.common;
            setup.extend(quote!(#[allow(unused_imports)] use ::#common::*;));
        }
        setup.extend(self.registration.clone());
        for symbol in &self.plan.boundaries {
            let key = self
                .plan
                .owner(symbol)?
                .ok_or("AOT root cannot be a panel")?;
            let unit = format_ident!("{prefix}_{key}");
            let register = format_ident!("__register_{}", rust_name(symbol));
            setup.extend(quote!(::#unit::#register()?;));
        }
        if !self.runtime_values {
            for name in &self.plan.panels {
                let unit = format_ident!("{prefix}_{name}");
                setup.extend(quote!(::#unit::__install_shape()?;));
            }
        }
        self.mounts = Some(quote! {
            #[allow(arithmetic_overflow, unconditional_panic, unused_parens, clippy::clone_on_copy)]
            pub fn install()->::core::result::Result<(),&'static ::core::primitive::str>{
                #setup
                ::core::result::Result::Ok(())
            }
        });
        Ok(())
    }
}
