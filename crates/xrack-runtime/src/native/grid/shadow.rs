//! Pure window projection shared by the interpreter and generated Rust.
//! Keep only weak model watches and row spans. Changing the viewport vertically
//! can retain the overlapping rows without retaining an entire level.
use crate::{
    TileEdits, VecModel,
    world::{ShadowRows, ShadowRun, ShadowWindow},
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
};

const SLOTS: usize = 8;
const MAX_SIDE: usize = 128;

#[derive(PartialEq, Eq)]
struct Key {
    model: u64,
    columns: usize,
    first: usize,
    width: usize,
    blocking: Vec<i64>,
}
struct Window {
    key: Key,
    edits: TileEdits,
    rows: BTreeMap<usize, Vec<(u8, u8)>>,
}

impl Window {
    fn project(
        &mut self,
        tiles: &VecModel<i64>,
        range: std::ops::Range<usize>,
    ) -> (ShadowRows, usize) {
        let mut edits = Vec::new();
        let k = &self.key;
        if self.edits.drain(tiles, &mut edits) {
            for index in edits {
                let x = index % k.columns;
                if (k.first..k.first + k.width).contains(&x) {
                    self.rows.remove(&(index / k.columns));
                }
            }
        } else {
            self.edits = TileEdits::watch(tiles);
            self.rows.clear();
        }
        self.rows.retain(|i, _| range.contains(i));
        let mut result = ShadowRows::default();
        let mut rebuilt = 0;
        for (y, row) in range.enumerate() {
            let runs = self.rows.entry(row).or_insert_with(|| {
                rebuilt += 1;
                let mut runs = Vec::new();
                let mut open = None;
                let offset = row * k.columns + k.first;
                for x in 0..k.width {
                    let blocked = tiles
                        .project_row_untracked(offset + x, |tile| {
                            k.blocking.binary_search(tile).is_ok()
                        })
                        .unwrap_or(true);
                    if blocked {
                        if let Some(start) = open.take() {
                            runs.push((start as u8, (x - start) as u8));
                        }
                    } else if open.is_none() {
                        open = Some(x);
                    }
                }
                if let Some(start) = open {
                    runs.push((start as u8, (k.width - start) as u8));
                }
                runs
            });
            result.runs.extend(runs.iter().map(|&(x, len)| ShadowRun {
                column: i64::from(x),
                row: y as i64,
                cells: i64::from(len),
            }));
        }
        (result, rebuilt)
    }
}

#[derive(Default)]
struct Windows(VecDeque<Window>);
impl Windows {
    fn sample(&mut self, tiles: &VecModel<i64>, window: ShadowWindow) -> (ShadowRows, usize) {
        let (model, _) = tiles.contents_stamp();
        let length = tiles.len();
        let [Ok(columns), Ok(x), Ok(y), Ok(width), Ok(height)] = [
            window.columns,
            window.first_x,
            window.first_y,
            window.width,
            window.height,
        ]
        .map(usize::try_from) else {
            return Default::default();
        };
        if columns == 0
            || !length.is_multiple_of(columns)
            || !(1..=MAX_SIDE).contains(&width)
            || !(1..=MAX_SIDE).contains(&height)
            || x >= columns
            || y >= length / columns
        {
            return Default::default();
        }
        let mut blocking = window.blocking;
        blocking.sort_unstable();
        blocking.dedup();
        let key = Key {
            model,
            columns,
            first: x,
            width: width.min(columns - x),
            blocking,
        };
        let mut window = self
            .0
            .iter()
            .position(|entry| entry.key == key)
            .and_then(|i| self.0.remove(i))
            .unwrap_or_else(|| Window {
                key,
                edits: TileEdits::watch(tiles),
                rows: BTreeMap::new(),
            });
        let out = window.project(tiles, y..y.saturating_add(height).min(length / columns));
        // An unusually large palette is legal but has no persistent cache cost.
        if window.key.blocking.len() <= 1024 {
            self.0.truncate(SLOTS - 1);
            self.0.push_front(window);
        }
        out
    }
}
thread_local! {
    static WINDOWS:RefCell<Windows>=RefCell::new(Windows::default());
}

pub fn light_rows(tiles: VecModel<i64>, window: ShadowWindow) -> ShadowRows {
    WINDOWS.with(|cache| {
        if let Ok(mut windows) = cache.try_borrow_mut() {
            windows.sample(&tiles, window).0
        } else {
            Windows::default().sample(&tiles, window).0
        }
    })
}

#[test]
fn visible_edits_only_rebuild_their_row_and_overlapping_windows_follow_world_coordinates() {
    let grid = VecModel::from(vec![0; 320 * 256]);
    let mut memory = Windows::default();
    let mut input = ShadowWindow {
        columns: 320,
        first_x: 190,
        first_y: 122,
        width: 7,
        height: 4,
        blocking: vec![1],
    };
    let (mut a, count) = memory.sample(&grid, input.clone());
    assert_eq!(count, 4);
    assert_eq!(a.runs.len(), 4);
    a.runs.clear();
    assert_eq!(memory.sample(&grid, input.clone()).0.runs.len(), 4);
    assert!(grid.set_row(320 * 123 + 193, 1));
    assert!(grid.set_row(320 * 123 + 194, 1));
    assert!(grid.set_row(320 * 124 + 40, 1));
    let (b, count) = memory.sample(&grid, input.clone());
    assert_eq!(count, 1);
    assert_eq!(b.runs.len(), 5);
    assert_eq!(
        (b.runs[1].row, b.runs[1].cells, b.runs[2].column),
        (1, 3, 5)
    );
    assert!(grid.set_row(320 * 144 + 193, 1));
    assert_eq!(memory.sample(&grid, input.clone()).1, 0);
    input.first_y += 1;
    let (c, count) = memory.sample(&grid, input.clone());
    assert_eq!(count, 1);
    assert_eq!(c.runs[1].row, 0);
    assert!(grid.move_row(320 * 123 + 193, 0));
    assert_eq!(memory.sample(&grid, input.clone()).1, 4);
    input.first_x = 319;
    input.first_y = 255;
    let (edge, count) = memory.sample(&grid, input.clone());
    assert_eq!((count, edge.runs[0].cells), (1, 1));
    input.width = 129;
    assert!(memory.sample(&grid, input).0.runs.is_empty());
}
