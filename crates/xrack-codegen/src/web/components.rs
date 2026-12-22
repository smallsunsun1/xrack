use super::*;

impl Interface<'_> {
    pub(super) fn component(
        &self,
        raw: &str,
        def: &Value,
        components: &Table,
    ) -> Result<TokenStream> {
        let rust = ident(raw);
        let class = camel(raw, true)?;
        let wrapper = format_ident!("Browser{}", class);
        let mut members = TokenStream::new();
        let mut names = BTreeSet::from([
            "backend".into(),
            "free".into(),
            "mount".into(),
            "constructor".into(),
            "then".into(),
        ]);
        let globals = components
            .iter()
            .filter(|(_, global)| global["global"] == true)
            .map(|(name, global)| (Some(name.as_str()), global));
        for (owner, target) in std::iter::once((None, def)).chain(globals) {
            let receiver = match owner {
                None => quote!(root),
                Some(name) => {
                    let global = format_ident!("global_{}", rust_name(name));
                    quote!(root.#global())
                }
            };
            let member = |key: &str| -> Result<String> {
                match owner {
                    Some(prefix) => Ok(format!("{}{}", camel(prefix, false)?, camel(key, true)?)),
                    None => camel(key, false),
                }
            };
            for (name, property) in object(&target["properties"])? {
                let js = member(name)?;
                declare(&mut names, &js)?;
                let ty = self.ty(text(&property["type"])?)?;
                let get = format_ident!("get_{}", rust_name(name));
                let read = format_ident!("get_{}", js);
                members.extend(quote! {
                    #[wasm_bindgen(getter = #js, unchecked_return_type = #ty)]
                    pub fn #read(&self) -> Result<JsValue, JsValue> {
                        self.0.read(|root| #receiver.#get().encode())
                    }
                });
                if property["writable"] == true {
                    let set = format_ident!("set_{}", rust_name(name));
                    let write = format_ident!("set_{}", js);
                    members.extend(quote! {
                        #[wasm_bindgen(setter = #js)]
                        pub fn #write(&self, #[wasm_bindgen(unchecked_param_type = #ty)] value: JsValue) -> Result<(), JsValue> {
                            let value = WebValue::decode(&value)?;
                            self.0.edit(|root| {
                                #receiver.#set(value);
                                Ok(())
                            })
                        }
                    });
                }
            }
            for (section, signal) in [("callbacks", false), ("signals", true)] {
                let Some(actions) = target.get(section) else {
                    continue;
                };
                for (name, action) in object(actions)? {
                    let js = member(name)?;
                    let types = array(&action["parameters"])?
                        .iter()
                        .map(|input| self.ty(text(&input["ty"])?))
                        .collect::<Result<Vec<_>>>()?;
                    let args: Vec<_> = (0..types.len()).map(|i| format_ident!("arg{i}")).collect();
                    let invoke = format_ident!(
                        "{}_{}",
                        if signal { "emit" } else { "invoke" },
                        rust_name(name)
                    );
                    let method = if signal {
                        format!("emit{}", camel(&js, true)?)
                    } else {
                        js.clone()
                    };
                    declare(&mut names, &method)?;
                    let call = format_ident!("call_{}", method);
                    let result = action["result"]
                        .as_str()
                        .map(|ty| self.ty(ty))
                        .transpose()?;
                    let (annotation, output, body) = if let Some(ref ty) = result {
                        (
                            quote!(, unchecked_return_type = #ty),
                            quote!(JsValue),
                            quote!(#receiver.#invoke(#(#args),*).encode()),
                        )
                    } else {
                        (
                            quote!(),
                            quote!(()),
                            quote!({ #receiver.#invoke(#(#args),*); Ok(()) }),
                        )
                    };
                    members.extend(quote! {
                        #[wasm_bindgen(js_name = #method #annotation)]
                        pub fn #call(&self, #(#[wasm_bindgen(unchecked_param_type = #types)] #args: JsValue),*) -> Result<#output, JsValue> {
                            #(let #args = WebValue::decode(&#args)?;)*
                            self.0.edit(|root| #body)
                        }
                    });
                    if action["method"] == true {
                        continue;
                    }
                    let on = format!("on{}", camel(&js, true)?);
                    declare(&mut names, &on)?;
                    let on_method = format_ident!("listen_{}", js);
                    let inputs = types
                        .iter()
                        .enumerate()
                        .map(|(i, ty)| format!("arg{i}: {ty}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let signature = format!(
                        "({inputs}) => {}",
                        result.as_deref().unwrap_or("void | Promise<void>")
                    );
                    let invoke_handler = if result.is_some() {
                        quote!(errors.value(|| bridge::call(&handler, &[#(#args.encode()?),*])))
                    } else {
                        quote!(errors.notify(|| bridge::call(&handler, &[#(#args.encode()?),*])))
                    };
                    let (return_type, register) = if signal {
                        let get = ident(name);
                        let pattern = crate::types::signal_payload(&args);
                        (
                            quote!(WebSubscription),
                            quote! {
                                self.0.read(|root| {
                                    let connection = #receiver.#get().connect(move |#pattern| { #invoke_handler });
                                    Ok(WebSubscription::new(connection))
                                })
                            },
                        )
                    } else {
                        let set = format_ident!("on_{}", rust_name(name));
                        (
                            quote!(()),
                            quote! {
                                self.0.edit(|root| {
                                    #receiver.#set(move |#(#args),*| { #invoke_handler });
                                    Ok(())
                                })
                            },
                        )
                    };
                    members.extend(quote! {
                        #[wasm_bindgen(js_name = #on)]
                        pub fn #on_method(&self, #[wasm_bindgen(unchecked_param_type = #signature)] handler: JsValue) -> Result<#return_type, JsValue> {
                            let handler = bridge::callback(handler)?;
                            let errors = self.0.errors();
                            #register
                        }
                    });
                }
            }
        }
        Ok(quote! {
            #[wasm_bindgen(js_name = #class)]
            pub struct #wrapper(bridge::Bound<super::#rust>);
            #[wasm_bindgen(js_class = #class)]
            impl #wrapper {
                pub async fn mount(canvas: HtmlCanvasElement, font: Option<Vec<u8>>, backend: Option<String>) -> Result<#wrapper, JsValue> {
                    let ui = super::#rust::new();
                    let weak = ui.as_weak();
                    Ok(Self(bridge::Bound::mount(canvas, ui, weak, font, backend).await?))
                }
                #[wasm_bindgen(getter)]
                pub fn backend(&self) -> String { self.0.backend() }
                #members
            }
        })
    }
}
