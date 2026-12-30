//! Embed scene assets, sharing mesh and texture buffers across components.

use super::*;

/// The resolver supplies the same prepared data to both output modes.
/// A packed build emits a single include_bytes! and constant subslices, so
/// rustc never has to lex escaped vertex buffers as Rust source.
#[derive(Default)]
pub(super) struct AssetWriter {
    pub(super) modular: bool,
    pub(super) runtime_pack: Option<TokenStream>,
    data: Option<Vec<u8>>,
    mesh_images: BTreeMap<usize, Ident>,
    pub(super) external_meshes: BTreeSet<String>,
}

impl AssetWriter {
    pub(super) fn packed() -> Self {
        Self {
            data: Some(Vec::new()),
            ..Self::default()
        }
    }

    pub(super) fn bytes(&mut self, bytes: &[u8]) -> TokenStream {
        if bytes.is_empty() {
            return quote!(b"");
        }
        let Some(data) = &mut self.data else {
            let literal = Literal::byte_string(bytes);
            return quote!(#literal);
        };
        let start = data.len();
        let len = bytes.len();
        data.extend_from_slice(bytes);
        quote!(const { __XR_ASSET_BYTES.split_at(#start).1.split_at(#len).0 })
    }

    pub(super) fn finish(self, name: &str, rust: TokenStream) -> (TokenStream, Vec<u8>) {
        let data = self.data.unwrap_or_default();
        let len = data.len();
        let rust = if len == 0 {
            rust
        } else {
            quote! {
                static __XR_ASSET_BYTES: &[::core::primitive::u8; #len] = ::core::include_bytes!(#name);
                #rust
            }
        };
        (rust, data)
    }
}

pub(super) fn embed_particle_points(
    assets: &xrack_resources::SceneAssets,
    buffers: &mut AssetWriter,
) -> TokenStream {
    let shared = units::link_visibility(buffers.modular);
    let mut declarations = TokenStream::new();
    let mut embedded = BTreeMap::<Vec<u8>, Ident>::new();
    let keys: Vec<_> = assets.point_clouds.iter().enumerate().map(|(index, (key, shape))| {
        let bytes: Vec<_> = shape.points().iter().flatten().copied().flat_map(f32::to_le_bytes).collect();
        let symbol = match embedded.entry(bytes) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let symbol = format_ident!("__XR_PARTICLE_POINTS_{index}");
                let bytes = buffers.bytes(entry.key());
                declarations.extend(quote! {
                    static #symbol: ::std::sync::LazyLock<::core::option::Option<::xrack_runtime::scene3d::ParticlePointCloud>> =
                        ::std::sync::LazyLock::new(|| ::xrack_runtime::scene3d::ParticlePointCloud::from_packed(#bytes));
                });
                entry.insert(symbol)
            }
        };
        let symbol = &*symbol;
        quote!(#key => (*#symbol).clone(),)
    }).collect();
    quote! {
        #declarations
        #shared fn __xr_particle_points(key: &::core::primitive::str) -> ::core::option::Option<::xrack_runtime::scene3d::ParticlePointCloud> {
            match key { #(#keys)* _ => ::core::option::Option::None }
        }
    }
}

pub(super) fn embed_scene_textures(
    assets: &xrack_resources::SceneAssets,
    buffers: &mut AssetWriter,
) -> Result<TokenStream, String> {
    let shared = units::link_visibility(buffers.modular);
    use xrack_runtime::scene3d::TextureAsset3D;

    let mut declarations = TokenStream::new();
    let mut entries = TokenStream::new();
    let mut known = BTreeMap::<usize, Ident>::new();
    for (key, texture) in &assets.textures {
        let identity = match texture {
            TextureAsset3D::Image(texture) => ::std::sync::Arc::as_ptr(texture) as usize,
            TextureAsset3D::Cubemap(texture) => ::std::sync::Arc::as_ptr(texture) as usize,
        };
        let index = known.len();
        let name = match known.entry(identity) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.get().clone(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let name = format_ident!("__XR_TEXTURE_{index}");
                let asset = match texture {
                    TextureAsset3D::Image(texture) => {
                        let packed = buffers.bytes(&xrack_resources::pack_mesh_image(texture)?);
                        let [width, height] = texture.size();
                        quote! {
                            ::xrack_runtime::scene3d::MeshImage::from_packed([#width, #height], #packed)
                                .map(|image| ::xrack_runtime::scene3d::TextureAsset3D::Image(::std::sync::Arc::new(image)))
                        }
                    }
                    TextureAsset3D::Cubemap(texture) => {
                        let packed = buffers.bytes(&xrack_resources::pack_cubemap(texture)?);
                        let side = texture.side();
                        let levels = texture.levels();
                        quote! {
                            ::xrack_runtime::scene3d::CubeTexture3D::from_packed(#side, #levels, #packed)
                                .map(|texture| ::xrack_runtime::scene3d::TextureAsset3D::Cubemap(::std::sync::Arc::new(texture)))
                        }
                    }
                };
                declarations.extend(quote! {
                    static #name: ::std::sync::LazyLock<::core::option::Option<::xrack_runtime::scene3d::TextureAsset3D>> =
                        ::std::sync::LazyLock::new(|| #asset);
                });
                entry.insert(name).clone()
            }
        };
        entries.extend(quote!(#key => (*#name).clone(),));
    }
    Ok(quote! {
        #declarations
        #shared fn __xr_texture(key: &::core::primitive::str) -> ::core::option::Option<::xrack_runtime::scene3d::TextureAsset3D> {
            match key {
                #entries
                _ => ::core::option::Option::None,
            }
        }
    })
}

pub(super) fn embed_environments(
    assets: &xrack_resources::SceneAssets,
    buffers: &mut AssetWriter,
) -> Result<TokenStream, String> {
    let shared = units::link_visibility(buffers.modular);
    let mut declarations = TokenStream::new();
    let mut entries = TokenStream::new();
    let mut known = BTreeMap::<usize, Ident>::new();
    for (key, probe) in &assets.environments {
        let identity = ::std::sync::Arc::as_ptr(probe) as usize;
        let next = known.len();
        let name = match known.entry(identity) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.get().clone(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let name = format_ident!("__XR_ENVIRONMENT_{next}");
                let packed = buffers.bytes(&xrack_resources::pack_environment(probe)?);
                let diffuse = probe.diffuse().iter().map(|[r, g, b]| quote!([#r, #g, #b]));
                let upper_diffuse = probe
                    .upper_diffuse()
                    .iter()
                    .map(|[r, g, b]| quote!([#r, #g, #b]));
                declarations.extend(quote! {
                    static #name: ::std::sync::LazyLock<::core::option::Option<::std::sync::Arc<::xrack_runtime::scene3d::EnvironmentProbe>>> =
                        ::std::sync::LazyLock::new(|| ::xrack_runtime::scene3d::EnvironmentProbe::from_packed(
                            [#(#diffuse),*], [#(#upper_diffuse),*], #packed
                        ).map(::std::sync::Arc::new));
                });
                entry.insert(name).clone()
            }
        };
        entries.extend(quote!(#key => (*#name).clone(),));
    }
    Ok(quote! {
        #declarations
        #shared fn __xr_environment(key: &::core::primitive::str) -> ::core::option::Option<::std::sync::Arc<::xrack_runtime::scene3d::EnvironmentProbe>> {
            match key {
                #entries
                _ => ::core::option::Option::None,
            }
        }
    })
}

pub(super) fn embed_scene_meshes(
    assets: &BTreeMap<String, xrack_runtime::scene3d::MeshAsset>,
    buffers: &mut AssetWriter,
) -> Result<TokenStream, String> {
    let shared = units::link_visibility(buffers.modular);
    let lookup = if buffers.external_meshes.is_empty() {
        mesh_lookup(assets, buffers, buffers.modular)?
    } else {
        quote!(
            use ::xrack_mesh_library::__xr_scene_mesh;
        )
    };
    Ok(quote! {
        ::std::thread_local! {
            #[allow(dead_code)]
            #shared static __XR_SCENE_PROJECTIONS: ::xrack_runtime::scene3d::SceneProjectionCache =
                const { ::xrack_runtime::scene3d::SceneProjectionCache::new() };
        }
        #lookup
    })
}

/// Emit a standalone, lazily decoded mesh library with no component dependency.
#[doc(hidden)]
pub fn generate_mesh_library(
    assets: &BTreeMap<String, xrack_runtime::scene3d::MeshAsset>,
    pack_name: &str,
) -> Result<(TokenStream, Vec<u8>), String> {
    let mut buffers = AssetWriter::packed();
    let rust = mesh_lookup(assets, &mut buffers, true)?;
    Ok(buffers.finish(pack_name, rust))
}

fn mesh_lookup(
    assets: &BTreeMap<String, xrack_runtime::scene3d::MeshAsset>,
    buffers: &mut AssetWriter,
    export: bool,
) -> Result<TokenStream, String> {
    let visibility = export.then(|| quote!(pub));
    let mut meshes = MeshEmitter::default();
    let mut entries = TokenStream::new();
    for (key, asset) in assets {
        let value = meshes.asset(asset, buffers)?;
        entries.extend(quote!(#key => #value,));
    }
    // One fallible loop per track type avoids a drop ladder with hundreds
    // of branches in each LazyLock initializer. Keep the loop out of line
    // so LLVM cannot specialize it for every individual clip.
    let decoders = (!meshes.rigs.is_empty()).then(|| quote! {
        #[allow(dead_code)]
        #[inline(never)]
        fn __xr_decode_clip(
            index: ::core::primitive::usize,
            name: ::core::option::Option<::std::string::String>,
            data: &[::core::primitive::u8],
            transforms: &[(::core::primitive::usize, ::xrack_runtime::scene3d::MeshAnimationProperty,
                ::xrack_runtime::scene3d::MeshInterpolation, [::core::primitive::usize; 3])],
            morphs: &[(::core::primitive::usize, ::core::primitive::usize,
                ::xrack_runtime::scene3d::MeshInterpolation, [::core::primitive::usize; 3])],
        ) -> ::core::option::Option<::xrack_runtime::scene3d::MeshAnimationClip> {
            let mut tracks = ::std::vec::Vec::with_capacity(transforms.len());
            for &(node, property, interpolation, [a, b, c]) in transforms {
                tracks.push(::xrack_runtime::scene3d::MeshAnimationTrack::from_packed(
                    node, property, interpolation, data.get(a..b)?, data.get(b..c)?
                )?);
            }
            let mut morph_tracks = ::std::vec::Vec::with_capacity(morphs.len());
            for &(node, width, interpolation, [a, b, c]) in morphs {
                morph_tracks.push(::xrack_runtime::scene3d::MorphAnimationTrack::from_packed(
                    node, width, interpolation, data.get(a..b)?, data.get(b..c)?
                )?);
            }
            ::core::option::Option::Some(::xrack_runtime::scene3d::MeshAnimationClip {
                index, name, tracks, morph_tracks
            })
        }
    });
    let declarations = meshes.declarations;
    Ok(quote! {
        #[allow(dead_code)]
        #visibility fn __xr_scene_mesh(key: &::core::primitive::str) -> ::core::option::Option<::xrack_runtime::scene3d::MeshAsset> {
            #decoders
            #declarations
            match key {
                #entries
                _ => ::core::option::Option::None,
            }
        }
    })
}

struct PackedVertexStreams {
    vertices: Ident,
    tangents: Ident,
    first_mesh: Ident,
}

#[derive(Default)]
struct MeshEmitter {
    geometry: BTreeMap<usize, Ident>,
    vertex_bytes: BTreeMap<usize, PackedVertexStreams>,
    rigs: BTreeMap<usize, Ident>,
    lods: BTreeMap<usize, Ident>,
    variants: BTreeMap<usize, Ident>,
    declarations: TokenStream,
}

impl MeshEmitter {
    fn mesh(
        &mut self,
        mesh: &xrack_runtime::scene3d::Mesh3D,
        buffers: &mut AssetWriter,
    ) -> Result<Ident, String> {
        embed_mesh_geometry(
            mesh,
            &mut self.geometry,
            &mut self.vertex_bytes,
            buffers,
            &mut self.declarations,
        )
    }

    fn asset(
        &mut self,
        asset: &xrack_runtime::scene3d::MeshAsset,
        buffers: &mut AssetWriter,
    ) -> Result<TokenStream, String> {
        use xrack_runtime::scene3d::MeshAsset;
        Ok(match asset {
            MeshAsset::Static(mesh) => {
                let name = self.mesh(mesh, buffers)?;
                quote!((#name).as_ref().cloned().map(::xrack_runtime::scene3d::MeshAsset::Static))
            }
            MeshAsset::Animated(rig) => {
                let identity = ::std::sync::Arc::as_ptr(rig) as usize;
                let name = if let Some(name) = self.rigs.get(&identity) {
                    name.clone()
                } else {
                    let name = format_ident!("PACKED_RIG_{}", self.rigs.len());
                    let meshes = rig
                        .meshes()
                        .iter()
                        .map(|mesh| self.mesh(mesh, buffers))
                        .collect::<Result<Vec<_>, _>>()?;
                    let catalog = rig.node_catalog().map(|catalog| {
                        let catalog = embed_mesh_catalog(catalog, buffers, &mut self.declarations)?;
                        Ok::<_, String>(quote!(.and_then(|rig| (#catalog).map(|catalog| rig.with_node_catalog(catalog)))))
                    }).transpose()?;
                    let nodes = rig
                        .nodes()
                        .iter()
                        .map(|value| embed_animation_node(value, buffers))
                        .collect::<Vec<_>>();
                    let clips = rig
                        .clips()
                        .iter()
                        .map(|value| embed_animation_clip(value, buffers))
                        .collect::<Vec<_>>();
                    let skins = rig.skins().iter().map(embed_mesh_skin);
                    let lights = rig.lights().iter().map(embed_mesh_light);
                    let cameras = rig.cameras().iter().map(embed_mesh_camera);
                    self.declarations.extend(quote! {
                        static #name: ::std::sync::LazyLock<::core::option::Option<::xrack_runtime::scene3d::MeshAsset>> =
                            ::std::sync::LazyLock::new(|| {
                                ::xrack_runtime::scene3d::AnimatedMesh::new(
                                    ::std::vec![#((#meshes).as_ref()?.clone()),*],
                                    ::std::vec![#(#nodes),*],
                                    ::std::vec![#(#clips),*],
                                    ::std::vec![#(#skins),*],
                                    ::std::vec![#(#lights),*],
                                    ::std::vec![#(#cameras),*],
                                ).ok()#catalog.map(|rig| ::xrack_runtime::scene3d::MeshAsset::Animated(::std::sync::Arc::new(rig)))
                            });
                    });
                    self.rigs.insert(identity, name.clone());
                    name
                };
                quote!((*#name).clone())
            }
            MeshAsset::Variants(variants) => {
                let identity = ::std::sync::Arc::as_ptr(variants) as usize;
                let name = if let Some(name) = self.variants.get(&identity) {
                    name.clone()
                } else {
                    let name = format_ident!("PACKED_VARIANTS_{}", self.variants.len());
                    let primary = self.asset(variants.primary(), buffers)?;
                    let alternatives = variants
                        .alternatives()
                        .iter()
                        .map(|(label, alternative)| {
                            let selected = match alternative {
                                Some(MeshAsset::Animated(rig))
                                    if matches!(variants.primary(), MeshAsset::Animated(_)) =>
                                {
                                    let meshes = rig
                                        .meshes()
                                        .iter()
                                        .map(|mesh| self.mesh(mesh, buffers))
                                        .collect::<Result<Vec<_>, _>>()?;
                                    quote!({
                                        let ::xrack_runtime::scene3d::MeshAsset::Animated(rig) =
                                            &primary
                                        else {
                                            return None;
                                        };
                                        Some(::xrack_runtime::scene3d::MeshAsset::Animated(
                                            ::std::sync::Arc::new(rig.with_meshes(
                                                ::std::vec![#((#meshes).as_ref()?.clone()),*],
                                            )),
                                        ))
                                    })
                                }
                                Some(asset) => {
                                    let alternative = self.asset(asset, buffers)?;
                                    quote!(Some((#alternative)?))
                                }
                                None => quote!(None),
                            };
                            Ok::<_, String>(
                                quote!((::std::string::String::from(#label), #selected)),
                            )
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    self.declarations.extend(quote! {
                        static #name: ::std::sync::LazyLock<::core::option::Option<::xrack_runtime::scene3d::MeshAsset>> =
                            ::std::sync::LazyLock::new(|| {
                                let primary = (#primary)?;
                                let alternatives = ::std::vec![#(#alternatives),*];
                                Some(primary.with_material_variants(alternatives))
                            });
                    });
                    self.variants.insert(identity, name.clone());
                    name
                };
                quote!((*#name).clone())
            }
            MeshAsset::Lods(lods) => {
                let identity = ::std::sync::Arc::as_ptr(lods) as usize;
                let name = if let Some(name) = self.lods.get(&identity) {
                    name.clone()
                } else {
                    let name = format_ident!("PACKED_LODS_{}", self.lods.len());
                    let primary = self.asset(lods.primary(), buffers)?;
                    let levels = lods
                        .levels()
                        .iter()
                        .map(|level| {
                            let size = level.max_size;
                            let meshes = level
                                .meshes
                                .iter()
                                .map(|mesh| self.mesh(mesh, buffers))
                                .collect::<Result<Vec<_>, _>>()?;
                            Ok::<_, String>(
                                quote!((#size, ::std::vec![#((#meshes).as_ref()?.clone()),*])),
                            )
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    self.declarations.extend(quote! {
                        static #name: ::std::sync::LazyLock<::core::option::Option<::xrack_runtime::scene3d::MeshAsset>> =
                            ::std::sync::LazyLock::new(|| {
                                Some((#primary)?.with_lods(::std::vec![#(#levels),*]))
                            });
                    });
                    self.lods.insert(identity, name.clone());
                    name
                };
                quote!((*#name).clone())
            }
        })
    }
}

fn embed_mesh_geometry(
    mesh: &xrack_runtime::scene3d::Mesh3D,
    known: &mut BTreeMap<usize, Ident>,
    vertex_bytes: &mut BTreeMap<usize, PackedVertexStreams>,
    buffers: &mut AssetWriter,
    declarations: &mut TokenStream,
) -> Result<Ident, String> {
    use xrack_runtime::scene3d::MeshAlphaMode;
    let (identity, streams) = match mesh {
        xrack_runtime::scene3d::Mesh3D::Imported(data) => (
            ::std::sync::Arc::as_ptr(data) as usize,
            ::std::sync::Arc::as_ptr(data.vertex_streams()) as usize,
        ),
        _ => (
            mesh.vertices().as_ptr() as usize,
            mesh.vertices().as_ptr() as usize,
        ),
    };
    let next = known.len();
    let entry = match known.entry(identity) {
        std::collections::btree_map::Entry::Occupied(entry) => return Ok(entry.get().clone()),
        std::collections::btree_map::Entry::Vacant(entry) => entry,
    };
    let name = format_ident!("PACKED_MESH_{next}");
    let stream_index = vertex_bytes.len();
    let streams = vertex_bytes.entry(streams).or_insert_with(|| {
        let bytes: Vec<u8> = mesh
            .vertices()
            .iter()
            .flat_map(|vertex| {
                vertex
                    .position
                    .into_iter()
                    .chain(vertex.normal)
                    .chain(vertex.uv)
                    .chain(vertex.color)
                    .chain(vertex.uv1)
            })
            .flat_map(f32::to_le_bytes)
            .collect();
        let bytes = buffers.bytes(&bytes);
        let tangents: Vec<_> = mesh
            .tangents()
            .iter()
            .flatten()
            .copied()
            .flat_map(i16::to_le_bytes)
            .collect();
        let tangents = buffers.bytes(&tangents);
        let vertices_name = format_ident!("PACKED_VERTICES_{stream_index}");
        let tangents_name = format_ident!("PACKED_TANGENTS_{stream_index}");
        declarations.extend(quote! {
            static #vertices_name: &[u8] = #bytes;
            static #tangents_name: &[u8] = #tangents;
        });
        PackedVertexStreams {
            vertices: vertices_name,
            tangents: tangents_name,
            first_mesh: name.clone(),
        }
    });
    let parts = mesh.parts().iter().map(|part| {
        let start = part.vertices.start;
        let end = part.vertices.end;
        let material = part.material;
        let volume_inverse = if let Some(matrix) = part.volume_inverse {
            let rows = matrix.map(|[a, b, c]| quote!([#a, #b, #c]));
            quote!(::core::option::Option::Some([#(#rows),*]))
        } else {
            quote!(::core::option::Option::None)
        };
        let topology = match part.topology {
            xrack_runtime::scene3d::MeshTopology::Triangles => quote!(Triangles),
            xrack_runtime::scene3d::MeshTopology::Lines => quote!(Lines),
            xrack_runtime::scene3d::MeshTopology::Points => quote!(Points),
        };
        let lighting = match part.lighting {
            xrack_runtime::scene3d::MeshLighting::Material => quote!(Material),
            xrack_runtime::scene3d::MeshLighting::VertexNormal => quote!(VertexNormal),
            xrack_runtime::scene3d::MeshLighting::BaseAndEmission => quote!(BaseAndEmission),
        };
        quote!(::xrack_runtime::scene3d::MeshPart {
            lighting: ::xrack_runtime::scene3d::MeshLighting::#lighting,
            topology: ::xrack_runtime::scene3d::MeshTopology::#topology,
            vertices: #start..#end,
            material: #material,
            volume_inverse: #volume_inverse,
        })
    });
    let materials = mesh
        .materials()
        .iter()
        .map(|material| {
            let [r, g, b, a] = material.base_color;
            let alpha_mode = match material.alpha_mode {
                MeshAlphaMode::Default => {
                    quote!(::xrack_runtime::scene3d::MeshAlphaMode::Default)
                }
                MeshAlphaMode::Opaque => {
                    quote!(::xrack_runtime::scene3d::MeshAlphaMode::Opaque)
                }
                MeshAlphaMode::Mask(cutoff) => {
                    quote!(::xrack_runtime::scene3d::MeshAlphaMode::Mask(#cutoff))
                }
                MeshAlphaMode::Blend => {
                    quote!(::xrack_runtime::scene3d::MeshAlphaMode::Blend)
                }
                MeshAlphaMode::InstanceBlend { cutoff, builtin, source_alpha } => {
                    let cutoff = cutoff.map_or_else(
                        || quote!(::core::option::Option::None),
                        |cutoff| quote!(::core::option::Option::Some(#cutoff)),
                    );
                    quote!(::xrack_runtime::scene3d::MeshAlphaMode::InstanceBlend {
                        cutoff: #cutoff, builtin: #builtin, source_alpha: #source_alpha,
                    })
                }
            };
            let base_texture =
                embed_optional_mesh_texture(&material.base_texture, buffers, declarations)?;
            let opacity_texture =
                embed_optional_mesh_texture(&material.opacity_texture, buffers, declarations)?;
            let pbr = if let Some(pbr) = &material.pbr {
                let [mr, emissive_texture, occlusion] = [
                    &pbr.surface_texture,
                    &pbr.emissive_texture,
                    &pbr.occlusion_texture,
                ]
                .map(|texture| embed_optional_mesh_texture(texture, buffers, declarations));
                let (mr, emissive_texture, occlusion) = (mr?, emissive_texture?, occlusion?);
                let separate_surface_maps = if let Some(maps) = pbr.separate_surface_maps.as_deref() {
                    let metalness = embed_optional_mesh_texture(&maps.metalness, buffers, declarations)?;
                    let roughness = embed_optional_mesh_texture(&maps.roughness, buffers, declarations)?;
                    quote!(::core::option::Option::Some(::std::boxed::Box::new(
                        ::xrack_runtime::scene3d::MeshSurfaceMaps {
                            metalness: #metalness,
                            roughness: #roughness,
                        }
                    )))
                } else {
                    quote!(::core::option::Option::None)
                };
                let sheen = if let Some(sheen) = pbr.sheen.as_deref() {
                    let [r, g, b] = sheen.color;
                    let roughness = sheen.roughness;
                    let color_texture = embed_optional_mesh_texture(&sheen.color_texture, buffers, declarations)?;
                    let roughness_texture = embed_optional_mesh_texture(&sheen.roughness_texture, buffers, declarations)?;
                    quote!(::core::option::Option::Some(::std::boxed::Box::new(
                        ::xrack_runtime::scene3d::MeshSheen {
                            color: [#r, #g, #b], roughness: #roughness,
                            color_texture: #color_texture, roughness_texture: #roughness_texture,
                        }
                    )))
                } else {
                    quote!(::core::option::Option::None)
                };
                let diffuse_transmission = if let Some(term) = pbr.diffuse_transmission.as_deref() {
                    let factor = term.factor;
                    let [r, g, b] = term.color;
                    let factor_texture = embed_optional_mesh_texture(&term.factor_texture, buffers, declarations)?;
                    let color_texture = embed_optional_mesh_texture(&term.color_texture, buffers, declarations)?;
                    quote!(::core::option::Option::Some(::std::boxed::Box::new(
                        ::xrack_runtime::scene3d::MeshDiffuseTransmission {
                            factor: #factor, color: [#r, #g, #b],
                            factor_texture: #factor_texture, color_texture: #color_texture,
                        }
                    )))
                } else {
                    quote!(::core::option::Option::None)
                };
                let iridescence = if let Some(film) = pbr.iridescence.as_deref() {
                    let strength = film.factor;
                    let ior = film.ior;
                    let [min, max] = film.thickness_nm;
                    let strength_map = embed_optional_mesh_texture(&film.factor_texture, buffers, declarations)?;
                    let thickness_map = embed_optional_mesh_texture(&film.thickness_texture, buffers, declarations)?;
                    quote!(::core::option::Option::Some(::std::boxed::Box::new(
                        ::xrack_runtime::scene3d::MeshIridescence {
                            factor: #strength, ior: #ior, thickness_nm: [#min, #max],
                            factor_texture: #strength_map, thickness_texture: #thickness_map,
                        }
                    )))
                } else {
                    quote!(::core::option::Option::None)
                };
                let height_map = if let Some(map) = pbr.height_map.as_deref() {
                    let texture = embed_mesh_texture(&map.texture, buffers, declarations)?;
                    let amount = map.amount;
                    let [min, max] = map.samples;
                    quote!(::core::option::Option::Some(::std::boxed::Box::new(
                        ::xrack_runtime::scene3d::MeshHeightMap {
                            texture: #texture, amount: #amount, samples: [#min, #max],
                        }
                    )))
                } else {
                    quote!(::core::option::Option::None)
                };
                let specular_reflection = if let Some(reflection) = pbr.specular_reflection.as_deref() {
                    let image = embed_optional_mesh_texture(&reflection.image, buffers, declarations)?;
                    quote!(::core::option::Option::Some(::std::boxed::Box::new(
                        ::xrack_runtime::scene3d::MeshSpecularReflection {
                            image: #image,
                            item: ::core::option::Option::None,
                        }
                    )))
                } else {
                    quote!(::core::option::Option::None)
                };
                let anisotropy = if let Some(term) = pbr.anisotropy.as_deref() {
                    let strength = term.strength;
                    let rotation = term.rotation;
                    let texture = embed_optional_mesh_texture(&term.texture, buffers, declarations)?;
                    quote!(::core::option::Option::Some(::std::boxed::Box::new(
                        ::xrack_runtime::scene3d::MeshAnisotropy {
                            strength: #strength, rotation: #rotation, texture: #texture,
                        }
                    )))
                } else {
                    quote!(::core::option::Option::None)
                };
                let metallic = pbr.metallic;
                let fresnel = embed_fresnel(pbr.fresnel);
                let roughness = pbr.roughness;
                let [r, g, b] = pbr.emissive;
                let occlusion_strength = pbr.occlusion_strength;
                let normal_map = embed_mesh_normal(pbr.normal_map.as_ref(), buffers, declarations)?;
                let clearcoat = if let Some(coat) = &pbr.clearcoat {
                    let amount = coat.amount;
                    let fresnel = embed_fresnel(coat.fresnel);
                    let roughness = coat.roughness;
                    let amount_texture =
                        embed_optional_mesh_texture(&coat.amount_texture, buffers, declarations)?;
                    let roughness_texture =
                        embed_optional_mesh_texture(&coat.roughness_texture, buffers, declarations)?;
                    let normal_map =
                        embed_mesh_normal(coat.normal_map.as_ref(), buffers, declarations)?;
                    quote!(::core::option::Option::Some(::xrack_runtime::scene3d::MeshClearcoat {
                        fresnel: #fresnel,
                        amount: #amount,
                        roughness: #roughness,
                        amount_texture: #amount_texture,
                        roughness_texture: #roughness_texture,
                        normal_map: #normal_map,
                    }))
                } else {
                    quote!(::core::option::Option::None)
                };
                let dielectric = if let Some(material) = pbr.dielectric.as_deref() {
                    let ior = material.ior;
                    let specular = material.specular;
                    let tint = material.tint;
                    let [sr, sg, sb] = material.color;
                    let specular_texture = embed_optional_mesh_texture(
                        &material.specular_texture,
                        buffers,
                        declarations,
                    )?;
                    let color_texture =
                        embed_optional_mesh_texture(&material.color_texture, buffers, declarations)?;
                    quote!(::core::option::Option::Some(::std::boxed::Box::new(
                        ::xrack_runtime::scene3d::MeshDielectric {
                            ior: #ior, specular: #specular, tint: #tint, color: [#sr, #sg, #sb],
                            specular_texture: #specular_texture,
                            color_texture: #color_texture,
                        }
                    )))
                } else {
                    quote!(::core::option::Option::None)
                };
                let transmission = if let Some(material) = pbr.transmission.as_deref() {
                    let factor = material.factor;
                    let texture = embed_optional_mesh_texture(&material.texture, buffers, declarations)?;
                    let volume = if let Some(volume) = material.volume.as_deref() {
                        let thickness = volume.thickness;
                        let thickness_in_prepared_space = volume.thickness_in_prepared_space;
                        let dispersion = volume.dispersion;
                        let thickness_texture = embed_optional_mesh_texture(&volume.texture, buffers, declarations)?;
                        let [r,g,b] = volume.attenuation_color;
                        let distance = match volume.attenuation_distance {
                            Some(distance) => quote!(::core::option::Option::Some(#distance)),
                            None => quote!(::core::option::Option::None),
                        };
                        quote!(::core::option::Option::Some(::std::boxed::Box::new(
                            ::xrack_runtime::scene3d::MeshVolume {
                                thickness: #thickness, thickness_in_prepared_space: #thickness_in_prepared_space, dispersion: #dispersion, texture: #thickness_texture,
                                attenuation_distance: #distance, attenuation_color: [#r,#g,#b],
                            }
                        )))
                    } else {
                        quote!(::core::option::Option::None)
                    };
                    quote!(::core::option::Option::Some(::std::boxed::Box::new(
                        ::xrack_runtime::scene3d::MeshTransmission { factor: #factor, texture: #texture, volume: #volume }
                    )))
                } else {
                    quote!(::core::option::Option::None)
                };
                let scattering = if let Some(profile)=&pbr.scattering {
                    let [tx,ty,tz]=profile.hair_tangent;
                    let subsurface=profile.subsurface;
                    let radius_mm=profile.radius_mm;
                    let hair_strength=profile.hair_strength;
                    quote!(::core::option::Option::Some(::std::boxed::Box::new(
                        ::xrack_runtime::scene3d::MeshScattering {
                            subsurface:#subsurface, radius_mm:#radius_mm,
                            hair_strength:#hair_strength, hair_tangent:[#tx,#ty,#tz],
                        }
                    )))
                } else {
                    quote!(::core::option::Option::None)
                };
                let workflow = match pbr.workflow {
                    xrack_runtime::scene3d::MeshWorkflow::MetallicRoughness => quote!(MetallicRoughness),
                    xrack_runtime::scene3d::MeshWorkflow::SpecularGlossiness => quote!(SpecularGlossiness),
                };
                quote!(::core::option::Option::Some(::xrack_runtime::scene3d::MeshPbr {
                    workflow: ::xrack_runtime::scene3d::MeshWorkflow::#workflow,
                    scattering: #scattering,
                    fresnel: #fresnel,
                    anisotropy: #anisotropy,
                    metallic: #metallic, roughness: #roughness, emissive: [#r, #g, #b],
                    occlusion_strength: #occlusion_strength,
                    surface_texture: #mr,
                    separate_surface_maps: #separate_surface_maps,
                    height_map: #height_map,
                    iridescence: #iridescence,
                    sheen: #sheen,
                    diffuse_transmission: #diffuse_transmission,
                    specular_reflection: #specular_reflection,
                    light_probe: ::core::option::Option::None,
                    emissive_texture: #emissive_texture,
                    occlusion_texture: #occlusion,
                    normal_map: #normal_map,
                    clearcoat: #clearcoat,
                    dielectric: #dielectric,
                    transmission: #transmission,
                }))
            } else {
                quote!(::core::option::Option::None)
            };
            let blend_mode = match material.blend_mode {
                xrack_runtime::scene3d::MeshBlendMode::SourceOver => quote!(SourceOver),
                xrack_runtime::scene3d::MeshBlendMode::Screen => quote!(Screen),
                xrack_runtime::scene3d::MeshBlendMode::Multiply => quote!(Multiply),
            };
            let depth_draw_mode = match material.depth_draw_mode {
                xrack_runtime::scene3d::MeshDepthDraw::OpaqueOnly => quote!(OpaqueOnly),
                xrack_runtime::scene3d::MeshDepthDraw::Always => quote!(Always),
                xrack_runtime::scene3d::MeshDepthDraw::Never => quote!(Never),
                xrack_runtime::scene3d::MeshDepthDraw::OpaquePrepass => quote!(OpaquePrepass),
            };
            let cull_mode = match material.cull_mode {
                xrack_runtime::scene3d::MeshCullMode::Back => quote!(Back),
                xrack_runtime::scene3d::MeshCullMode::Front => quote!(Front),
                xrack_runtime::scene3d::MeshCullMode::None => quote!(None),
            };
            let channels = material.channels.authored_fields().map(|(name, value)| quote!((#name, #value)));
            let vertex_colors = material.vertex_colors;
            let vertex_masks = material.vertex_masks.authored_fields().map(|(name, value)| quote!((#name, #value)));
            let opacity = material.opacity;
            let invert_opacity_map_value = material.invert_opacity_map_value;
            let point_size = material.point_size;
            let line_width = material.line_width;
            Ok(quote!(::xrack_runtime::scene3d::MeshMaterial {
                point_size: #point_size,
                line_width: #line_width,
                opacity: #opacity,
                opacity_texture: #opacity_texture,
                invert_opacity_map_value: #invert_opacity_map_value,
                shader: ::core::option::Option::None,
                blend_mode: ::xrack_runtime::scene3d::MeshBlendMode::#blend_mode,
                depth_draw_mode: ::xrack_runtime::scene3d::MeshDepthDraw::#depth_draw_mode,
                cull_mode: ::xrack_runtime::scene3d::MeshCullMode::#cull_mode,
                channels: ::xrack_runtime::scene3d::MaterialChannels::from_fields([#(#channels),*]),
                vertex_colors: #vertex_colors,
                vertex_masks: ::xrack_runtime::scene3d::VertexColorMasks::from_fields([#(#vertex_masks),*]),
                base_color: [#r, #g, #b, #a],
                base_texture: #base_texture,
                base_item: ::core::option::Option::None,
                alpha_mode: #alpha_mode,
                pbr: #pbr,
            }))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let (bytes, tangents) = (&streams.vertices, &streams.tangents);
    let prepared = quote!(::xrack_runtime::scene3d::Mesh3D::from_packed(
        #bytes, #tangents, ::std::vec![#(#parts),*], ::std::vec![#(#materials),*],
    ));
    let prepared = if mesh.volume_bases().is_empty() {
        prepared
    } else {
        let mut bytes = Vec::with_capacity(44 * mesh.volume_bases().len());
        for basis in mesh.volume_bases() {
            bytes.extend((basis.vertices.start as u32).to_le_bytes());
            bytes.extend((basis.vertices.end as u32).to_le_bytes());
            bytes.extend(
                basis
                    .inverse
                    .into_iter()
                    .flatten()
                    .flat_map(f32::to_le_bytes),
            );
        }
        let bytes = buffers.bytes(&bytes);
        quote!((#prepared).and_then(|mesh| mesh.with_packed_volume_bases(#bytes)))
    };
    let prepared = if mesh.material_slots().is_empty() {
        prepared
    } else {
        let slots = mesh.material_slots().iter().map(|slot| {
            let index = slot.source_index.map_or_else(
                || quote!(::core::option::Option::None),
                |index| quote!(::core::option::Option::Some(#index)),
            );
            let name = slot.name.as_deref().map_or_else(
                || quote!(::core::option::Option::None),
                |name| quote!(::core::option::Option::Some(::std::string::String::from(#name))),
            );
            quote!(::xrack_runtime::scene3d::MeshMaterialSlot { source_index: #index, name: #name })
        });
        quote!((#prepared).and_then(|mesh| mesh.with_material_slots(::std::sync::Arc::from([#(#slots),*]))))
    };
    let prepared = if mesh.lightmap_uvs().is_empty() {
        prepared
    } else {
        let bytes = mesh
            .lightmap_uvs()
            .iter()
            .flatten()
            .copied()
            .flat_map(f32::to_le_bytes)
            .collect::<Vec<_>>();
        let bytes = buffers.bytes(&bytes);
        let min_size = mesh.lightmap_min_size();
        quote!((#prepared).and_then(|mesh| mesh.with_packed_lightmap_uv(#bytes, #min_size)))
    };
    let prepared = if let Some(heightfield) = mesh.heightfield() {
        let [width, height] = heightfield.dimensions();
        let samples = heightfield
            .samples()
            .iter()
            .copied()
            .flat_map(f32::to_le_bytes)
            .collect::<Vec<_>>();
        let samples = buffers.bytes(&samples);
        quote!((#prepared).and_then(|mesh| mesh.with_packed_heightfield([#width, #height], #samples)))
    } else {
        prepared
    };
    let prepared = if let Some(weights) = mesh.influences() {
        let packed: Vec<u8> = weights
            .iter()
            .copied()
            .flat_map(|weight| weight.packed())
            .collect();
        let packed = buffers.bytes(&packed);
        quote!((#prepared).and_then(|mesh| mesh.with_packed_skin(#packed)))
    } else {
        prepared
    };
    let prepared = if let Some(morph) = mesh.morph_geometry() {
        let count = morph.target_count();
        let names = morph.target_names().iter();
        let packed: Vec<u8> = morph.packed_words().flat_map(u32::to_le_bytes).collect();
        let packed = buffers.bytes(&packed);
        quote!((#prepared).and_then(|mesh| mesh.with_packed_morph(#count, &[#(#names),*], #packed)))
    } else {
        prepared
    };
    let prepared = if let Some(catalog) = mesh.node_catalog() {
        let catalog = embed_mesh_catalog(catalog, buffers, declarations)?;
        quote!((#prepared).and_then(|mesh| (#catalog).map(|catalog| mesh.with_node_catalog(catalog))))
    } else {
        prepared
    };
    let first = &streams.first_mesh;
    let prepared = if first == &name {
        prepared
    } else {
        quote!((#prepared).and_then(|mut mesh| {
            mesh.share_variant_streams((#first).as_ref()?);
            Some(mesh)
        }))
    };
    declarations.extend(quote! {
        static #name: ::std::sync::LazyLock<::core::option::Option<::xrack_runtime::scene3d::Mesh3D>> =
            ::std::sync::LazyLock::new(|| #prepared);
    });
    Ok(entry.insert(name).clone())
}

fn embed_mesh_catalog(
    catalog: &xrack_runtime::scene3d::MeshNodeCatalog,
    buffers: &mut AssetWriter,
    declarations: &mut TokenStream,
) -> Result<TokenStream, String> {
    let packed = buffers.bytes(&catalog.packed());
    let base = quote!(::xrack_runtime::scene3d::MeshNodeCatalog::from_packed(#packed));
    if catalog.textures().is_empty() {
        return Ok(base);
    }
    let entries = catalog
        .textures()
        .iter()
        .map(|entry| {
            let source_index = entry.source_index;
            let selector = &entry.selector;
            let texture = embed_mesh_texture(&entry.texture, buffers, declarations)?;
            Ok(quote!(::xrack_runtime::scene3d::MeshAssetTexture {
                source_index: #source_index,
                selector: ::std::string::String::from(#selector),
                texture: (#texture)?,
            }))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(quote!({
        let catalog = (#base)?;
        ::core::option::Option::Some(catalog.with_textures(::std::vec![#(#entries),*]))
    }))
}

fn embed_mesh_camera(camera: &xrack_runtime::scene3d::MeshCamera) -> TokenStream {
    use xrack_runtime::scene3d::MeshCameraProjection;
    let node = camera.node;
    let source_node = camera.source_node;
    let name = match &camera.name {
        Some(name) => quote!(::core::option::Option::Some(::std::string::String::from(#name))),
        None => quote!(::core::option::Option::None),
    };
    let optional_float = |value: Option<f32>| match value {
        Some(value) => quote!(::core::option::Option::Some(#value)),
        None => quote!(::core::option::Option::None),
    };
    let lens = match camera.lens {
        MeshCameraProjection::Perspective {
            yfov,
            aspect,
            near,
            far,
        } => {
            let aspect = optional_float(aspect);
            let far = optional_float(far);
            quote!(::xrack_runtime::scene3d::MeshCameraProjection::Perspective {
                yfov: #yfov, aspect: #aspect, near: #near, far: #far,
            })
        }
        MeshCameraProjection::Orthographic {
            xmag,
            ymag,
            near,
            far,
        } => quote!(::xrack_runtime::scene3d::MeshCameraProjection::Orthographic {
            xmag: #xmag, ymag: #ymag, near: #near, far: #far,
        }),
    };
    quote!(::xrack_runtime::scene3d::MeshCamera { node: #node, source_node: #source_node, name: #name, lens: #lens })
}

fn embed_mesh_light(mount: &xrack_runtime::scene3d::MeshLight) -> TokenStream {
    use xrack_runtime::scene3d::SceneLightSource;
    let node = mount.node;
    let [r, g, b] = mount.light.radiance;
    let [ambient_r, ambient_g, ambient_b] = mount.light.ambient;
    let coefficients = mount.light.falloff.coefficients().map(f64::from);
    let casts_shadow = mount.light.casts_shadow;
    let layers = mount.light.layers;
    let source = match mount.light.source {
        SceneLightSource::Directional {
            toward_light: [x, y, z],
        } => {
            quote!(::xrack_runtime::scene3d::SceneLightSource::Directional { toward_light: [#x,#y,#z] })
        }
        SceneLightSource::Point {
            position: [x, y, z],
            inverse_range_squared,
        } => quote!(::xrack_runtime::scene3d::SceneLightSource::Point {
            position: [#x,#y,#z], inverse_range_squared: #inverse_range_squared,
        }),
        SceneLightSource::Spot {
            position: [x, y, z],
            inverse_range_squared,
            toward_light: [dx, dy, dz],
            cone_scale,
            cone_offset,
            outer_cos,
        } => quote!(::xrack_runtime::scene3d::SceneLightSource::Spot {
            position: [#x,#y,#z], inverse_range_squared: #inverse_range_squared,
            toward_light: [#dx,#dy,#dz], cone_scale: #cone_scale,
            cone_offset: #cone_offset, outer_cos: #outer_cos,
        }),
    };
    quote!(::xrack_runtime::scene3d::MeshLight {
        node: #node,
        light: ::xrack_runtime::scene3d::SceneLight {
            source: #source, radiance: [#r, #g, #b],
            ambient: [#ambient_r, #ambient_g, #ambient_b],
            falloff: ::xrack_runtime::scene3d::LightFalloff::default().with_coefficients([
                #(::core::option::Option::Some(#coefficients)),*
            ]),
            casts_shadow: #casts_shadow, layers: #layers,
            shadow: ::core::default::Default::default(),
            shadow_projection: ::core::default::Default::default(),
            bake_mode: ::core::default::Default::default(),
            scope: ::core::default::Default::default(),
            node_rank: 0,
        },
    })
}

fn embed_animation_node(
    node: &xrack_runtime::scene3d::MeshAnimationNode,
    buffers: &mut AssetWriter,
) -> TokenStream {
    use xrack_runtime::scene3d::MeshNodeTransform;
    let optional = |index: Option<usize>| {
        index.map_or_else(
            || quote!(::core::option::Option::None),
            |index| quote!(::core::option::Option::Some(#index)),
        )
    };
    let source_node = node.source_node;
    let parent = optional(node.parent);
    let mesh = optional(node.mesh);
    let skin = optional(node.skin);
    let weights = node.morph_weights.iter();
    let transform = match &node.transform {
        MeshNodeTransform::Matrix(columns) => {
            let columns = columns.iter().map(|column| quote!([#(#column),*]));
            quote!(::xrack_runtime::scene3d::MeshNodeTransform::Matrix([#(#columns),*]))
        }
        MeshNodeTransform::Trs {
            translation,
            rotation,
            scale,
        } => {
            quote!(::xrack_runtime::scene3d::MeshNodeTransform::Trs {
                translation: [#(#translation),*], rotation: [#(#rotation),*], scale: [#(#scale),*]
            })
        }
    };
    let instances = node.instances.as_ref().map_or_else(
        || quote!(::core::option::Option::None),
        |instances| {
            let packed: Vec<_> = instances.packed_words().flat_map(f32::to_le_bytes).collect();
            let packed = buffers.bytes(&packed);
            let mut serialize = |values: &[[f32; 4]]| {
                let bytes: Vec<_> = values.iter().flatten().copied().flat_map(f32::to_le_bytes).collect();
                buffers.bytes(&bytes)
            };
            let colors = serialize(instances.colors());
            let data = serialize(instances.data());
            quote!(::core::option::Option::Some(::xrack_runtime::scene3d::MeshInstances::from_packed(#packed, #colors, #data)?))
        },
    );
    quote!(::xrack_runtime::scene3d::MeshAnimationNode {
        source_node: #source_node, parent: #parent, mesh: #mesh, skin: #skin, transform: #transform,
        morph_weights: ::std::sync::Arc::from([#(#weights),*]), instances: #instances
    })
}

fn embed_mesh_skin(skin: &xrack_runtime::scene3d::MeshSkin) -> TokenStream {
    let joints = skin.joints.iter().map(|joint| {
        let node = joint.node;
        let bind = joint
            .inverse_bind
            .iter()
            .map(|column| quote!([#(#column),*]));
        quote!(::xrack_runtime::scene3d::MeshSkinJoint { node: #node, inverse_bind: [#(#bind),*] })
    });
    quote!(::xrack_runtime::scene3d::MeshSkin {
        joints: ::std::vec![#(#joints),*]
    })
}

fn embed_animation_clip(
    clip: &xrack_runtime::scene3d::MeshAnimationClip,
    buffers: &mut AssetWriter,
) -> TokenStream {
    use xrack_runtime::scene3d::{MeshAnimationProperty, MeshInterpolation};
    let index = clip.index;
    let name = clip.name.as_deref().map_or_else(
        || quote!(::core::option::Option::None),
        |name| quote!(::core::option::Option::Some(#name.to_owned())),
    );
    let interpolation = |interpolation| match interpolation {
        MeshInterpolation::Step => quote!(::xrack_runtime::scene3d::MeshInterpolation::Step),
        MeshInterpolation::Linear => {
            quote!(::xrack_runtime::scene3d::MeshInterpolation::Linear)
        }
        MeshInterpolation::CubicSpline => {
            quote!(::xrack_runtime::scene3d::MeshInterpolation::CubicSpline)
        }
    };
    // Store one payload per clip. Only the three byte offsets are repeated
    // per channel, avoiding thousands of independent const slice evaluations.
    let mut data = Vec::new();
    let mut append = |times: &[f32], values: &[f32]| {
        let start = data.len();
        data.extend(times.iter().copied().flat_map(f32::to_le_bytes));
        let middle = data.len();
        data.extend(values.iter().copied().flat_map(f32::to_le_bytes));
        let end = data.len();
        quote!([#start, #middle, #end])
    };
    let tracks = clip
        .tracks
        .iter()
        .map(|track| {
            let node = track.node;
            let property = match track.property {
                MeshAnimationProperty::Translation => {
                    quote!(::xrack_runtime::scene3d::MeshAnimationProperty::Translation)
                }
                MeshAnimationProperty::Rotation => {
                    quote!(::xrack_runtime::scene3d::MeshAnimationProperty::Rotation)
                }
                MeshAnimationProperty::Scale => {
                    quote!(::xrack_runtime::scene3d::MeshAnimationProperty::Scale)
                }
            };
            let interpolation = interpolation(track.interpolation);
            let offsets = append(&track.times, track.values.as_flattened());
            quote!((#node, #property, #interpolation, #offsets))
        })
        .collect::<Vec<_>>();
    let morph_tracks = clip
        .morph_tracks
        .iter()
        .map(|track| {
            let node = track.node;
            let width = track.width;
            let interpolation = interpolation(track.interpolation);
            let offsets = append(&track.times, &track.values);
            quote!((#node, #width, #interpolation, #offsets))
        })
        .collect::<Vec<_>>();
    let data = buffers.bytes(&data);
    quote!(__xr_decode_clip(#index, #name, #data, &[#(#tracks),*], &[#(#morph_tracks),*])?)
}

fn embed_mesh_normal(
    normal: Option<&xrack_runtime::scene3d::MeshNormalMap>,
    buffers: &mut AssetWriter,
    declarations: &mut TokenStream,
) -> Result<TokenStream, String> {
    let Some(normal) = normal else {
        return Ok(quote!(::core::option::Option::None));
    };
    let texture = embed_mesh_texture(&normal.texture, buffers, declarations)?;
    let scale = normal.scale;
    Ok(
        quote!(::core::option::Option::Some(::xrack_runtime::scene3d::MeshNormalMap {
            texture: (#texture)?,
            scale: #scale,
        })),
    )
}

fn embed_optional_mesh_texture(
    texture: &Option<xrack_runtime::scene3d::MeshTexture>,
    buffers: &mut AssetWriter,
    declarations: &mut TokenStream,
) -> Result<TokenStream, String> {
    match texture {
        Some(texture) => embed_mesh_texture(texture, buffers, declarations),
        None => Ok(quote!(::core::option::Option::None)),
    }
}

fn embed_mesh_texture(
    texture: &xrack_runtime::scene3d::MeshTexture,
    buffers: &mut AssetWriter,
    declarations: &mut TokenStream,
) -> Result<TokenStream, String> {
    use xrack_runtime::scene3d::{TextureFilter, TextureWrap};
    let identity = ::std::sync::Arc::as_ptr(&texture.image) as usize;
    let name = if let Some(name) = buffers.mesh_images.get(&identity) {
        name.clone()
    } else {
        let name = format_ident!("PACKED_MESH_IMAGE_{}", buffers.mesh_images.len());
        let [width, height] = texture.image.size();
        let compressed = xrack_resources::pack_mesh_image(&texture.image)?;
        let bytes = buffers.bytes(&compressed);
        declarations.extend(quote! {
            static #name: ::std::sync::LazyLock<::core::option::Option<::std::sync::Arc<::xrack_runtime::scene3d::MeshImage>>> =
                ::std::sync::LazyLock::new(|| ::xrack_runtime::scene3d::MeshImage::from_packed([#width, #height], #bytes).map(::std::sync::Arc::new));
        });
        buffers.mesh_images.insert(identity, name.clone());
        name
    };
    let [u, v] = texture.sampling.wrap.map(|wrap| match wrap {
        TextureWrap::Clamp => quote!(::xrack_runtime::scene3d::TextureWrap::Clamp),
        TextureWrap::Repeat => quote!(::xrack_runtime::scene3d::TextureWrap::Repeat),
        TextureWrap::Mirror => quote!(::xrack_runtime::scene3d::TextureWrap::Mirror),
    });
    let filter = |filter| match filter {
        TextureFilter::Linear => quote!(::xrack_runtime::scene3d::TextureFilter::Linear),
        TextureFilter::Nearest => quote!(::xrack_runtime::scene3d::TextureFilter::Nearest),
    };
    let min = filter(texture.sampling.min_filter);
    let mag = filter(texture.sampling.mag_filter);
    let mip = match texture.sampling.mip_filter.map(filter) {
        Some(filter) => quote!(::core::option::Option::Some(#filter)),
        None => quote!(::core::option::Option::None),
    };
    let max_anisotropy = texture.sampling.max_anisotropy;
    let uv_slot = texture.uv_slot;
    let [[ux, uy, offset_u], [vx, vy, offset_v]] = texture.transform.rows;
    Ok(
        quote!(::core::option::Option::Some(::xrack_runtime::scene3d::MeshTexture {
            image: (*#name).clone()?,
            sampling: ::xrack_runtime::scene3d::TextureSampling {
                wrap: [#u, #v],
                min_filter: #min,
                mag_filter: #mag,
                mip_filter: #mip,
                max_anisotropy: #max_anisotropy,
            },
            uv_slot: #uv_slot,
            transform: ::xrack_runtime::scene3d::TextureTransform { rows: [[#ux, #uy, #offset_u], [#vx, #vy, #offset_v]] },
        })),
    )
}
