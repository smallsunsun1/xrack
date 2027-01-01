use std::{collections::BTreeSet, ops::Range};

use crate::{Length, Node, Point2D, PropertyValue, VecModel, Vector2D};

mod edits;
pub use edits::TileEdits;
mod navigation;
mod slopes;
mod traffic;
mod visibility;
pub use super::traffic::DEFAULT_TRAFFIC_BUDGET;
pub use navigation::{
    check_stage_route, find_linked_tile_path, find_stage_route, find_tile_path,
    find_tile_path_with_costs, tile_cell_index, tile_flow_field, tile_reach_costs,
};
pub use slopes::{TileTerrain, move_tile_terrain_box, tile_box_clear, tile_terrain_contact_cell};
pub use traffic::plan_tile_traffic;
pub use visibility::{
    tile_fog_texture, tile_line_of_sight, tile_visibility_path, tile_visible_cells,
};

impl PropertyValue {
    /// Scene projection for the two TileMap2D streams. Track writes for
    /// invalidation and keep row identities for independent chunk observers.
    #[doc(hidden)]
    pub fn tile_stream(model: VecModel<i64>) -> Self {
        model.contents_stamp();
        Self::IntModel(std::rc::Rc::new(model))
    }
}

#[doc(hidden)]
#[derive(Clone, Copy)]
pub enum TileCells<'a> {
    Slice(&'a [i64]),
    Model(&'a VecModel<i64>),
}

#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct TileSurfaces<'a> {
    pub blocking: TileCells<'a>,
    pub one_way: TileCells<'a>,
    pub ignored_platform_row: i64,
}

impl<'a> TileSurfaces<'a> {
    fn solid(blocking: TileCells<'a>) -> Self {
        Self {
            blocking,
            one_way: TileCells::Slice(&[]),
            ignored_platform_row: -1,
        }
    }

    fn permits_platform_at(self, row: usize) -> bool {
        usize::try_from(self.ignored_platform_row).ok() != Some(row)
    }
}

#[doc(hidden)]
pub fn tile_map_cell_size(node: &Node) -> Option<[f64; 2]> {
    let dims = ["tile-width", "tile-height"].map(|name| match node.properties.get(name) {
        Some(crate::PropertyRef::Length(value)) => value.0,
        _ => 32.0,
    });
    dims.iter()
        .all(|&side| side.is_finite() && side > 0.0)
        .then_some(dims)
}

impl TileCells<'_> {
    fn len(self) -> usize {
        match self {
            Self::Slice(cells) => cells.len(),
            Self::Model(cells) => cells.len(),
        }
    }

    fn get(self, index: usize) -> Option<i64> {
        match self {
            Self::Slice(cells) => cells.get(index).copied(),
            Self::Model(cells) => cells.row(index),
        }
    }

    fn contains(self, tile: i64) -> bool {
        (0..self.len()).any(|index| self.get(index) == Some(tile))
    }

    fn as_set(self) -> BTreeSet<i64> {
        (0..self.len())
            .filter_map(|index| self.get(index))
            .filter(|&tile| tile >= 0)
            .collect()
    }
}

/// A row-major map shared by tile rendering and gameplay queries.
#[doc(hidden)]
pub struct TileGrid<'a> {
    cells: TileCells<'a>,
    size: [usize; 2],
}

impl<'a> TileGrid<'a> {
    pub fn new(cells: TileCells<'a>, columns: i64) -> Option<Self> {
        let columns = usize::try_from(columns).ok().filter(|&cols| cols > 0)?;
        Some(Self {
            cells,
            size: [columns, cells.len().div_ceil(columns)],
        })
    }

    pub fn for_node(node: &'a Node) -> Option<Self> {
        Self::for_node_property(node, "tiles")
    }

    pub fn for_node_property(node: &'a Node, property: &str) -> Option<Self> {
        let cells = match node.properties.get(property)? {
            crate::PropertyRef::IntList(cells) => TileCells::Slice(cells),
            crate::PropertyRef::IntModel(cells) => TileCells::Model(cells),
            _ => return None,
        };
        Self::new(cells, node.int("map-columns").unwrap_or(1))
    }

    pub fn size(&self) -> [usize; 2] {
        self.size
    }

    pub fn tile(&self, [column, row]: [usize; 2]) -> Option<i64> {
        self.cells
            .get(self.index([column, row])?)
            .filter(|&tile| tile >= 0)
    }

    fn index(&self, [column, row]: [usize; 2]) -> Option<usize> {
        if column >= self.size[0] || row >= self.size[1] {
            return None;
        }
        row.checked_mul(self.size[0])?.checked_add(column)
    }

