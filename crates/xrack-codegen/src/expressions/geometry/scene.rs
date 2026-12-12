//! Generate scene operations from typed geometry operands.

use crate::{
    Generator, GeometryFunction, OperationRef, TokenStream, Type, project_random_instances,
    project_scene_material_value, quote, scene_field, value_type,
};
impl<'a> Generator<'a> {
    pub(super) fn geometry_scene(
        &self,
        op: OperationRef<'a>,
        kind: GeometryFunction,
        args: &[TokenStream],
    ) -> Result<TokenStream, String> {
        use GeometryFunction::*;
        Ok(match (kind, args) {
            (SceneNode3D, [model, object, selector]) => {
                let scene = self.query_model(op, kind, model, false)?;
                if value_type(self.operand(op, 2)?)? == Type::Int {
                    quote!((#scene).scene_node_at(&(#object), #selector))
                } else {
                    quote!((#scene).scene_node(&(#object), &(#selector)))
                }
            }
            (GeometryStatus3D, [model, object]) => {
                quote!(::std::string::String::from((#model).geometry_status(&(#object))))
            }
            (GeometryError3D, [model, object]) => {
                quote!(::std::string::String::from((#model).geometry_error(&(#object))))
            }
            (Bounds3D, [model, layers @ ..]) => {
                let scene = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                quote!((#scene).bounds(#layers))
            }
            (VectorDot3D, [left, right]) => quote!((#left).dot(#right)),
            (VectorAngle3D, [left, right]) => quote!((#left).angle_between(#right)),
            (VectorCross3D, [left, right]) => quote!((#left).cross(#right)),
            (VectorNormalized3D, [vector]) => quote!((#vector).normalized()),
            (PlaneHit3D, [ray, point, normal]) => quote!((#ray).plane_hit(#point, #normal)),
            (SubtreeBounds3D, [model, target, layers @ ..]) => {
                let scene = self.query_model(op, kind, model, false)?;
                let layers = Self::optional_layers(layers);
                quote!((#scene).subtree_bounds(&(#target), #layers))
            }
            (Combine3D, [shared, local]) => quote!(
                __XR_SCENE_PROJECTIONS.with(|cache| cache.combine_scenes(&(#shared), &(#local)))
            ),
            (NodeReference3D, [model, row]) => quote!((#model).node_reference(#row)),
            (ResolveSurfaceAnchor3D, [model, anchor]) => {
                quote!(::xrack_runtime::scene3d::resolve_surface_anchor(&(#model), #anchor))
            }
            (ResolveNode3D, [model, reference]) => {
                quote!((#model).resolve_node(&(#reference)))
            }
            (Prepare3D | Fragment3D, [model]) => self.query_model(op, kind, model, false)?,
            (Mount3D, [fragment, key, position, options @ ..]) => {
                let active = options.first().cloned().unwrap_or_else(|| quote!(true));
                let orientation = options
                    .get(1)
                    .cloned()
                    .unwrap_or_else(|| quote!(::xrack_runtime::Quaternion3D::IDENTITY));
                let scale = options
                    .get(2)
                    .cloned()
                    .unwrap_or_else(|| quote!(::xrack_runtime::Vector3D::new(1.0, 1.0, 1.0)));
                quote!((#fragment).mount_fragment(&(#key), #position, #orientation, #scale, #active))
            }
            (Attach3D, [scene, parent, child, key, options @ ..]) => {
                let active = options.first().cloned().unwrap_or_else(|| quote!(true));
                quote!(__XR_SCENE_PROJECTIONS.with(|cache| cache.attach_scene(
                    &(#scene), &(#parent), &(#child), &(#key), #active,
                )))
            }
            (Repeat3D, [fragment, keys, placements]) => {
                quote!((#fragment).repeat_fragment(&(#keys).snapshot(), &(#placements)))
            }
            (RepeatRows3D, [fragment, model]) => {
                let ty = value_type(self.operand(op, 1)?)?;
                let fields = self.scene_record_fields(&ty);
                let field = |name, default| scene_field(fields, name, "row", default);
                let pose = Self::instance_pose(fields);
                let key = if fields.iter().any(|field| field.name == "key") {
                    quote!(::core::option::Option::Some(row.key.as_str()))
                } else {
                    quote!(::core::option::Option::None)
                };
                let active = field("active", quote!(true));
                quote! {
                    __XR_SCENE_PROJECTIONS.with(|cache| cache.repeat_fragment_rows(
                        &(#fragment), &(#model), |row| {
                            let defaults = ::xrack_runtime::scene3d::InstanceTableRow::default();
                            ::xrack_runtime::scene3d::FragmentPlacementRow {
                                key: #key,
                                active: #active,
                                pose: ::xrack_runtime::scene3d::InstanceTableRow {
                                    #pose
                                    ..defaults
                                },
                            }
                        }
                    ))
                }
            }
            (Prepare3D, [model, world]) => {
                let scene = self.query_model(op, kind, model, false)?;
                quote!((#scene).resolve_physics(&(#world)))
            }
            (SliceInstanceTable3D, [table, start, count]) => {
                quote!((#table).slice(#start, #count))
            }
            (TableInstance3D, [table, index]) => quote!((#table).instance(#index)),
            (RandomInstanceTable3D, [settings]) => {
                let Type::Record(name) = value_type(self.operand(op, 0)?)? else {
                    return Err("expected random instance settings".into());
                };
                let fields = self
                    .records
                    .get(name.as_ref())
                    .ok_or("missing random instance settings")?;
                let random = project_random_instances(settings.clone(), fields, self.records);
                quote!(::xrack_runtime::InstanceTable3D::from_random(#random))
            }

            _ => return Err("invalid geometry operands".into()),
        })
    }
    pub(super) fn geometry_meshes(
        &self,
        op: OperationRef<'a>,
        kind: GeometryFunction,
        args: &[TokenStream],
    ) -> Result<TokenStream, String> {
        use GeometryFunction::*;
        Ok(match (kind, args) {
            (MaterialMapNames3D, [material]) => quote!((#material).map_names()),
            (MaterialMap3D, [material, role]) => quote!((#material).map(&(#role))),
            (MaterialWithMap3D, [material, role, map]) => {
                quote!((#material).with_map(&(#role), &(#map)))
            }
            (MaterialWithoutMap3D, [material, role]) => {
                quote!((#material).without_map(&(#role)))
            }
            (CreateMaterial3D | MaterialWithProperties3D, [base @ .., properties]) => {
                let ty = value_type(self.operand(op, base.len())?)?;
                let style = project_scene_material_value(quote!(&(#properties)), &ty, self.records)
                    .ok_or("missing 3D material property record")?;
                match base {
                    [] => quote!(::xrack_runtime::MeshMaterial3D::from_style(#style)),
                    [material] => quote!((#material).with_style(#style)),
                    _ => return Err("invalid 3D material property arguments".into()),
                }
            }
            (MeshMaterial3D, [asset, slot, variant @ ..]) => {
                let variant = variant
                    .first()
                    .map_or_else(|| quote!(""), |value| quote!(&(#value)));
                if value_type(self.operand(op, 0)?)? == Type::String {
                    quote!({
                        let __key = #asset;
                        let __slot = &(#slot);
                        let __variant = #variant;
                        __xr_scene_mesh(&__key).map_or_else(
                            ::core::default::Default::default,
                            |asset| asset.material(__slot, __variant),
                        )
                    })
                } else {
                    quote!((#asset).material(&(#slot), #variant))
                }
            }
            (MeshAnimationNode3D, [asset, clip, time, selector]) => {
                if value_type(self.operand(op, 0)?)? == Type::String {
                    quote!({
                        let __key = #asset;
                        let __clip = #clip;
                        let __time = #time;
                        let __selector = #selector;
                        __xr_scene_mesh(&__key).map_or_else(
                            ::core::default::Default::default,
                            |asset| asset.animation_node(&__clip, __time, &__selector),
                        )
                    })
                } else {
                    quote!((#asset).animation_node(&(#clip), #time, &(#selector)))
                }
            }

            _ => return Err("invalid geometry operands".into()),
        })
    }
    pub(super) fn geometry_resources(
        &self,
        op: OperationRef<'a>,
        kind: GeometryFunction,
        args: &[TokenStream],
    ) -> Result<TokenStream, String> {
        use GeometryFunction::*;
        Ok(match (kind, args) {
            (kind, [asset, selector @ ..]) if kind.uses_mesh_asset() => {
                let static_key = value_type(self.operand(op, 0)?)? == Type::String;
                let optional = |fallback| {
                    selector
                        .first()
                        .map_or_else(|| quote!(#fallback), |value| quote!(&(#value)))
                };
                let (method, input) = match (kind, selector) {
                    (MeshNodeIndices3D, _) => (quote!(node_indices), Some(optional("all"))),
                    (MeshNode3D, [value]) => {
                        if value_type(self.operand(op, 1)?)? == Type::Int {
                            (quote!(node_at), Some(quote!(#value)))
                        } else {
                            (quote!(node), Some(quote!(&(#value))))
                        }
                    }
                    (MeshMaterialSlots3D, _) => {
                        (quote!(material_slot_selectors), Some(optional("")))
                    }
                    (MeshMaterialVariants3D, []) => (quote!(material_variant_selectors), None),
                    (MeshAnimationClips3D, []) => (quote!(animation_clip_selectors), None),
                    (MeshTextureSelectors3D, []) => (quote!(texture_selectors), None),
                    (MeshTexture3D, [selector]) => (quote!(texture), Some(quote!(&(#selector)))),
                    (MeshAnimationDuration3D, [clip]) => {
                        (quote!(animation_duration), Some(quote!(&(#clip))))
                    }
                    _ => return Err("invalid mesh asset query".into()),
                };
                if static_key {
                    let (binding, argument) = input.map_or_else(
                        || (TokenStream::new(), TokenStream::new()),
                        |input| (quote!(let __selector = #input;), quote!(__selector)),
                    );
                    quote!({
                        let __key = #asset;
                        #binding
                        __xr_scene_mesh(&__key).map_or_else(::core::default::Default::default, |asset| {
                            asset.#method(#argument)
                        })
                    })
                } else {
                    quote!((#asset).#method(#input))
                }
            }

            _ => return Err("invalid geometry operands".into()),
        })
    }
}
