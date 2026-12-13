//! Generate Rust expressions for scene.

use crate::{
    ExpressionContext, Generator, ItemKind, Literal, OperationKind, OperationRef,
    SpatialBoundsProperty, StackRead, TokenStream, external_loader_slot, format_ident,
    geometry_handle, ident, loader_slot, owner, quote, repeat_field, rust_name,
    stack_snapshot_method,
};
impl<'a> Generator<'a> {
    pub(super) fn scene_mount_placement(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        offset: usize,
    ) -> Result<TokenStream, String> {
        let arg = |i| self.expr_in(self.operand(op, i)?, context);
        let position = arg(offset)?;
        let orientation = arg(offset + 1)?;
        let scale = arg(offset + 2)?;
        let pivot = arg(offset + 3)?;
        let (opacity, visible) = if op.operand_count() > offset + 4 {
            (arg(offset + 4)?, arg(offset + 5)?)
        } else {
            (quote!(1.0f64), quote!(true))
        };
        Ok(quote!(::xrack_runtime::scene3d::SceneMountPlacement {
            transform: ::xrack_runtime::scene3d::SceneLoaderTransform {
                position: #position,
                orientation: #orientation,
                scale: #scale,
                pivot: #pivot,
            },
            opacity: #opacity,
            visible: #visible,
        }))
    }

