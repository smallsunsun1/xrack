use super::*;
use xrack_runtime::scene3d;
use xrack_syntax::builtins::GeometryFunction::*;

fn tile_cells(value: &Value) -> Result<xrack_runtime::TileCells<'_>> {
    match value {
        Value::IntList(cells) => Ok(xrack_runtime::TileCells::Slice(cells)),
        Value::IntModel(cells) => Ok(xrack_runtime::TileCells::Model(cells)),
        _ => Err(evaluation("expected a tile index list")),
    }
}
fn tile_path_options(inputs: &[Value]) -> Result<(bool, xrack_runtime::TileCells<'_>)> {
    match inputs {
        [] => Ok((false, xrack_runtime::TileCells::Slice(&[]))),
        [Value::Bool(diagonal)] => Ok((*diagonal, xrack_runtime::TileCells::Slice(&[]))),
        [Value::Bool(diagonal), costs] => Ok((*diagonal, tile_cells(costs)?)),
        _ => Err(evaluation(
            "expected an optional diagonal flag and traversal costs",
        )),
    }
}

pub(super) fn visibility(kind: GeometryFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
        (
            TileCell,
            [
                cells,
                Value::Int(columns),
                Value::Int(column),
                Value::Int(row),
            ],
        ) => xrack_runtime::tile_cell(tile_cells(cells)?, *columns, *column, *row).into(),
        (
            TileCellIndex,
            [
                cells,
                Value::Int(columns),
                Value::Length(width),
                Value::Length(height),
                Value::Point2D(point),
            ],
        ) => {
            xrack_runtime::tile_cell_index(tile_cells(cells)?, *columns, [*width, *height], *point)
                .into()
        }
        (
            kind @ (TileVisibilityPath | TileVisibleCells),
            [
                cells,
                Value::Int(columns),
                Value::Length(width),
                Value::Length(height),
                Value::Point2D(source),
                Value::Length(radius),
                blocking,
            ],
        ) => {
            let tiles = tile_cells(cells)?;
            let blocking = tile_cells(blocking)?;
            if kind == TileVisibilityPath {
                xrack_runtime::tile_visibility_path(
                    tiles,
                    *columns,
                    [*width, *height],
                    *source,
                    *radius,
                    blocking,
                )
                .into()
            } else {
                Value::IntModel(xrack_runtime::tile_visible_cells(
                    tiles,
                    *columns,
                    [*width, *height],
                    *source,
                    *radius,
                    blocking,
                ))
            }
        }
        (
            TileFogTexture,
            [
                states,
                Value::Int(columns),
                Value::Color(hidden),
                Value::Color(remembered),
            ],
        ) => xrack_runtime::tile_fog_texture(tile_cells(states)?, *columns, *hidden, *remembered)
            .into(),
        (
            TileLineOfSight,
            [
                cells,
                Value::Int(columns),
                Value::Length(width),
                Value::Length(height),
                Value::Point2D(source),
                Value::Point2D(target),
                blocking,
            ],
        ) => xrack_runtime::tile_line_of_sight(
            tile_cells(cells)?,
            *columns,
            [*width, *height],
            *source,
            *target,
            tile_cells(blocking)?,
        )
        .into(),
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn paths(kind: GeometryFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
        (
            TileFindPath,
            [
                cells,
                Value::Int(columns),
                Value::Int(start),
                Value::Int(goal),
                blocking,
                optional @ ..,
            ],
        ) => {
            let (diagonal, costs) = tile_path_options(optional)?;
            Value::IntModel(xrack_runtime::find_tile_path_with_costs(
                tile_cells(cells)?,
                *columns,
                *start,
                *goal,
                tile_cells(blocking)?,
                diagonal,
                costs,
            ))
        }
        (
            TileFindLinkedPath,
            [
                cells,
                Value::Int(columns),
                Value::Int(start),
                Value::Int(goal),
                blocking,
                links,
                optional @ ..,
            ],
        ) if optional.len() <= 2 => {
            let costs = optional
                .first()
                .map_or(Ok(xrack_runtime::TileCells::Slice(&[])), tile_cells)?;
            let enter_goal = optional
                .get(1)
                .is_some_and(|value| matches!(value, Value::Bool(true)));
            Value::IntModel(xrack_runtime::find_linked_tile_path(
                tile_cells(cells)?,
                *columns,
                [*start, *goal],
                tile_cells(blocking)?,
                tile_cells(links)?,
                costs,
                enter_goal,
            ))
        }
        (
            kind @ (TileCheckStageRoute | TileFindStageRoute),
            [
                cells,
                Value::Int(columns),
                Value::Int(start),
                Value::Int(goal),
                links,
                doors,
                switches,
            ],
        ) => {
            let cells = tile_cells(cells)?;
            let endpoints = [*start, *goal];
            let links = tile_cells(links)?;
            let doors = tile_cells(doors)?;
            let switches = tile_cells(switches)?;
            if kind == TileCheckStageRoute {
                xrack_runtime::check_stage_route(cells, *columns, endpoints, links, doors, switches)
                    .into()
            } else {
                Value::IntModel(xrack_runtime::find_stage_route(
                    cells, *columns, endpoints, links, doors, switches,
                ))
            }
        }
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn traffic(kind: GeometryFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
        (TileFlowField, [cells, Value::Int(columns), goals, blocking, optional @ ..]) => {
            let (diagonal, costs) = tile_path_options(optional)?;
            Value::IntModel(xrack_runtime::tile_flow_field(
                tile_cells(cells)?,
                *columns,
                tile_cells(goals)?,
                tile_cells(blocking)?,
                diagonal,
                costs,
            ))
        }
        (
            TilePlanTraffic,
            [
                cells,
                Value::Int(columns),
                starts,
                goals,
                blocking,
                Value::Int(horizon),
                optional @ ..,
            ],
        ) if optional.len() <= 1 => {
            let budget = match optional {
                [] => xrack_runtime::DEFAULT_TRAFFIC_BUDGET,
                [Value::Int(budget)] => *budget,
                _ => return Err(evaluation("expected an optional traffic search budget")),
            };
            Value::IntModel(xrack_runtime::plan_tile_traffic(
                tile_cells(cells)?,
                *columns,
                tile_cells(starts)?,
                tile_cells(goals)?,
                tile_cells(blocking)?,
                [*horizon, budget],
            ))
        }
        (
            TileReachCosts,
            [
                cells,
                Value::Int(columns),
                Value::Int(start),
                Value::Int(budget),
                blocking,
                optional @ ..,
            ],
        ) if optional.len() <= 2 => {
            let model = |index| {
                optional
                    .get(index)
                    .map_or(Ok(xrack_runtime::TileCells::Slice(&[])), tile_cells)
            };
            Value::IntModel(xrack_runtime::tile_reach_costs(
                tile_cells(cells)?,
                *columns,
                *start,
                *budget,
                tile_cells(blocking)?,
                model(0)?,
                model(1)?,
            ))
        }
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn waypoints(kind: GeometryFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match inputs {
        [
            Value::RecordList(points),
            Value::RecordList(links),
            target @ ..,
        ] => {
            let points =
                points
                    .model()
                    .snapshot()
                    .into_iter()
                    .map(|row| match row.field("position") {
                        Some(Value::Point3D(point)) => Some(*point),
                        _ => None,
                    });
            let links = links.model().snapshot().into_iter().filter_map(|row| {
                let (Some(Value::Int(from)), Some(Value::Int(to))) =
                    (row.field("from-node"), row.field("to-node"))
                else {
                    return None;
                };
                let penalty = match row.field("penalty") {
                    Some(Value::Float(value)) => *value,
                    _ => 0.0,
                };
                Some(xrack_runtime::scene3d::NavigationEdge3D {
                    from: *from,
                    to: *to,
                    enabled: row.field("enabled") != Some(&Value::Bool(false)),
                    two_way: row.field("two-way") != Some(&Value::Bool(false)),
                    penalty,
                })
            });
            match (kind, target) {
                (
                    PlanNavigationTraffic3D,
                    [
                        starts,
                        goals,
                        Value::Int(horizon),
                        Value::Float(spacing),
                        optional @ ..,
                    ],
                ) => {
                    let budget = match optional {
                        [] => xrack_runtime::DEFAULT_TRAFFIC_BUDGET,
                        [Value::Int(budget)] => *budget,
                        _ => return Err(evaluation("expected an optional traffic search budget")),
                    };
                    Value::IntModel(scene3d::plan_navigation_traffic(
                        points,
                        links,
                        &query_rows(starts)?,
                        &query_rows(goals)?,
                        *spacing,
                        [*horizon, budget],
                    ))
                }
                (FindNavigationPath3D, [Value::Int(start), Value::Int(goal)]) => Value::IntModel(
                    xrack_runtime::scene3d::find_navigation_path(points, links, *start, *goal),
                ),
                (
                    NearestReachableWaypoint3D,
                    [
                        Value::Int(start),
                        Value::Point3D(position),
                        Value::Float(distance),
                    ],
                ) => Value::Int(xrack_runtime::scene3d::nearest_reachable_navigation_point(
                    points, links, *start, *position, *distance,
                )),
                _ => return Err(evaluation("invalid navigation query arguments")),
            }
        }
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn collision(kind: GeometryFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
        (
            kind @ (TileMoveBox | TileContactCell),
            [
                cells,
                Value::Int(columns),
                Value::Length(width),
                Value::Length(height),
                Value::Point2D(center),
                Value::Vector2D(half),
                Value::Vector2D(motion),
                blocking,
                options @ ..,
            ],
        ) if options.len() <= 4 => {
            let cells = tile_cells(cells)?;
            let list = |index| {
                options
                    .get(index)
                    .map_or(Ok(xrack_runtime::TileCells::Slice(&[])), tile_cells)
            };
            let ignored_platform_row = match options.get(1) {
                Some(Value::Int(row)) => *row,
                None => -1,
                _ => return Err(evaluation("expected an ignored platform row index")),
            };
            let terrain = xrack_runtime::TileTerrain {
                surfaces: xrack_runtime::TileSurfaces {
                    blocking: tile_cells(blocking)?,
                    one_way: list(0)?,
                    ignored_platform_row,
                },
                rise_right: list(2)?,
                rise_left: list(3)?,
            };
            let tile_size = [*width, *height];
            if kind == TileContactCell {
                xrack_runtime::tile_terrain_contact_cell(
                    cells, *columns, tile_size, *center, *half, *motion, terrain,
                )
                .into()
            } else {
                xrack_runtime::move_tile_terrain_box(
                    cells, *columns, tile_size, *center, *half, *motion, terrain,
                )
                .into()
            }
        }
        (
            TileBoxClear,
            [
                cells,
                Value::Int(columns),
                Value::Length(width),
                Value::Length(height),
                Value::Point2D(center),
                Value::Vector2D(half),
                blocking,
                slopes @ ..,
            ],
        ) if slopes.len() <= 2 => {
            let empty = xrack_runtime::TileCells::Slice(&[]);
            let list = |index| slopes.get(index).map_or(Ok(empty), tile_cells);
            xrack_runtime::tile_box_clear(
                tile_cells(cells)?,
                *columns,
                [*width, *height],
                *center,
                *half,
                xrack_runtime::TileTerrain {
                    surfaces: xrack_runtime::TileSurfaces {
                        blocking: tile_cells(blocking)?,
                        one_way: empty,
                        ignored_platform_row: -1,
                    },
                    rise_right: list(0)?,
                    rise_left: list(1)?,
                },
            )
            .into()
        }
        _ => return Err(invalid_operands()),
    })
}
