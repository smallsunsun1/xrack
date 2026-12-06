use std::ops::Range;

use crate::{Length, Node, Point2D, Value, VecModel, Vector2D};

mod navigation;
pub use navigation::{find_tile_path, tile_cell_index};

#[doc(hidden)]
#[derive(Clone, Copy)]
pub enum TileCells<'a> {
    Slice(&'a [i64]),
    Model(&'a VecModel<i64>),
}

#[doc(hidden)]
pub fn tile_map_cell_size(node: &Node) -> Option<[f64; 2]> {
    let dims = ["tile-width", "tile-height"].map(|name| match node.properties.get(name) {
        Some(Value::Length(value)) => value.0,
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
        let cells = match node.properties.get("tiles")? {
            Value::IntList(cells) => TileCells::Slice(cells),
            Value::IntModel(cells) => TileCells::Model(cells),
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
    let tolerance = (8.0 * f64::EPSILON * coordinate.abs().max(1.0)).min(1e-6);
    if !coordinate.is_finite() || (coordinate - boundary).abs() > tolerance {
        return -1;
    }
    let along = if forward { boundary } else { boundary - 1.0 };
    if along < 0.0 || along >= grid.size[axis] as f64 {
        return -1;
    }
    let along = along as usize;
    let other = 1 - axis;
    grid.span(
        other,
        position[other] - half[other],
        position[other] + half[other],
        step[other],
    )
    .find_map(|across| {
        let coordinate = if axis == 0 {
            [along, across]
        } else {
            [across, along]
        };
        let tile = grid.tile(coordinate)?;
        if !(0..blocking.len()).any(|index| blocking.get(index) == Some(tile)) {
            return None;
        }
        i64::try_from(grid.index(coordinate)?).ok()
    })
    .unwrap_or(-1)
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
    let blocking: std::collections::BTreeSet<_> = (0..blocking.len())
        .filter_map(|index| blocking.get(index))
        .filter(|&tile| tile >= 0)
        .collect();
    for axis in 0..2 {
        if delta[axis] == 0.0 {
            continue;
        }
        let other = 1 - axis;
        let forward = delta[axis] > 0.0;
        let leading = position[axis] + if forward { half[axis] } else { -half[axis] };
        let end = leading + delta[axis];
        let mut sweep = grid.span(axis, leading.min(end), leading.max(end), step[axis]);
        let across = grid.span(
            other,
            position[other] - half[other],
            position[other] + half[other],
            step[other],
        );
        let hits_wall = |&along: &usize| {
            across.clone().any(|across| {
                let cell = if axis == 0 {
                    [along, across]
                } else {
                    [across, along]
                };
                grid.tile(cell).is_some_and(|tile| blocking.contains(&tile))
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
