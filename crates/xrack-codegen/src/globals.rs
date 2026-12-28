//! Generate one lazy initializer per global. Only exported accessors and the
//! accessors used by each component are needed on that component's handle.
use super::*;

pub(super) fn registry(
    globals: &[OperationRef<'_>],
    link: &TokenStream,
    locale: bool,
    appearance: bool,
    finish: bool,
) -> Result<TokenStream, String> {
    if globals.is_empty() {
        return Ok(TokenStream::new());
    }
    let allocate = if finish {
        format_ident!("__allocate")
    } else {
        format_ident!("__new")
    };
    let locale_arg = locale.then(|| quote!(,locale:&::xrack_runtime::LocaleBinding));
    let locale_value = locale.then(|| quote!(__locale:locale.clone(),));
    let appearance_arg =
        appearance.then(|| quote!(,appearance:&::xrack_runtime::SystemAppearanceBinding));
    let appearance_value = appearance.then(|| quote!(__appearance:appearance.clone(),));
    let complete = finish.then(|| quote!(handle.__finish_construction();));
    let mut fields = TokenStream::new();
    let mut methods = TokenStream::new();
    for &global in globals {
        let name = global.attr("sym_name")?;
        let cell = format_ident!("__{}", rust_key(name));
        let ty = ident(name);
        let inputs = format_ident!("__Inputs_{}", rust_name(name));
        let access = global_accessor(name);
        fields.extend(quote!(#cell: ::std::cell::OnceCell<#ty>,));
        // Store only a weak reference inside each global. An exported
        // handle retains this particular root instance's registry.
        methods.extend(quote! {
            #link fn #access(registry: ::std::rc::Rc<Self> #locale_arg #appearance_arg)->#ty{
                let global=registry.#cell.get_or_init(||#ty::#allocate(#inputs{
                    __globals:registry.clone(),
                    #locale_value
                    #appearance_value
                    ..::core::default::Default::default()
                }));
                let handle=#ty{__state:global.__state.clone(),__global_context:Some(registry)};
                #complete
                handle
            }
        });
    }
    Ok(quote! {
        #[derive(::core::default::Default)]
        #[allow(non_snake_case)]
        #link struct __XrGlobals {#fields}
        #[allow(non_snake_case,dead_code)]
        impl __XrGlobals{ #methods }
    })
}

impl Generator<'_> {
    // Register at the actual read, write or callback generation site. This
    // also covers forwarded properties and operations inside nested handlers.
    pub(crate) fn global_method(&self, name: &str) -> Ident {
        self.global_uses.borrow_mut().insert(name.to_owned());
        global_accessor(name)
    }

    pub(super) fn global_accessors(
        &self,
        component: OperationRef<'_>,
    ) -> Result<TokenStream, String> {
        if self.globals.is_empty() {
            return Ok(TokenStream::new());
        }
        let registry = if component.attribute("global") == Some("true") {
            quote! {
                let ::core::option::Option::Some(registry)=self.__global_context.clone()
                    .or_else(||self.__state.__globals.upgrade())
                else{::core::unreachable!("a mounted global must have a live UI registry");};
            }
        } else {
            quote!(let registry=self.__state.__globals.clone();)
        };
        let locale = self.with_locale.then(|| quote!(,&self.__state.__locale));
        let appearance = self
            .with_appearance
            .then(|| quote!(,&self.__state.__appearance));
        let mut methods = TokenStream::new();
        let used = self.global_uses.borrow();
        for &global in self.globals {
            let name = global.attr("sym_name")?;
            let public = global.attribute("exported") == Some("true");
            if !public && !used.contains(name) {
                continue;
            }
            let visibility = public.then(|| quote!(pub));
            let ty = ident(name);
            let access = global_accessor(name);
            methods.extend(quote! {
                #visibility fn #access(&self)->#ty{
                    #registry
                    __XrGlobals::#access(registry #locale #appearance)
                }
            });
        }
        if methods.is_empty() {
            return Ok(methods);
        }
        let name = ident(self.component_name);
        Ok(quote! {
            #[allow(non_snake_case,dead_code)]
            impl #name{#methods}
        })
    }
}
