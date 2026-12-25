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
                let index = self.index;
                let mut pool = self.pool.borrow_mut();
                let slot = pool.strings.len();
                pool.strings.push(v);
                quote!(::std::string::String::from(__xr_aot_text(#index,#slot)))
            }
            _ => return crate::literal(spelling, kind),
        })
    }
}

pub(super) fn emit(result: &mut GeneratedUnits) {
    if result.pools.is_empty() {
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