    pub fn span(&self, axis: usize, start: f64, end: f64, step: f64) -> Range<usize> {
        if !(start < end && step > 0.0 && step.is_finite()) {
            return 0..0;
        }
        let limit = self.size[axis];
        let first = ((start / step).floor() as usize).min(limit);
        let last = ((end / step).ceil() as usize).min(limit);
        first..last
    }
}

#[doc(hidden)]
pub fn tile_cell(cells: TileCells<'_>, columns: i64, column: i64, row: i64) -> i64 {
    let read = || {
        TileGrid::new(cells, columns)?
            .tile([usize::try_from(column).ok()?, usize::try_from(row).ok()?])
    };
    read().unwrap_or(-1)
}

/// Return the first solid tile touching the indicated face of the box.
#[doc(hidden)]
pub fn tile_contact_cell(
    cells: TileCells<'_>,
    columns: i64,
    tile_size: [Length; 2],
    center: Point2D,
    half_size: Vector2D,
    face: Vector2D,
    blocking: TileCells<'_>,
) -> i64 {
    tile_contact_cell_with_surfaces(
        cells,
        columns,
        tile_size,
        center,
        half_size,
        face,
        TileSurfaces::solid(blocking),
    )
}

/// Query a touching face. Ordinary solids take priority on a shared floor row.
#[doc(hidden)]
pub fn tile_contact_cell_with_surfaces(
    cells: TileCells<'_>,
    columns: i64,
    tile_size: [Length; 2],
    center: Point2D,
    half_size: Vector2D,
    face: Vector2D,
    surfaces: TileSurfaces<'_>,
) -> i64 {
    let position = [center.x.0, center.y.0];
    let step = tile_size.map(|side| side.0);
    let half = [half_size.x.0, half_size.y.0];
    let direction = [face.x.0, face.y.0];
    if !(step
        .into_iter()
        .chain(half)
        .all(|value| value.is_finite() && value > 0.0)
        && position.into_iter().chain(direction).all(f64::is_finite))
    {
        return -1;
    }
    let axis = match (direction[0] != 0.0, direction[1] != 0.0) {
        (true, false) => 0,
        (false, true) => 1,
        _ => return -1,
    };
    let Some(grid) = TileGrid::new(cells, columns) else {
        return -1;
    };
    let forward = direction[axis] > 0.0;
    let leading = position[axis] + if forward { half[axis] } else { -half[axis] };
    let coordinate = leading / step[axis];
    let boundary = coordinate.round();
    // Accept arithmetic roundoff at the shared tile face, scaled in tile units.
    let tolerance = face_tolerance(coordinate);
    if !coordinate.is_finite() || (coordinate - boundary).abs() > tolerance {
        return -1;
    }
    let along = if forward { boundary } else { boundary - 1.0 };
    if along < 0.0 || along >= grid.size[axis] as f64 {
        return -1;
    }
    let along = along as usize;
    let other = 1 - axis;
    let check_platforms = axis == 1 && forward && surfaces.permits_platform_at(along);
    let mut platform = -1;
    for across in grid.span(
        other,
        position[other] - half[other],
        position[other] + half[other],
        step[other],
    ) {
        let coordinate = if axis == 0 {
            [along, across]
        } else {
            [across, along]
        };
        let (Some(tile), Some(index)) = (grid.tile(coordinate), grid.index(coordinate)) else {
            continue;
        };
        let Ok(index) = i64::try_from(index) else {
            continue;
        };
        if surfaces.blocking.contains(tile) {
            return index;
        }
        if check_platforms && platform < 0 && surfaces.one_way.contains(tile) {
            platform = index;
        }
    }
    platform
}

fn face_tolerance(coordinate: f64) -> f64 {
    (8.0 * f64::EPSILON * coordinate.abs().max(1.0)).min(1e-6)
}

/// Sweep a box through the tile grid in X then Y. Empty and out-of-map cells are passable.
#[doc(hidden)]
pub fn move_tile_box(
    cells: TileCells<'_>,
    columns: i64,
    tile_size: [Length; 2],
    center: Point2D,
    half_size: Vector2D,
    displacement: Vector2D,
    blocking: TileCells<'_>,
) -> Point2D {
    move_tile_box_with_surfaces(
        cells,
        columns,
        tile_size,
        center,
        half_size,
        displacement,
        TileSurfaces::solid(blocking),
    )
}

