//! Generate navigation operations from typed geometry operands.

use crate::{
    Generator, GeometryFunction, OperationRef, TokenStream, quote, scene_field, value_type,
};
impl<'a> Generator<'a> {
    pub(super) fn geometry_tiles(
        &self,
        op: OperationRef<'a>,
        kind: GeometryFunction,
        args: &[TokenStream],
    ) -> Result<TokenStream, String> {
        use GeometryFunction::*;
        Ok(match (kind, args) {
            (TileCell, [tiles, columns, column, row]) => {
                quote!(::xrack_runtime::tile_cell(::xrack_runtime::TileCells::Model(&(#tiles)), #columns, #column, #row))
            }
            (TileCellIndex, [tiles, columns, width, height, point]) => {
                quote!(::xrack_runtime::tile_cell_index(::xrack_runtime::TileCells::Model(&(#tiles)), #columns, [#width, #height], #point))
            }
            (
                kind @ (TileVisibilityPath | TileVisibleCells),
                [tiles, columns, width, height, source, radius, blocking],
            ) => {
                let function = if kind == TileVisibilityPath {
                    quote!(::xrack_runtime::tile_visibility_path)
                } else {
                    quote!(::xrack_runtime::tile_visible_cells)
                };
                quote!(#function(
                    ::xrack_runtime::TileCells::Model(&(#tiles)), #columns, [#width, #height],
                    #source, #radius, ::xrack_runtime::TileCells::Model(&(#blocking)),
                ))
            }
            (TileFogTexture, [states, columns, hidden, remembered]) => {
                quote!(::xrack_runtime::tile_fog_texture(
                    ::xrack_runtime::TileCells::Model(&(#states)), #columns, #hidden, #remembered,
                ))
            }
            (TileLineOfSight, [tiles, columns, width, height, source, target, blocking]) => {
                quote!(::xrack_runtime::tile_line_of_sight(
                    ::xrack_runtime::TileCells::Model(&(#tiles)), #columns, [#width, #height],
                    #source, #target, ::xrack_runtime::TileCells::Model(&(#blocking)),
                ))
            }
            (TileFindPath, [tiles, columns, start, goal, blocking, optional @ ..])
                if optional.len() <= 2 =>
            {
                let diagonal = optional.first().cloned().unwrap_or_else(|| quote!(false));
                let costs = optional.get(1).map_or_else(
                    || quote!(::xrack_runtime::TileCells::Slice(&[])),
                    |costs| quote!(::xrack_runtime::TileCells::Model(&(#costs))),
                );
                quote!(::xrack_runtime::find_tile_path_with_costs(
                    ::xrack_runtime::TileCells::Model(&(#tiles)), #columns, #start, #goal,
                    ::xrack_runtime::TileCells::Model(&(#blocking)), #diagonal, #costs,
                ))
            }
            (TileFindLinkedPath, [tiles, columns, start, goal, blocking, links, optional @ ..])
                if optional.len() <= 2 =>
            {
                let costs = optional.first().map_or_else(
                    || quote!(::xrack_runtime::TileCells::Slice(&[])),
                    |costs| quote!(::xrack_runtime::TileCells::Model(&(#costs))),
                );
                let enter_goal = optional.get(1).cloned().unwrap_or_else(|| quote!(false));
                quote!(::xrack_runtime::find_linked_tile_path(
                    ::xrack_runtime::TileCells::Model(&(#tiles)), #columns, [#start, #goal],
                    ::xrack_runtime::TileCells::Model(&(#blocking)),
                    ::xrack_runtime::TileCells::Model(&(#links)), #costs, #enter_goal,
                ))
            }
            (
                kind @ (TileCheckStageRoute | TileFindStageRoute),
                [tiles, columns, start, goal, links, doors, switches],
            ) => {
                let function = if kind == TileCheckStageRoute {
                    quote!(::xrack_runtime::check_stage_route)
                } else {
                    quote!(::xrack_runtime::find_stage_route)
                };
                quote!(#function(
                    ::xrack_runtime::TileCells::Model(&(#tiles)), #columns, [#start, #goal],
                    ::xrack_runtime::TileCells::Model(&(#links)),
                    ::xrack_runtime::TileCells::Model(&(#doors)),
                    ::xrack_runtime::TileCells::Model(&(#switches)),
                ))
            }
            (TileFlowField, [tiles, columns, goals, blocking, optional @ ..])
                if optional.len() <= 2 =>
            {
                let diagonal = optional.first().cloned().unwrap_or_else(|| quote!(false));
                let costs = optional.get(1).map_or_else(
                    || quote!(::xrack_runtime::TileCells::Slice(&[])),
                    |costs| quote!(::xrack_runtime::TileCells::Model(&(#costs))),
                );
                quote!(::xrack_runtime::tile_flow_field(
                    ::xrack_runtime::TileCells::Model(&(#tiles)), #columns,
                    ::xrack_runtime::TileCells::Model(&(#goals)),
                    ::xrack_runtime::TileCells::Model(&(#blocking)), #diagonal, #costs,
                ))
            }
            (
                TilePlanTraffic,
                [
                    tiles,
                    columns,
                    starts,
                    goals,
                    blocking,
                    horizon,
                    optional @ ..,
                ],
            ) if optional.len() <= 1 => {
                let budget = optional
                    .first()
                    .cloned()
                    .unwrap_or_else(|| quote!(::xrack_runtime::DEFAULT_TRAFFIC_BUDGET));
                quote!(::xrack_runtime::plan_tile_traffic(
                    ::xrack_runtime::TileCells::Model(&(#tiles)), #columns,
                    ::xrack_runtime::TileCells::Model(&(#starts)),
                    ::xrack_runtime::TileCells::Model(&(#goals)),
                    ::xrack_runtime::TileCells::Model(&(#blocking)), [#horizon, #budget],
                ))
            }
            (TileReachCosts, [tiles, columns, start, budget, blocking, optional @ ..])
                if optional.len() <= 2 =>
            {
                let model = |index| {
                    optional.get(index).map_or_else(
                        || quote!(::xrack_runtime::TileCells::Slice(&[])),
                        |model| quote!(::xrack_runtime::TileCells::Model(&(#model))),
                    )
                };
                let costs = model(0);
                let occupied = model(1);
                quote!(::xrack_runtime::tile_reach_costs(
                    ::xrack_runtime::TileCells::Model(&(#tiles)), #columns, #start, #budget,
                    ::xrack_runtime::TileCells::Model(&(#blocking)), #costs, #occupied,
                ))
            }
            (
                kind
                @ (FindNavigationPath3D | PlanNavigationTraffic3D | NearestReachableWaypoint3D),
                [points, links, start, target @ ..],
            ) => {
                let (function, argument) = match (kind, target) {
                    (FindNavigationPath3D, [goal]) => (
                        quote!(::xrack_runtime::scene3d::find_navigation_path),
                        quote!(#start, #goal),
                    ),
                    (PlanNavigationTraffic3D, [goals, horizon, spacing, optional @ ..])
                        if optional.len() <= 1 =>
                    {
                        let budget = optional
                            .first()
                            .cloned()
                            .unwrap_or_else(|| quote!(::xrack_runtime::DEFAULT_TRAFFIC_BUDGET));
                        (
                            quote!(::xrack_runtime::scene3d::plan_navigation_traffic),
                            quote!(&(#start).into_snapshot(), &(#goals).into_snapshot(), #spacing, [#horizon, #budget]),
                        )
                    }
                    (NearestReachableWaypoint3D, [position, distance]) => (
                        quote!(::xrack_runtime::scene3d::nearest_reachable_navigation_point),
                        quote!(#start, #position, #distance),
                    ),
                    _ => return Err("invalid navigation query arguments".into()),
                };
                let ty = value_type(self.operand(op, 1)?)?;
                let fields = self.scene_record_fields(&ty);
                let enabled = scene_field(fields, "enabled", "row", quote!(true));
                let two_way = scene_field(fields, "two-way", "row", quote!(true));
                let penalty = scene_field(fields, "penalty", "row", quote!(0.0));
                quote!(#function(
                    (#points).snapshot().into_iter().map(|point| ::core::option::Option::Some(point.position)),
                    (#links).snapshot().into_iter().map(|row| ::xrack_runtime::scene3d::NavigationEdge3D {
                        from: row.from_node, to: row.to_node, enabled: #enabled, two_way: #two_way, penalty: #penalty,
                    }), #argument,
                ))
            }
            (
                kind @ (TileMoveBox | TileContactCell),
                [
                    tiles,
                    columns,
                    width,
                    height,
                    center,
                    half,
                    motion,
                    blocking,
                    options @ ..,
                ],
            ) if options.len() <= 4 => {
                let function = if kind == TileContactCell {
                    quote!(tile_terrain_contact_cell)
                } else {
                    quote!(move_tile_terrain_box)
                };
                let model = |index| {
                    options.get(index).map_or_else(
                        || quote!(::xrack_runtime::TileCells::Slice(&[])),
                        |tiles| quote!(::xrack_runtime::TileCells::Model(&(#tiles))),
                    )
                };
                let one_way = model(0);
                let ignored = options.get(1).cloned().unwrap_or_else(|| quote!(-1));
                let rise_right = model(2);
                let rise_left = model(3);
                quote!(::xrack_runtime::#function(
                    ::xrack_runtime::TileCells::Model(&(#tiles)), #columns, [#width, #height],
                    #center, #half, #motion, ::xrack_runtime::TileTerrain {
                        surfaces: ::xrack_runtime::TileSurfaces {
                            blocking: ::xrack_runtime::TileCells::Model(&(#blocking)),
                            one_way: #one_way, ignored_platform_row: #ignored,
                        },
                        rise_right: #rise_right, rise_left: #rise_left,
                    },
                ))
            }
            (
                TileBoxClear,
                [
                    tiles,
                    columns,
                    width,
                    height,
                    center,
                    half,
                    blocking,
                    slopes @ ..,
                ],
            ) if slopes.len() <= 2 => {
                let model = |index| {
                    slopes.get(index).map_or_else(
                        || quote!(::xrack_runtime::TileCells::Slice(&[])),
                        |tiles| quote!(::xrack_runtime::TileCells::Model(&(#tiles))),
                    )
                };
                let rise_right = model(0);
                let rise_left = model(1);
                quote!(::xrack_runtime::tile_box_clear(
                    ::xrack_runtime::TileCells::Model(&(#tiles)), #columns, [#width, #height],
                    #center, #half, ::xrack_runtime::TileTerrain {
                        surfaces: ::xrack_runtime::TileSurfaces {
                            blocking: ::xrack_runtime::TileCells::Model(&(#blocking)),
                            one_way: ::xrack_runtime::TileCells::Slice(&[]),
                            ignored_platform_row: -1,
                        },
                        rise_right: #rise_right, rise_left: #rise_left,
                    },
                ))
            }

            _ => return Err("invalid geometry operands".into()),
        })
    }
}
