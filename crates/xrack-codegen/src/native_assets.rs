//! Only the logical resource interface is a compile input. All per-asset
//! parameters, including image dimensions, are resolved by the native pack.
use super::*;

#[doc(hidden)]
pub fn generate_with_external_assets(
    module: &Module,
    assets: &xrack_resources::ResolvedAssets,
    translations: Option<&EmbeddedTranslations>,
    entry_file: &str,
    name: &str,
    runfile: &str,
    interface: u64,
) -> Result<TokenStream, String> {
    let mut buffers = AssetWriter::default();
    if let Some(plan) = &assets.mesh_plan {
        buffers.external_meshes.extend(plan.keys().cloned());
    }
    buffers.runtime_pack = Some(lookups(
        name,
        runfile,
        Some(interface),
        translations.is_some(),
        false,
        false,
    ));
    generate_with_resources(
        module,
        &assets.images,
        &assets.fonts,
        &assets.paths,
        &assets.scene,
        translations,
        false,
        entry_file,
        &mut buffers,
        None,
    )
}

pub(super) fn lookups(
    name: &str,
    runfile: &str,
    interface: Option<u64>,
    localized: bool,
    modular: bool,
    runtime_values: bool,
) -> TokenStream {
    // Read registration before opening the OnceLock. A premature call must
    // not cache an error for the rest of the process.
    let (prepare, interface, shape) = match interface {
        Some(id) => (TokenStream::new(), quote!(#id), quote!(__XR_VALUE_SHAPE)),
        None => (
            quote!(let __xr_expected = __xr_runtime_contract()?;),
            quote!(__xr_expected.0),
            quote!(__xr_runtime_contract()?.1),
        ),
    };
    let validate = runtime_values.then(|| {
        quote!(.and_then(|pack| {
            pack.values(#shape)?;
            Ok(pack)
        }))
    });
    let shared = units::link_visibility(modular);
    let catalog = localized.then(|| {
        quote! {
            ::std::thread_local! {
                #shared static __XR_TRANSLATIONS: ::xrack_runtime::TranslationCatalog =
                    match xrack_assets().and_then(|pack|pack.translations()) {
                        Ok(catalog)=>catalog,
                        Err(error)=>{
                            ::std::eprintln!("XRack translations unavailable: {}",error);
                            ::xrack_runtime::TranslationCatalog::new("en",&[("en","")])
                        }
                    };
            }
        }
    });
    quote! {
        fn __xr_open_resources(
            open:impl ::core::ops::FnOnce()->::std::io::Result<::xrack_assets::native::Pack>
        )->::std::io::Result<&'static ::xrack_assets::native::Pack>{
            static PACK: ::std::sync::OnceLock<::core::result::Result<::xrack_assets::native::Pack,::std::string::String>> =
                ::std::sync::OnceLock::new();
            PACK.get_or_init(||open() #validate .map_err(|error|{
                ::std::eprintln!("XRack could not load {}: {}",#name,error);
                error.to_string()
            })).as_ref().map_err(|message|::std::io::Error::other(message.clone()))
        }
        /// Open the native resource index before creating the first component.
        /// Hosts may also call verify() here for a complete installation check.
        pub fn xrack_assets()->::std::io::Result<&'static ::xrack_assets::native::Pack>{
            #prepare
            __xr_open_resources(||::xrack_assets::native::Pack::locate(#name,#runfile,#interface))
        }
        /// Install an archive from a platform bundle before UI creation.
        /// Like xrack_assets, repeated calls use the first mounted installation.
        #[allow(dead_code)]
        pub fn xrack_assets_from(source: ::xrack_assets::native::Source)->::std::io::Result<&'static ::xrack_assets::native::Pack>{
            #prepare
            __xr_open_resources(||::xrack_assets::native::Pack::from_source(source,#interface))
        }
        ::std::thread_local! {
            #[allow(dead_code)]
            #shared static __XR_SCENE_PROJECTIONS: ::xrack_runtime::scene3d::SceneProjectionCache =
                const { ::xrack_runtime::scene3d::SceneProjectionCache::new() };
        }
        #[allow(dead_code)]
        #shared fn __xr_instance_table(key:&::core::primitive::str)->::xrack_runtime::InstanceTable3D{
            xrack_assets().ok().and_then(|p|p.instances(key)).unwrap_or_default()
        }
        #[allow(dead_code)]
        #shared fn __xr_particle_points(key:&::core::primitive::str)->::core::option::Option<::xrack_runtime::scene3d::ParticlePointCloud>{
            xrack_assets().ok()?.points(key)
        }
        #[allow(dead_code)]
        #shared fn __xr_scene_mesh(key:&::core::primitive::str)->::core::option::Option<::xrack_runtime::scene3d::MeshAsset>{
            xrack_assets().ok()?.mesh(key)
        }
        #[allow(dead_code)]
        #shared fn __xr_texture(key:&::core::primitive::str)->::core::option::Option<::xrack_runtime::scene3d::TextureAsset3D>{
            xrack_assets().ok()?.texture(key)
        }
        #[allow(dead_code)]
        #shared fn __xr_material_shader(key:&::core::primitive::str)->::core::option::Option<::std::sync::Arc<::core::primitive::str>>{
            xrack_assets().ok()?.shader(key)
        }
        #[allow(dead_code)]
        #shared fn __xr_environment(key:&::core::primitive::str)->::core::option::Option<::std::sync::Arc<::xrack_runtime::scene3d::EnvironmentProbe>>{
            xrack_assets().ok()?.environment(key)
        }
        #[allow(dead_code)]
        #shared fn __xr_sky_shader(key:&::core::primitive::str)->::core::option::Option<::std::sync::Arc<::xrack_runtime::scene3d::SkyShader>>{
            xrack_assets().ok()?.sky(key)
        }
        #[allow(dead_code)]
        #shared fn __xr_scene_effect(key:&::core::primitive::str)->&'static ::core::primitive::str{
            xrack_assets().ok().and_then(|p|p.effect(key)).unwrap_or_default()
        }
        #[allow(dead_code)]
        #shared static __XR_FONTS: ::std::sync::LazyLock<::xrack_runtime::EmbeddedFonts> =
          ::std::sync::LazyLock::new(||xrack_assets().map_or_else(|_|::xrack_runtime::EmbeddedFonts::new(&[]),|p|p.fonts()));
        #catalog
    }
}
