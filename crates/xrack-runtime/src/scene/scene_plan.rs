use std::{collections::BTreeSet, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VectorSegment {
    MoveTo([f32; 2]),
    LineTo([f32; 2]),
    QuadTo([f32; 2], [f32; 2]),
    CubicTo([f32; 2], [f32; 2], [f32; 2]),
    Close,
}

#[derive(Debug, PartialEq)]
pub struct StaticVectorPath {
    pub commands: &'static str,
    pub bounds: [f32; 4],
    pub segments: &'static [VectorSegment],
}

/// Immutable geometry of a path loaded from a verified XR module.
#[derive(Clone, Debug)]
pub struct LoadedVectorPath(Arc<LoadedPathData>);

#[derive(Debug)]
struct LoadedPathData {
    commands: String,
    bounds: [f32; 4],
    segments: Vec<VectorSegment>,
}

impl LoadedVectorPath {
    pub fn new(commands: String, bounds: [f32; 4], segments: Vec<VectorSegment>) -> Self {
        Self(Arc::new(LoadedPathData {
            commands,
            bounds,
            segments,
        }))
    }

    pub(crate) fn geometry(&self, commands: &str) -> Option<([f32; 4], &[VectorSegment])> {
        (self.0.commands == commands).then_some((self.0.bounds, &self.0.segments))
    }
}

impl PartialEq for LoadedVectorPath {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// A scene plan backed by generated constants, loaded IR, or runtime layout.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub enum ScenePlanSlice<T: 'static> {
    Static(&'static [T]),
    Shared(Arc<[T]>),
    Owned(Vec<T>),
}

impl<T> std::ops::Deref for ScenePlanSlice<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        match self {
            Self::Static(values) => values,
            Self::Shared(values) => values,
            Self::Owned(values) => values,
        }
    }
}

impl<T: PartialEq> PartialEq for ScenePlanSlice<T> {
    fn eq(&self, other: &Self) -> bool {
        matches!((self, other), (Self::Shared(a), Self::Shared(b)) if Arc::ptr_eq(a, b))
            || **self == **other
    }
}

const MAX_TRACKS: usize = 128;

#[derive(Clone, Copy, Debug, Default)]
pub struct GridTrackInput {
    pub row: Option<i64>,
    pub col: Option<i64>,
    pub rowspan: Option<i64>,
    pub colspan: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridCellPosition {
    pub row: usize,
    pub col: usize,
    pub rows: usize,
    pub cols: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridCellSlot {
    pub index: usize,
    pub child_index: Option<usize>,
    pub position: GridCellPosition,
}

/// Places visible cells using the same rules at compile time and at runtime.
#[derive(Default)]
pub struct GridPlanner {
    row: usize,
    col: usize,
    occupied: BTreeSet<(usize, usize)>,
}

impl GridPlanner {
    pub fn begin_row(&mut self) {
        if self.col != 0 {
            self.end_row();
        }
    }

    pub fn end_row(&mut self) {
        self.row += 1;
        self.col = 0;
    }

    pub fn place(&mut self, input: GridTrackInput) -> Option<GridCellPosition> {
        let track = |value: Option<i64>| {
            value
                .and_then(|value| usize::try_from(value).ok())
                .filter(|&index| index < MAX_TRACKS)
        };
        if let Some(next) = track(input.row) {
            if next != self.row {
                self.col = 0;
            }
            self.row = next;
        }
        if let Some(next) = track(input.col) {
            self.col = next;
        } else {
            while self.col < MAX_TRACKS && self.occupied.contains(&(self.row, self.col)) {
                self.col += 1;
            }
        }
        if self.row >= MAX_TRACKS || self.col >= MAX_TRACKS {
            return None;
        }
        let rows = track(input.rowspan)
            .unwrap_or(1)
            .max(1)
            .min(MAX_TRACKS - self.row);
        let cols = track(input.colspan)
            .unwrap_or(1)
            .max(1)
            .min(MAX_TRACKS - self.col);
        for row in self.row..self.row + rows {
            for col in self.col..self.col + cols {
                self.occupied.insert((row, col));
            }
        }
        let result = GridCellPosition {
            row: self.row,
            col: self.col,
            rows,
            cols,
        };
        self.col += cols;
        Some(result)
    }
}

/// Conservative measurement hints from the optimized XR dialect. A bit in
/// the subtree includes the item itself. Live constraints remain authoritative.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutDependencies {
    local: u8,
    subtree: u8,
}
impl LayoutDependencies {
    pub const PARENT_WIDTH: u8 = 1;
    pub const PARENT_HEIGHT: u8 = 2;
    pub const HEIGHT_FOR_WIDTH: u8 = 4;
    pub const CHILD_METRICS: u8 = 8;
    pub const SIBLING_PLACEMENT: u8 = 16;
    pub const DYNAMIC: u8 = 32;
    pub const fn new(local: u8, subtree: u8) -> Option<Self> {
        if subtree >= 64 || local & !subtree != 0 {
            None
        } else {
            Some(Self { local, subtree })
        }
    }
    pub const fn local(self) -> u8 {
        self.local
    }
    pub const fn subtree(self) -> u8 {
        self.subtree
    }
    pub const fn depends_on(self, bits: u8) -> bool {
        self.subtree & bits != 0
    }
}

/// Local declaration range and potential render dependencies from xr-plan-render-tree.
/// A declaration can be instantiated more than once. Always scope it to its
/// mounted parent/row and validate actual content before replaying draws.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct RenderPlan {
    first: u32,
    end: std::num::NonZeroU32,
    local: u8,
    subtree: u8,
}

impl RenderPlan {
    pub const TRANSFORM: u8 = 1;
    pub const PAINT: u8 = 2;
    pub const LAYOUT: u8 = 4;
    pub const TEXT: u8 = 8;
    pub const CLIP: u8 = 16;
    pub const STRUCTURE: u8 = 32;

    #[doc(hidden)]
    pub const fn new(first: u32, end: u32, local: u8, subtree: u8) -> Option<Self> {
        if first >= end || subtree >= 64 || local & !subtree != 0 {
            return None;
        }
        match std::num::NonZeroU32::new(end) {
            Some(end) => Some(Self {
                first,
                end,
                local,
                subtree,
            }),
            None => None,
        }
    }

    pub fn declarations(self) -> std::ops::Range<u32> {
        self.first..self.end.get()
    }

    pub fn local(self) -> u8 {
        self.local
    }

    pub fn subtree(self) -> u8 {
        self.subtree
    }
}
