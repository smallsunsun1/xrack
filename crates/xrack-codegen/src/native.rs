//! Generate typed adapters only for the (possibly imported/aliased) records
//! reachable from Native calls. The interpreter still uses the checked wire ABI.
use super::*;
use xrack_syntax::{ast::EnumVariantSchema, native::NativeOp};

macro_rules! bindings {
    ($($variant:ident $name:literal $module:ident::$method:ident($($arg:ident:$ty:ident),*) -> $ret:ident $(@$out:ident)? $(using $service:ident)? $doc:literal;)+)=>{
        fn binding(op:NativeOp)->(&'static str,&'static [&'static str]){
            match op{$(NativeOp::$variant=>(stringify!($($service)?),&[$(stringify!($ty)),*]),)+}
        }
    }
}
xrack_syntax::native_calls!(bindings);

pub(super) fn call(
    op: NativeOp,
    args: &[TokenStream],
    receiver: &TokenStream,
    result: &Type,
) -> TokenStream {
    let sig = op.signature();
    let module = ident(sig.module);
    let method = ident(sig.function);
    let (service, inputs) = binding(op);
    let mut names = Vec::new();
    let mut eval = TokenStream::new();
    for (i, (arg, kind)) in args.iter().zip(inputs).enumerate() {
        let local = format_ident!("__xr_native_arg_{i}");
        let value = match *kind {
            "IntList" | "StringList" => quote!((#arg).snapshot_field()),
            _ if !sig.layouts[i].is_empty() => {
                let ty = ident(kind);
                quote!(<::xrack_runtime::world::#ty as ::core::convert::From<_>>::from(#arg))
            }
            _ => arg.clone(),
        };
        eval.extend(quote!(let #local=#value;));
        names.push(local);
    }
    // Even a nominal layout can be a user expression with an observable read.
    // Evaluate arguments before borrowing a per-instance service.
    if let Some(i) = sig.template {
        let layout = &args[i];
        eval.extend(quote!(let _ = #layout;));
    }
    let body = if service.is_empty() {
        quote!(::xrack_runtime::native::#module::#method(#(#names),*))
    } else {
        let ty = ident(service);
        quote!(#receiver.__state.__binding_lifetime.with_native::<::xrack_runtime::native::#module::#ty,_>(
            |__xr_instance|::xrack_runtime::native::#module::#method(__xr_instance,#(#names),*)))
    };
    let output =
        if sig.template.is_some() || matches!(sig.result, Some(Type::IntList | Type::StringList)) {
            let ty = crate::types::ty(result);
            quote!(<#ty as ::core::convert::From<_>>::from(#body))
        } else {
            body
        };
    if eval.is_empty() {
        output
    } else {
        quote!({#eval #output})
    }
}

type Pair = (String, String);
pub(super) fn collect(
    op: OperationRef<'_>,
    layouts: &[&str],
    needed: &mut BTreeSet<Pair>,
) -> Result<(), String> {
    for (i, layout) in layouts.iter().enumerate() {
        if !layout.is_empty()
            && let Type::Record(actual) =
                op.operand(i).ok_or("missing Native argument")?.xr_type()?
        {
            needed.insert((actual.to_string(), layout.to_string()));
        }
    }
    Ok(())
}

// Field keys are the XR names. Rust members may be renamed independently.
fn field_info() -> BTreeMap<(&'static str, &'static str), (&'static str, &'static str)> {
    let mut out = BTreeMap::new();
    macro_rules! inner {
        ([$ty:ident]) => {
            stringify!($ty)
        };
        ($ty:ident) => {
            stringify!($ty)
        };
    }
    macro_rules! record {
        ($name:ident {$($field:ident:$ty:tt=>$key:literal,)*})=>{
            $(out.insert((stringify!($name),$key),(stringify!($field),inner!($ty)));)*
        }
    }
    macro_rules! skip {
        ($($t:tt)*) => {};
    }
    xrack_syntax::world_schema!(record, skip);
    xrack_syntax::native_schema!(record, skip, skip);
    out
}

pub(super) fn adapters(
    out: &mut TokenStream,
    roots: BTreeSet<Pair>,
    records: &BTreeMap<&str, Vec<Parameter>>,
    enums: &BTreeMap<&str, Vec<EnumVariantSchema>>,
) -> Result<(), String> {
    if roots.is_empty() {
        return Ok(());
    }
    let keys = field_info();
    let mut pending: Vec<_> = roots.into_iter().collect();
    let mut emitted = BTreeSet::new();
    while let Some((actual, layout)) = pending.pop() {
        let layout = resolve_layout(&layout, &actual, records)?.to_owned();
        if !emitted.insert((actual.clone(), layout.clone())) {
            continue;
        }
        let local = ident(&actual);
        let expected = ident(&layout);
        let native = quote!(::xrack_runtime::world::#expected);
        let (read, write) = if let Some(variants) = enums.get(actual.as_str()) {
            let mut read = Vec::new();
            let mut write = Vec::new();
            for variant in variants {
                let tag = ident(&variant.name);
                let values = (0..variant.fields.len())
                    .map(|i| format_ident!("f{i}"))
                    .collect::<Vec<_>>();
                let args = if values.is_empty() {
                    TokenStream::new()
                } else {
                    quote!((#(#values),*))
                };
                read.push(quote!(#local::#tag #args=> #native::#tag #args));
                write.push(quote!(#native::#tag #args=> #local::#tag #args));
            }
            (
                quote!(match src{#(#read),*}),
                quote!(match src{#(#write),*}),
            )
        } else {
            let mut read = Vec::new();
            let mut write = Vec::new();
            for field in records
                .get(actual.as_str())
                .ok_or("missing native schema")?
            {
                let &(name, kind) = keys
                    .get(&(layout.as_str(), field.name.as_str()))
                    .ok_or_else(|| format!("missing native field {layout}.{}", field.name))?;
                let public = ident(&field.name);
                let private = ident(name);
                let (a, b) = match &field.ty {
                    Type::Record(child) | Type::RecordList(child) => {
                        pending.push((child.to_string(), kind.to_owned()));
                        if matches!(&field.ty, Type::RecordList(_)) {
                            (
                                quote!(src.#public.snapshot_field().into_iter().map(::core::convert::Into::into).collect()),
                                quote!(::xrack_runtime::VecModel::from(src.#private.into_iter().map(::core::convert::Into::into).collect::<::std::vec::Vec<_>>())),
                            )
                        } else {
                            (quote!(src.#public.into()), quote!(src.#private.into()))
                        }
                    }
                    Type::IntList | Type::StringList => (
                        quote!(src.#public.snapshot_field()),
                        quote!(src.#private.into()),
                    ),
                    _ => (quote!(src.#public), quote!(src.#private)),
                };
                read.push(quote!(#private:#a));
                write.push(quote!(#public:#b));
            }
            (quote!(#native{#(#read),*}), quote!(#local{#(#write),*}))
        };
        out.extend(quote! {
            impl ::core::convert::From<#local> for #native{ fn from(src:#local)->Self{#read} }
            impl ::core::convert::From<#native> for #local{ fn from(src:#native)->Self{#write} }
        });
    }
    Ok(())
}

// SavePayload is a structural union. Select by the checked fields, since
// clients may rename the record on import.
fn resolve_layout<'a>(
    name: &'a str,
    actual: &str,
    records: &BTreeMap<&str, Vec<Parameter>>,
) -> Result<&'a str, String> {
    if name != "SavePayload" {
        return Ok(name);
    }
    let fields = records.get(actual).ok_or("unknown save payload schema")?;
    if fields.iter().any(|f| f.name == "stacks") {
        Ok("InventorySavePayload")
    } else if fields.iter().any(|f| f.name == "events") {
        Ok("ObjectiveSavePayload")
    } else if fields.iter().any(|f| f.name == "sections") {
        Ok("GameSaveBundle")
    } else {
        Err("invalid save payload schema".into())
    }
}

pub(super) fn world_call(
    kind: GeometryFunction,
    args: &[TokenStream],
    types: &[Type],
    receiver: &TokenStream,
    result: &Type,
    records: &BTreeMap<&str, Vec<Parameter>>,
) -> Result<TokenStream, String> {
    use GeometryFunction::*;
    let (layouts, template) = kind.world_layouts().ok_or("unknown world call")?;
    if layouts.len() != args.len() {
        return Err("invalid world argument count".into());
    }
    let mut eval = TokenStream::new();
    let mut save_type = None;
    for (i, (value, ty)) in args.iter().zip(types).enumerate() {
        let slot = format_ident!("__xr_world_arg_{i}");
        let expr = match ty {
            Type::Record(name) => {
                let layout = ident(resolve_layout(layouts[i], name, records)?);
                if Some(i) == template && !matches!(kind, WorldApply | WorldQuery) {
                    eval.extend(quote!(let _ = #value;));
                    save_type = Some(layout);
                    continue;
                }
                quote!(<::xrack_runtime::world::#layout as ::core::convert::From<_>>::from(#value))
            }
            Type::StringList => quote!((#value).snapshot_field()),
            Type::PhysicsWorld3D => value.clone(),
            _ => return Err("invalid world call argument".into()),
        };
        eval.extend(quote!(let #slot=#expr;));
    }
    let ty = crate::types::ty(result);
    let life = quote!(&#receiver.__state.__binding_lifetime);
    let body = match kind {
        SpawnApply => quote!(::xrack_runtime::world::calls::spawn(#life,__xr_world_arg_0)),
        SpawnInspect => quote!(::xrack_runtime::world::calls::inspect(#life,__xr_world_arg_0)),
        SpawnBodies => {
            quote!(::xrack_runtime::world::calls::bodies(#life,__xr_world_arg_0,&__xr_world_arg_2))
        }
        SpawnSensors => {
            quote!(::xrack_runtime::world::calls::sensors(#life,__xr_world_arg_0,&__xr_world_arg_2))
        }
        WorldApply => quote!(::xrack_runtime::world::calls::apply(
            &__xr_world_arg_0,
            __xr_world_arg_1,
            __xr_world_arg_2,
            &__xr_world_arg_3
        )),
        WorldQuery => quote!(::xrack_runtime::world::calls::query(
            __xr_world_arg_0,
            __xr_world_arg_1
        )),
        WorldEncode | BundleEncode => {
            quote!(::core::option::Option::Some(__xr_world_arg_0.encode()))
        }
        WorldDecode | BundleDecode => {
            let name = save_type.ok_or("missing world output type")?;
            quote!(::xrack_runtime::world::#name::decode(&__xr_world_arg_0))
        }
        _ => return Err("unexpected world call".into()),
    };
    Ok(quote!({#eval (#body).map(<#ty as ::core::convert::From<_>>::from).unwrap_or_default()}))
}
