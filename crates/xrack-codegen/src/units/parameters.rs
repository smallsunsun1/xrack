//! Literal pools for an opt-in native iteration build. One bank per output
//! keeps insertion in a child from renumbering slots in sibling crates.
//! Decoded scalars and module-wide declaration offsets move out of generated
//! Rust. Operators, reads, callbacks and control flow use normal AOT emitters.
use super::*;
use std::cell::RefCell;
use xrack_resources::literal::Literal as Scalar;

#[derive(Default)]
pub(in crate::units) struct Pool {
    pub(super) words: Vec<u64>,
    pub(super) strings: Vec<String>,
}

#[derive(Clone, Copy)]
pub(crate) struct Bank<'a> {
    pub(super) index: usize,
    pub(crate) runtime_values: bool,
    pub(super) pool: &'a RefCell<Pool>,
}

impl Bank<'_> {
    pub(crate) fn word(self, value: u64) -> TokenStream {
        let index = self.index;
        let mut pool = self.pool.borrow_mut();
        let slot = pool.words.len();
        pool.words.push(value);
        quote!(__xr_aot_word(#index, #slot))
    }

    /// Keep one stable slot per occurrence. Sharing slots by string value
    /// would change the generated code when two references become equal.
    pub(crate) fn text(self, value: String) -> TokenStream {
        let index = self.index;
        let mut pool = self.pool.borrow_mut();
        let slot = pool.strings.len();
        pool.strings.push(value);
        quote!(__xr_aot_text(#index,#slot))
    }

    pub(crate) fn literal(self, spelling: &str, kind: Type) -> Result<TokenStream, String> {
        Ok(match xrack_resources::literal::decode(&kind, spelling)? {
            Scalar::Int(v) => {
                let bits = self.word(v as u64);
                quote!((#bits as ::core::primitive::i64))
            }
            Scalar::Float(v) => {
                let bits = self.word(v.to_bits());
                quote!(::core::primitive::f64::from_bits(#bits))
            }
            Scalar::Length(v) => {
                let bits = self.word(v.0.to_bits());
                quote!(::xrack_runtime::Length(::core::primitive::f64::from_bits(#bits)))
            }
            Scalar::Percent(v) => {
                let bits = self.word(v.0.to_bits());
                quote!(::xrack_runtime::Percent(::core::primitive::f64::from_bits(#bits)))
            }
            Scalar::Color(v) => {
                let bits = self.word(u64::from(v.0));
                quote!(::xrack_runtime::Color(#bits as ::core::primitive::u32))
            }
            Scalar::Bool(v) => {
                let bits = self.word(u64::from(v));
                quote!((#bits != 0))
            }
            Scalar::String(v) => {
                let text = self.text(v);
                quote!(::std::string::String::from(#text))
            }
            _ => return crate::literal(spelling, kind),
        })
    }
}

pub(super) fn emit(result: &mut GeneratedUnits, mounted_interface: Option<u64>) {
    if result.pools.is_empty() {
        return;
    }
    if result.runtime_values {
        emit_runtime(result, mounted_interface);
        return;
    }
    let mut arrays = Vec::new();
    let mut sizes = Vec::new();
    for (index, pool) in result.pools.iter().enumerate() {
        let pool = pool.borrow();
        let words = &pool.words;
        let text = &pool.strings;
        let (n, m) = (words.len(), text.len());
        arrays.push(quote!((&[#(#words),*], &[#(#text),*])));
        if index == 0 && result.plan.split_root {
            sizes.push(quote!(
                *__XR_ROOT_SHAPE
                    .get()
                    .ok_or("Missing AOT root registration")?
            ));
            result.shared.extend(quote! {
                #[doc(hidden)]
                pub static __XR_ROOT_SHAPE: ::std::sync::OnceLock<(::core::primitive::usize, ::core::primitive::usize)> = ::std::sync::OnceLock::new();
            });
            result.registration.extend(quote! {
                __XR_ROOT_SHAPE.set((#n,#m)).map_err(|_| "AOT root shape already installed")?;
            });
        } else if let Some(i) = index.checked_sub(1)
            && result.plan.panels.contains(&result.plan.units[i].name)
        {
            let unit = &result.plan.units[i];
            let shape = format_ident!("__XR_SHAPE_{}", unit.name);
            sizes.push(quote!(*#shape.get().ok_or("Missing AOT panel registration")?));
            result.shared.extend(quote!{
                #[allow(non_upper_case_globals)]
                pub static #shape: ::std::sync::OnceLock<(::core::primitive::usize,::core::primitive::usize)> = ::std::sync::OnceLock::new();
            });
            if let Some(body) = result.units.get_mut(&unit.name) {
                body.extend(quote! {
                    pub fn __install_shape()->::core::result::Result<(), &'static ::core::primitive::str>{
                        #shape.set((#n,#m)).map_err(|_|"Panel shape already installed")
                    }
                });
            }
        } else {
            sizes.push(quote!((#n,#m)));
        }
    }
    result.parameters = Some(quote! {
        pub static VALUES: &[(&[u64], &[&str])] = &[#(#arrays),*];
    });
    result.shared.extend(quote!{
        #[doc(hidden)]
        pub type __XrValues = ::std::vec::Vec<(::std::vec::Vec<u64>,::std::vec::Vec<::std::string::String>)>;
        #[doc(hidden)]
        pub static __XR_AOT_VALUES: ::std::sync::OnceLock<__XrValues> = ::std::sync::OnceLock::new();
        #[inline]
        fn __xr_values() -> &'static __XrValues {
            match __XR_AOT_VALUES.get() {
                Some(values)=>values,
                None=>panic!("Install the AOT value table before creating the first component"),
            }
        }
        #[doc(hidden)]
        #[inline]
        pub fn __xr_aot_word(bank:usize,slot:usize)->u64 { __xr_values()[bank].0[slot] }
        #[doc(hidden)]
        #[inline]
        pub fn __xr_aot_text(bank:usize,slot:usize)->&'static str { &__xr_values()[bank].1[slot] }
    });
    result.root.extend(quote! {
        /// Called once by a self-contained binary before constructing its UI.
        pub fn install_aot_values(values:&[(&[u64], &[&str])])
            ->::core::result::Result<(), &'static str>{
            install_aot_data(values.iter().map(|(words,text)|(
                words.to_vec(),text.iter().map(|s|::std::string::String::from(*s)).collect()
            )).collect())
        }
        /// Install the equivalent table supplied by a local build system.
        pub fn install_aot_data(values: __XrValues) -> ::core::result::Result<(), &'static str>{
            if !values.iter().map(|(w,s)|(w.len(),s.len())).eq([#(#sizes),*]){
                return Err("AOT value table does not match the generated units");
            }
            __XR_AOT_VALUES.set(values).map_err(|_|"AOT values already installed")
        }
    });
}

impl GeneratedUnits {
    pub fn value_data(&self) -> Vec<(Vec<u64>, Vec<String>)> {
        self.pools
            .iter()
            .map(|p| {
                let p = p.borrow();
                (p.words.clone(), p.strings.clone())
            })
            .collect()
    }
}
// Compiled logic continues to use typed, fixed slots. The resource loader
// validates every bank once and owns its storage for the UI's lifetime.
fn emit_runtime(result: &mut GeneratedUnits, mounted_interface: Option<u64>) {
    let layout = result.pools.iter().map(|cell| {
        let values = cell.borrow();
        let (words, strings) = (values.words.len(), values.strings.len());
        quote!((#words,#strings))
    });
    // The launcher already registers all panel factories. Keep the matching
    // archive interface and bank sizes there too. A new resource key or
    // private literal need not invalidate every crate using the shared API.
    let shape = if let Some(interface) = mounted_interface {
        let common = &result.common;
        result.registration.extend(quote! {
            ::#common::__xr_register_resources(#interface, &[#(#layout),*])?;
        });
        result.shared.extend(quote! {
            type __XrBankLayout = &'static [(::core::primitive::usize,::core::primitive::usize)];
            type __XrRuntimeContract = (::core::primitive::u64,__XrBankLayout);
            static __XR_RUNTIME_CONTRACT: ::std::sync::OnceLock<__XrRuntimeContract> =
                ::std::sync::OnceLock::new();
            #[doc(hidden)]
            pub fn __xr_register_resources(
                interface: ::core::primitive::u64, layout: __XrBankLayout
            ) -> ::core::result::Result<(), &'static ::core::primitive::str> {
                __XR_RUNTIME_CONTRACT.set((interface,layout))
                    .map_err(|_| "AOT resource layout already installed")
            }
            fn __xr_runtime_contract()->::std::io::Result<&'static __XrRuntimeContract> {
                __XR_RUNTIME_CONTRACT.get().ok_or_else(||
                    ::std::io::Error::other("Install the AOT panels before opening XRack resources"))
            }
        });
        quote!(__xr_runtime_contract()?.1)
    } else {
        result.shared.extend(quote! {
            const __XR_VALUE_SHAPE:&[(::core::primitive::usize,::core::primitive::usize)]=&[#(#layout),*];
        });
        quote!(__XR_VALUE_SHAPE)
    };
    result.shared.extend(quote!{
        #[inline]
        fn __xr_values()->&'static ::xrack_assets::native::AotValues{
            static BANKS: ::std::sync::OnceLock<&'static ::xrack_assets::native::AotValues> = ::std::sync::OnceLock::new();
            BANKS.get_or_init(||match xrack_assets().and_then(|pack|pack.values(#shape)){
                Ok(values)=>values,
                Err(error)=>panic!("Missing or incompatible XRack value table: {}",error),
            })
        }
        #[doc(hidden)]
        #[inline]
        pub fn __xr_aot_word(bank:usize,slot:usize)->u64 { __xr_values()[bank].0[slot] }
        #[doc(hidden)]
        #[inline]
        pub fn __xr_aot_text(bank:usize,slot:usize)->&'static str { &__xr_values()[bank].1[slot] }
    });
}
