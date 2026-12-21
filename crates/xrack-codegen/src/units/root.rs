//! Compile pure scalar root bindings into the launcher. Keep their typed
//! inputs stable across edits, and read through the original getters only
//! when the expression actually needs them.
use super::*;

fn scalar(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Bool
            | Type::Int
            | Type::Float
            | Type::String
            | Type::Length
            | Type::Percent
            | Type::Color
    )
}

impl<'a> Generator<'a> {
    fn portable(&self, op: OperationRef<'a>, reads: &BTreeSet<&str>) -> Result<bool, String> {
        if !scalar(&value_type(op)?) {
            return Ok(false);
        }
        match op.kind() {
            OperationKind::Read => Ok(owner(op) == "root" && reads.contains(op.attr("value")?)),
            OperationKind::Literal => Ok(true),
            OperationKind::Binary
            | OperationKind::Unary
            | OperationKind::Select
            | OperationKind::Cast
            | OperationKind::Concat => {
                for i in 0..op.operand_count() {
                    if !self.portable(self.operand(op, i)?, reads)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    pub(crate) fn plan_root_bindings(
        &mut self,
        component: OperationRef<'a>,
        root: OperationRef<'a>,
    ) -> Result<(), String> {
        let mut reads = BTreeSet::new();
        for property in component.children_of(OperationKind::Property) {
            if property.attribute("visibility") != Some("private")
                && scalar(&value_type(self.operand(property, 0)?)?)
            {
                reads.insert(property.attr("name")?);
            }
        }
        for binding in root
            .children()
            .filter(|op| matches!(op.kind(), OperationKind::Bind | OperationKind::LayoutBind))
            .chain(component.children_of(OperationKind::Property).filter(|op| {
                op.attribute("alias") != Some("true") && op.attribute("mode") == Some("formula")
            }))
        {
            let value = self.operand(binding, 0)?;
            if matches!(value.kind(), OperationKind::Literal | OperationKind::Read)
                || !self.portable(value, &reads)?
            {
                continue;
            }
            let property = binding.kind() == OperationKind::Property;
            let name = binding.attr("name")?;
            let field = format_ident!(
                "{}_{}",
                if property { "property" } else { "window" },
                rust_name(name)
            );
            self.root_bindings.insert((property, name), (value, field));
        }
        Ok(())
    }

    pub(crate) fn root_call(
        &self,
        binding: OperationRef<'a>,
        receiver: &TokenStream,
    ) -> Option<TokenStream> {
        if self.root_bindings.is_empty() {
            return None;
        }
        let key = (
            binding.kind() == OperationKind::Property,
            binding.attribute("name")?,
        );
        let (value, field) = self.root_bindings.get(&key)?;
        if binding.operand(0)? != value.result(0)? {
            return None;
        }
        Some(quote!((__xr_root_bindings().#field)(#receiver)))
    }

    pub(crate) fn emit_root_bindings(
        &self,
        component: OperationRef<'a>,
        api: &mut TokenStream,
        implementation: &mut TokenStream,
    ) -> Result<TokenStream, String> {
        if self.root_bindings.is_empty() {
            return Ok(TokenStream::new());
        }
        let name = ident(self.component_name);
        let mut declarations = TokenStream::new();
        let mut forward = TokenStream::new();
        for p in component.children_of(OperationKind::Property) {
            let kind = value_type(self.operand(p, 0)?)?;
            if p.attribute("visibility") == Some("private") || !scalar(&kind) {
                continue;
            }
            let method = getter("root", p.attr("name")?, &kind);
            let rust = ty(&kind);
            declarations.extend(quote!(fn #method(&self) -> #rust;));
            forward.extend(quote!(fn #method(&self) -> #rust { #name::#method(self) }));
            if kind == Type::String {
                // The concatenation emitter borrows the shared string buffer.
                let shared = property_method("get_shared", "root", p.attr("name")?);
                declarations.extend(quote!(fn #shared(&self) -> ::std::rc::Rc<#rust>;));
                forward.extend(
                    quote!(fn #shared(&self) -> ::std::rc::Rc<#rust> { #name::#shared(self) }),
                );
            }
        }
        let mut fields = TokenStream::new();
        let mut functions = TokenStream::new();
        // Emit last so added constants never renumber slots in the host.
        for (value, field) in self.root_bindings.values() {
            let rust = ty(&value_type(*value)?);
            let body = self.expr_in(*value, ExpressionContext::new(&quote!(__root)))?;
            fields.extend(quote!(pub #field: fn(&dyn __XrRootReads) -> #rust,));
            functions.extend(quote!(#field: |__root| #body,));
        }
        api.extend(quote! {
            #[doc(hidden)]
            #[allow(non_snake_case)]
            pub trait __XrRootReads { #declarations }
            #[doc(hidden)]
            #[allow(non_snake_case)]
            pub struct __XrRootBindings { #fields }
            #[doc(hidden)]
            pub static __XR_ROOT_BINDINGS: ::std::sync::OnceLock<__XrRootBindings> = ::std::sync::OnceLock::new();
            #[inline]
            #[doc(hidden)]
            pub fn __xr_root_bindings() -> &'static __XrRootBindings {
                match __XR_ROOT_BINDINGS.get() {
                    ::core::option::Option::Some(table) => table,
                    ::core::option::Option::None => panic!("Install AOT mounts before constructing the root"),
                }
            }
        });
        implementation.extend(quote! {
            #[allow(non_snake_case)]
            impl __XrRootReads for #name { #forward }
        });
        Ok(quote! {
            __XR_ROOT_BINDINGS.set(__XrRootBindings { #functions }).map_err(|_| "AOT root bindings already installed")?;
        })
    }
}
