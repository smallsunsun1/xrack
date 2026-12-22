use super::*;

impl Interface<'_> {
    pub(super) fn record(&self, name: &str, def: &Value) -> Result<(String, TokenStream)> {
        let rust = ident(name);
        let ts = camel(name, true)?;
        let variants = array(&def["variants"])?;
        let (declaration, decode, encode) = if variants.is_empty() {
            let fields = self.fields(array(&def["fields"])?)?;
            let FieldSet { types, ids, keys } = fields;
            (
                format!("export interface {ts} {{ {} }}", types.join("; ")),
                quote! {
                    bridge::object(input)?;
                    Ok(Self { #(#ids: bridge::read(input, #keys)?,)* })
                },
                quote! {
                    let out = bridge::record();
                    #(bridge::write(&out, #keys, &self.#ids)?;)*
                    Ok(out)
                },
            )
        } else {
            let mut members = Vec::new();
            let mut readers = TokenStream::new();
            let mut writers = TokenStream::new();
            for variant in variants {
                let tag = text(&variant["name"])?;
                let id = ident(tag);
                let fields = array(&variant["fields"])?;
                let (payload, construct, pattern, write) = match text(&variant["shape"])? {
                    "unit" => (String::new(), quote!(), quote!(), quote!()),
                    "tuple" => {
                        let types = fields
                            .iter()
                            .map(|f| self.ty(text(&f["ty"])?))
                            .collect::<Result<Vec<_>>>()?;
                        let vars: Vec<_> =
                            (0..fields.len()).map(|i| format_ident!("arg{i}")).collect();
                        let indices: Vec<u32> = (0..fields.len() as u32).collect();
                        let len = fields.len() as u32;
                        (
                            format!("; values: [{}]", types.join(", ")),
                            quote! { (#(bridge::tuple_field(input, #indices, #len)?,)*) },
                            quote! { (#(#vars),*) },
                            quote! {
                                let values = bridge::array();
                                #(values.push(&#vars.encode()?);)*
                                bridge::put(&out, "values", &values)?;
                            },
                        )
                    }
                    "named" => {
                        let FieldSet { types, ids, keys } = self.fields(fields)?;
                        let locals: Vec<_> = (0..ids.len())
                            .map(|i| format_ident!("payload{i}"))
                            .collect();
                        (
                            format!("; fields: {{ {} }}", types.join("; ")),
                            quote! { { #(#ids: bridge::read(&bridge::field(input, "fields")?, #keys)?,)* } },
                            quote! { { #(#ids: #locals),* } },
                            quote! {
                                let fields = bridge::record();
                                #(bridge::write(&fields, #keys, #locals)?;)*
                                bridge::put(&out, "fields", &fields)?;
                            },
                        )
                    }
                    shape => return Err(format!("unsupported browser enum shape '{shape}'")),
                };
                members.push(format!("{{ tag: '{tag}'{payload} }}"));
                readers.extend(quote! { #tag => Ok(Self::#id #construct), });
                writers.extend(quote! { Self::#id #pattern => {
                    let out = bridge::record();
                    bridge::put(&out, "tag", &JsValue::from_str(#tag))?;
                    #write
                    Ok(out)
                }});
            }
            (
                format!("export type {ts} = {};", members.join(" | ")),
                quote! {
                    let tag: String = bridge::read(input, "tag")?;
                    match tag.as_str() {
                        #readers
                        _ => Err(bridge::invalid(concat!("invalid ", #ts, " tag"))),
                    }
                },
                quote! { match self { #writers } },
            )
        };
        Ok((
            declaration,
            quote! {
                impl WebValue for super::#rust {
                    fn decode(input:&JsValue) -> Result<Self, JsValue> { #decode }
                    fn encode(&self) -> Result<JsValue, JsValue> { #encode }
                }
            },
        ))
    }

    fn fields(&self, fields: &[Value]) -> Result<FieldSet> {
        let mut result = FieldSet::default();
        let mut seen = BTreeSet::new();
        for field in fields {
            let name = text(&field["name"])?;
            let key = camel(name, false)?;
            declare(&mut seen, &key)?;
            result.ids.push(ident(name));
            result
                .types
                .push(format!("{key}: {}", self.ty(text(&field["ty"])?)?));
            result.keys.push(key);
        }
        Ok(result)
    }
}

#[derive(Default)]
struct FieldSet {
    types: Vec<String>,
    ids: Vec<Ident>,
    keys: Vec<String>,
}