/// Sweep against solid faces and land on one-way top faces approached from above.
#[doc(hidden)]
pub fn move_tile_box_with_surfaces(
    cells: TileCells<'_>,
    columns: i64,
    tile_size: [Length; 2],
    center: Point2D,
    half_size: Vector2D,
    displacement: Vector2D,
    surfaces: TileSurfaces<'_>,
) -> Point2D {
    let step = tile_size.map(|value| value.0);
    let mut position = [center.x.0, center.y.0];
    let half = [half_size.x.0, half_size.y.0];
    let delta = [displacement.x.0, displacement.y.0];
    if !(step
        .into_iter()
        .chain(half)
        .all(|value| value > 0.0 && value.is_finite())
        && position
            .into_iter()
            .zip(half)
            .zip(delta)
            .all(|((coord, radius), motion)| (coord.abs() + radius + motion.abs()).is_finite()))
    {
        return center;
    }
    let Some(grid) = TileGrid::new(cells, columns) else {
        return center;
    };
    let blocking = surfaces.blocking.as_set();
    let one_way = surfaces.one_way.as_set();
    for axis in 0..2 {
        if delta[axis] == 0.0 {
            continue;
        }
        let other = 1 - axis;
        let forward = delta[axis] > 0.0;
        let leading = position[axis] + if forward { half[axis] } else { -half[axis] };
        let leading_cell = leading / step[axis];
        let end = leading + delta[axis];
        let mut sweep = grid.span(axis, leading.min(end), leading.max(end), step[axis]);
        let across = grid.span(
            other,
            position[other] - half[other],
            position[other] + half[other],
            step[other],
        );
        let hits_wall = |&along: &usize| {
            let check_platforms = axis == 1
                && forward
                && surfaces.permits_platform_at(along)
                && along as f64 + face_tolerance(leading_cell) >= leading_cell;
            across.clone().any(|across| {
                let cell = if axis == 0 {
                    [along, across]
                } else {
                    [across, along]
                };
                grid.tile(cell).is_some_and(|tile| {
                    blocking.contains(&tile) || check_platforms && one_way.contains(&tile)
                })
            })
        };
        let move_by = if forward {
            sweep.find(hits_wall).map_or(delta[axis], |wall| {
                (wall as f64 * step[axis] - leading).max(0.0)
            })
        } else {
            sweep.rfind(hits_wall).map_or(delta[axis], |wall| {
                ((wall as f64 + 1.0) * step[axis] - leading).min(0.0)
            })
        };
        position[axis] += move_by;
    }
    Point2D::new(Length(position[0]), Length(position[1]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TILES: TileCells<'static> =
        TileCells::Slice(&[-1, -1, -1, -1, 2, 2, 1, -1, 2, 2, 2, 2, 1, 1, 1, 1]);
    const SIZE: [Length; 2] = [Length(16.0); 2];
    const HALF: Vector2D = Vector2D::new(Length(2.0), Length(3.0));

    fn surfaces(row: i64) -> TileSurfaces<'static> {
        TileSurfaces {
            blocking: TileCells::Slice(&[1]),
            one_way: TileCells::Slice(&[2]),
            ignored_platform_row: row,
        }
    }

    fn point(x: f64, y: f64) -> Point2D {
        Point2D::new(Length(x), Length(y))
    }

    fn sweep(center: Point2D, x: f64, y: f64, row: i64) -> Point2D {
        move_tile_box_with_surfaces(
            TILES,
            4,
            SIZE,
            center,
            HALF,
            Vector2D::new(Length(x), Length(y)),
            surfaces(row),
        )
    }

    #[test]
    fn platforms_stop_descents_from_above_and_skip_only_the_selected_row() {
        assert_eq!(sweep(point(8.0, 5.0), 0.0, 100.0, -1), point(8.0, 13.0));
        assert_eq!(sweep(point(8.0, 17.0), 0.0, 100.0, -1), point(8.0, 29.0));
        assert_eq!(sweep(point(8.0, 13.0), 0.0, 100.0, 1), point(8.0, 29.0));
        assert_eq!(sweep(point(8.0, 34.0), 0.0, -40.0, -1), point(8.0, -6.0));
        assert_eq!(sweep(point(-4.0, 23.0), 48.0, 0.0, -1), point(30.0, 23.0));
    }

    #[test]
    fn solid_contact_has_priority_on_a_shared_top_face() {
        let down = Vector2D::new(Length(0.0), Length(1.0));
        let contact = |center, face, row| {
            tile_contact_cell_with_surfaces(TILES, 4, SIZE, center, HALF, face, surfaces(row))
        };
        assert_eq!(contact(point(8.0, 13.0), down, -1), 4);
        assert_eq!(contact(point(8.0, 13.0), down, 1), -1);
        assert_eq!(contact(point(32.0, 13.0), down, -1), 6);
        assert_eq!(contact(point(32.0, 13.0), down, 1), 6);
        assert_eq!(
            contact(
                point(8.0, 35.0),
                Vector2D::new(Length(0.0), Length(-1.0)),
                -1
            ),
            -1
        );
    }
}
