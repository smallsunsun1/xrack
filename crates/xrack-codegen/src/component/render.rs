//! Scene construction, loader registration and button group dispatch.

use super::ComponentParts;
use crate::{
    Generator, ItemKind, OperationRef, TokenStream, button_group_members, element_key,
    mesh_loader_slot, quote, radio_group_ref,
};
impl<'a> Generator<'a> {
    pub(super) fn declare_render(
        &self,
        parts: &mut ComponentParts,
        root: OperationRef<'a>,
    ) -> Result<(TokenStream, TokenStream), String> {
        let ComponentParts {
            fields,
            defaults,
            methods,
            ..
        } = parts;
        let groups = button_group_members(root);
        let exclusive_button_paths: Vec<_> = groups
            .values()
            .flatten()
            .filter(|(_, member)| {
                member.item_kind().is_some_and(ItemKind::is_push_button)
                    && radio_group_ref(*member).is_some()
            })
            .map(|(path, _)| quote!([#(#path),*]))
            .collect();
        let exclusive_button_dispatch = if exclusive_button_paths.is_empty() {
            TokenStream::new()
        } else {
            quote! {
                RoutedEvent::Dispatch("clicked") if matches!(path, #(#exclusive_button_paths)|*) =>
                    scene.at_path(path).is_some_and(|node| {
                        self.__control_path(path, node, ::xrack_runtime::ControlAction::ActivateRadioOption, input)
                    }),
            }
        };
        self.declare_check_groups(&groups, fields, defaults, methods)?;
        let mut render = TokenStream::new();
        for &loader in &self.mesh_loaders {
            let slot = mesh_loader_slot(element_key(loader)?);
            fields.extend(quote!(#slot: ::xrack_runtime::MeshLoader3D,));
            defaults.extend(quote!(#slot: ::core::default::Default::default(),));
            let declaration =
                xrack_resources::visual::runtime_asset_source_file(loader, self.entry_file);
            let declaration = declaration.as_ref();
            let source =
                self.binding_value_or(loader, "source", quote!(::std::string::String::new()))?;
            let active = self.binding_value_or(loader, "active", quote!(true))?;
            let revision = self.binding_value_or(loader, "revision", quote!(0))?;
            let lod = self.binding_value_or(loader, "auto-lod", quote!(false))?;
            let lightmap = self.binding_value_or(loader, "lightmap-uv", quote!(false))?;
            let instances = self.binding_value_or(
                loader,
                "instance-table",
                quote!(::core::default::Default::default()),
            )?;
            render.extend(quote! {
                self.__state.#slot.configure(
                    #declaration, &(#source), #active, #revision,
                    ::xrack_runtime::scene3d::MeshImportOptions { automatic_lod: #lod, lightmap_uv: #lightmap },
                );
                self.__state.#slot.set_instance_table(#instances);
            });
        }
        let (prepare_loaders, attach_loaders) = self.scene_loader_registrations(methods)?;
        render.extend(prepare_loaders);
        let node = self.render(root, &self.visuals, &mut render, &mut 0)?;
        if !attach_loaders.is_empty() {
            render.extend(quote! {
                let mut __xr_root = #node;
                #attach_loaders
                let mut #node = __xr_root;
            });
        }
        self.bind_button_groups(&groups, &node, &mut render)?;
        self.append_area_2d_methods(methods)?;
        self.append_scene_delegate_commits(&node, &mut render, methods)?;
        if self.with_fonts {
            render.extend(quote! {
                let mut #node = #node;
                #node.set_embedded_fonts(&__XR_FONTS);
            });
        }

        Ok((
            quote! {                pub fn render(&self) -> ::xrack_runtime::Node {
                                self.__render_shared().as_ref().clone()
                            }

                            fn __render_shared(&self) -> ::std::rc::Rc<::xrack_runtime::Node> {
                                self.__state.__scene.get(|| ::std::rc::Rc::new(self.__render_scene()))
                            }

                            fn __render_scene(&self) -> ::xrack_runtime::Node {
                                #render
                                #node
                            }

            },
            exclusive_button_dispatch,
        ))
    }
}