    pub(super) fn emit_scene_view_query(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let handle = geometry_handle(owner(op));
        let kind = ident(value);
        let mut operands = (0..op.operand_count())
            .map(arg)
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(selection) = operands.last_mut() {
            match value {
                "hit-subset" | "ray-hit-subset" | "hit-node-subset" | "ray-hit-node-subset" => {
                    *selection = quote!(&(#selection).snapshot());
                }
                "hit-node"
                | "ray-hit-node"
                | "closest-point-node"
                | "resolve-instance-reference"
                | "hit-instance-reference"
                | "ray-hit-instance-reference" => {
                    *selection = quote!(&(#selection));
                }
                _ => {}
            }
        }
        Ok(match value {
            "hit-item" => quote!(#receiver.__state.#handle.scene_item_hit(#(#operands),*)),
            "hit-scene" => quote!(#receiver.__state.#handle.scene_hit(#(#operands),*)),
            "hit-scene-all" => {
                quote!(#receiver.__state.#handle.scene_hit_all(#(#operands),*))
            }
            "ray-hit-scene" => {
                quote!(#receiver.__state.#handle.scene_ray_hit(#(#operands),*))
            }
            "ray-hit-scene-all" => {
                quote!(#receiver.__state.#handle.scene_ray_hit_all(#(#operands),*))
            }
            "ray-hit-item" => {
                quote!(#receiver.__state.#handle.scene_item_ray_hit(#(#operands),*))
            }
            "render-stats" => quote!(#receiver.__state.#handle.render_stats()),
            _ => quote!(#receiver.__state.#handle.scene_view().#kind(#(#operands),*)),
        })
    }

    pub(super) fn emit_spatial_pose_query(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let handle = geometry_handle(owner(op));
        let method = ident(value);
        let point = arg(0)?;
        let camera = xrack_syntax::builtins::camera_viewport_method(value).is_some();
        let receiver = if camera {
            quote!(#receiver.__state.#handle)
        } else {
            quote!(#receiver.__state.#handle.spatial_pose())
        };
        let fallback = if op.operand_count() == 2 {
            arg(1)?
        } else if camera {
            quote!(::xrack_runtime::Point3D::default())
        } else {
            quote!(__xr_coordinate)
        };
        Ok(quote!({
            let __xr_coordinate = #point;
            let __xr_fallback = #fallback;
            #receiver.#method(__xr_coordinate).unwrap_or(__xr_fallback)
        }))
    }

    pub(super) fn emit_camera2_dquery(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let handle = geometry_handle(owner(op));
        let point = arg(0)?;
        let to_world = value == "map-to-world";
        let fallback = if op.operand_count() == 2 {
            arg(1)?
        } else {
            quote!(::xrack_runtime::Point2D::default())
        };
        Ok(quote!(#receiver.__state.#handle.camera_2d_map(#point, #to_world, #fallback)))
    }

    pub(super) fn emit_geometry_read(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;

        let handle = geometry_handle(owner(op));
        Ok(if value == "screen-center" {
            quote!(#receiver.__state.#handle.camera_2d_center())
        } else if value == "layout-ready" {
            quote!(#receiver.__state.#handle.ready())
        } else if value == "preload-ready" {
            quote!(#receiver.__state.#handle.preload_ready())
        } else if let Some(axis) = xrack_syntax::builtins::scene_texture_size_axis(value) {
            quote!(#receiver.__state.#handle.scene_texture_size(#axis))
        } else if value == "node-reference" {
            quote!(#receiver.__state.#handle.spatial_node_reference())
        } else if let Some(bounds) = SpatialBoundsProperty::from_name(value) {
            let world = bounds == SpatialBoundsProperty::World;
            quote!(#receiver.__state.#handle.spatial_bounds(#world))
        } else if xrack_syntax::builtins::scene_node_pose_property(value).is_some() {
            let method = ident(value);
            quote!(#receiver.__state.#handle.spatial_pose().#method())
        } else if xrack_syntax::builtins::character_state_property(value).is_some() {
            let method = format_ident!("character_{}", ident(value));
            quote!(#receiver.__state.#handle.#method())
        } else {
            let metric =
                xrack_runtime::GeometryMetric::from_name(value).ok_or("unknown geometry metric")?;
            let variant = format_ident!("{}", format!("{metric:?}"));
            quote!(#receiver.__state.#handle.read(::xrack_runtime::GeometryMetric::#variant))
        })
    }

    pub(super) fn emit_trigger3_dread(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;

        let handle = geometry_handle(owner(op));
        let getter = match value {
            "overlap-count" => quote!(trigger_overlap_count),
            "overlap-handles" => quote!(trigger_overlap_handles),
            _ => return Err("unknown Trigger3D occupancy property".into()),
        };
        Ok(quote!(#receiver.__state.#handle.#getter()))
    }

    pub(super) fn emit_stack_read(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;

        let snapshot = stack_snapshot_method(owner(op));
        let snapshot = quote!(#receiver.#snapshot());
        Ok(match StackRead::from_operation(op)? {
            StackRead::CurrentPage => quote!(#snapshot.current_page()),
            StackRead::CurrentArgument => quote!(#snapshot.current_argument().to_owned()),
            StackRead::RoutePath => quote!(#snapshot.route_path()),
            StackRead::RouteArguments => quote!(#snapshot.route_arguments()),
            StackRead::Depth => quote!(#snapshot.depth() as ::core::primitive::i64),
            StackRead::CanGoBack => quote!(#snapshot.can_go_back()),
            StackRead::PageActive(route) => quote!(#snapshot.page_active(#route)),
            StackRead::PageArgument(route) => quote!(#snapshot.page_argument(#route).to_owned()),
            StackRead::PageEntries(route) => {
                let field = crate::stack_field(owner(op));
                quote!(#receiver.__state.#field.page_entries(&#snapshot, #route))
            }
            StackRead::PageEntryIndex(route) => quote!(#snapshot.page_entry_index(#route)),
            StackRead::PageIndex(route) => quote!(#snapshot.page_index(#route)),
        })
    }

    pub(super) fn emit_loader_external_scene(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let slot = external_loader_slot(owner(op));
        let source = arg(0)?;
        let method = if self
            .elements
            .get(owner(op))
            .is_some_and(|element| element.item_kind() == Some(ItemKind::Loader3D))
        {
            format_ident!("mounted_scene_model")
        } else {
            format_ident!("scene_model")
        };
        Ok(quote!(#receiver.__state.__visuals.#slot.#method(&#source).unwrap_or_default()))
    }

    pub(super) fn emit_loader3_dexternal_scene(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let slot = external_loader_slot(owner(op));
        let source = arg(0)?;
        let placement = self.scene_mount_placement(op, context, 1)?;
        Ok(
            quote!(#receiver.__state.__visuals.#slot.mounted_scene(&#source)
                    .map(|(scene, mount)| mount.place_scene_with_appearance(scene, #placement))
                    .unwrap_or_default()),
        )
    }

    pub(super) fn emit_repeater3_dscene(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;

        let Some((repeat, row)) = self.scene_repeater(owner(op))? else {
            return Ok(quote!(::core::default::Default::default()));
        };
        let field = repeat_field(repeat.index());
        let model = self.expr_in(self.operand(row, 0)?, context)?;
        let factory = self.repeat_delegate_factory_in(repeat, row, None, receiver)?;
        let placement = if op.operand_count() == 0 {
            quote!(::core::option::Option::None)
        } else {
            let placement = self.scene_mount_placement(op, context, 0)?;
            quote!(::core::option::Option::Some(#placement))
        };
        Ok(
            quote!(#receiver.__state.__visuals.#field.scene_model_placed(
                || #model,
                #factory,
                |delegates| ::xrack_runtime::Component::exported_scene3d(&delegates.0),
                #placement,
            )),
        )
    }

    pub(super) fn emit_loader_scene(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        let owner = owner(op);
        let slot = loader_slot(owner);
        let selection = arg(0)?;
        let explicit_placement = op.kind() == OperationKind::Loader3DScene;
        let export = if explicit_placement
            || self
                .elements
                .get(owner)
                .is_some_and(|element| element.item_kind() == Some(ItemKind::Loader3D))
        {
            let placement = if explicit_placement {
                self.scene_mount_placement(op, context, 1)?
            } else {
                quote!(::core::default::Default::default())
            };
            quote!(|delegates| {
                let scene = ::xrack_runtime::Component::exported_scene3d(&delegates.0)?;
                Some(
                    delegates
                        .0
                        .__state
                        .__binding_lifetime
                        .loader_mount()
                        .place_scene_with_appearance(scene, #placement),
                )
            })
        } else {
            quote!(|delegates| ::xrack_runtime::Component::exported_scene3d(&delegates.0))
        };
        let cases = self.visuals.repeats.values().filter_map(|repeat| {
            let (loader, index) = repeat.loader?;
            if loader != owner {
                return None;
            }
            let storage = repeat.storage_type(&rust_name(self.component_name));
            let selection = Literal::i64_unsuffixed(index as i64);
            Some(quote! {
                #selection => #receiver.__state.__visuals.#slot.read_mounted::<#storage>(#index)
                    .and_then(|repeater| repeater.with_event_row(
                        || 1, 0, ::xrack_runtime::ListModel::row_key(&1i64, 0), false,
                        #export,
                    ).flatten()),
            })
        });
        Ok(
            quote!((match #selection { #(#cases)* _ => ::core::option::Option::None }).unwrap_or_default()),
        )
    }
}
