use crate::{
    CheckState, Component, InputRoute, Node, Property, RoutedEvent, VecModel, WeakComponent,
};
use std::borrow::Cow;

pub(crate) const MAX_CLIPBOARD_CELLS: usize = 1_000_000;
pub(crate) const MAX_CLIPBOARD_BYTES: usize = 8 * 1024 * 1024;

/// A pending paste into the model version observed before the clipboard read.
#[doc(hidden)]
pub type TablePaste = Box<dyn FnOnce(&str) -> bool>;

#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct TablePasteInput<'a> {
    pub stamp: (u64, u64),
    pub row: usize,
    pub columns: &'a [usize],
    pub text: &'a str,
}

/// Capture the scene and model stamp before the asynchronous clipboard read.
#[doc(hidden)]
pub fn prepare_table_paste<C: Component + 'static>(
    ui: &C,
    weak: impl FnOnce() -> WeakComponent<C>,
    scene: &Node,
    path: &[usize],
    row: usize,
    columns: Vec<usize>,
) -> Option<TablePaste> {
    let stamp = ui.table_paste_stamp(scene, path)?;
    let weak = weak();
    let scene = scene.clone();
    let path = path.to_vec();
    Some(Box::new(move |text| {
        let Some(mut ui) = weak.upgrade() else {
            return false;
        };
        RoutedEvent::PasteTable(TablePasteInput {
            stamp,
            row,
            columns: &columns,
            text,
        })
        .deliver_input(&mut ui, &scene, &path)
    }))
}

/// Resolve the live paste destination and recheck it when its dependencies change.
#[doc(hidden)]
pub fn try_with_table_paste_target<T: Clone, E>(
    route: InputRoute<'_>,
    resolve: impl Fn() -> Result<Option<T>, E>,
    paste: impl FnOnce(&T, &dyn Fn() -> Result<bool, E>) -> Result<bool, E>,
) -> Result<bool, E> {
    let target = Property::default();
    let read = || target.try_get(&resolve);
    if !route.is_current() {
        return Ok(false);
    }
    let Some(rows) = read()? else {
        return Ok(false);
    };
    paste(&rows, &|| {
        Ok(route.is_current() && (!target.is_dirty() || read()?.is_some()) && route.is_current())
    })
}

#[doc(hidden)]
pub fn with_table_paste_target<T: Clone>(
    route: InputRoute<'_>,
    resolve: impl Fn() -> Option<T>,
    paste: impl FnOnce(&T, &dyn Fn() -> bool) -> bool,
) -> bool {
    try_with_table_paste_target(
        route,
        || Ok::<_, std::convert::Infallible>(resolve()),
        |rows, current| {
            Ok(paste(rows, &|| {
                current().unwrap_or_else(|error| match error {})
            }))
        },
    )
    .unwrap_or_else(|error| match error {})
}

fn field(input: &str) -> Option<(Cow<'_, str>, &str)> {
    let Some(mut quoted) = input.strip_prefix('"') else {
        let end = input.find(['\t', '\r', '\n']).unwrap_or(input.len());
        return Some((Cow::Borrowed(&input[..end]), &input[end..]));
    };
    let mut value = String::new();
    loop {
        let (part, rest) = quoted.split_once('"')?;
        if let Some(escaped) = rest.strip_prefix('"') {
            value.push_str(part);
            value.push('"');
            quoted = escaped;
        } else if value.is_empty() {
            return Some((Cow::Borrowed(part), rest));
        } else {
            value.push_str(part);
            return Some((Cow::Owned(value), rest));
        }
    }
}

fn parse(mut input: &str) -> Option<(usize, Vec<Cow<'_, str>>)> {
    if input.is_empty() || input.len() > MAX_CLIPBOARD_BYTES {
        return None;
    }
    let mut width = 0;
    let mut count = 0;
    let mut cells = Vec::new();
    loop {
        if cells.len() == MAX_CLIPBOARD_CELLS {
            return None;
        }
        let (value, rest) = field(input)?;
        cells.push(value);
        count += 1;
        if let Some(next) = rest.strip_prefix('\t') {
            input = next;
            continue;
        }
        if width == 0 {
            width = count;
        } else if width != count {
            return None;
        }
        if rest.is_empty() {
            break;
        }
        input = rest
            .strip_prefix("\r\n")
            .or_else(|| rest.strip_prefix(['\n', '\r']))?;
        if input.is_empty() {
            break;
        }
        count = 0;
    }
    Some((width, cells))
}

/// A rectangular, contiguous cell selection in the visible projection.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableCellBlock {
    pub row: usize,
    pub column: usize,
    pub width: usize,
    pub height: usize,
    active: (Option<usize>, Option<usize>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableFill {
    Down,
    Right,
}

impl TableCellBlock {
    /// Resolve against row identities, including offscreen rows. The current
    /// cell is an anchor, not necessarily the upper left of a reverse drag.
    pub fn selected(table: &Node, columns: &[usize], current: Option<usize>) -> Option<Self> {
        let selection = table.list_view().selection.as_deref()?;
        // Select All does not move the cursor. Its rectangle still has an
        // unambiguous origin when the table has never had an active cell.
        let active = (current, selection.current_column());
        let column = columns
            .iter()
            .position(|&c| selection.cell_keys(c).is_some())?;
        let keys = selection.cell_keys(columns[column])?;
        let height = keys.len();
        let count = selection.len();
        if height == 0
            || !(2..=MAX_CLIPBOARD_CELLS).contains(&count)
            || !count.is_multiple_of(height)
        {
            return None;
        }
        let width = count / height;
        let span = columns.get(column..column.checked_add(width)?)?;
        if active.1.is_some_and(|c| !span.contains(&c))
            || span.iter().any(|&c| selection.cell_keys(c) != Some(keys))
        {
            return None;
        }
        let row_count = table.list_view().metrics?.row_count;
        let current = current.or_else(|| (height == row_count).then_some(0))?;
        if current >= row_count {
            return None;
        }
        let locator = table.row_locator()?;
        let selected = |row| locator.key_at(row).is_some_and(|key| keys.contains(&key));
        if !selected(current) {
            return None;
        }
        let mut row = current;
        while row > 0 && current - row + 1 < height && selected(row - 1) {
            row -= 1;
        }
        let end = row.checked_add(height)?;
        if end > row_count || !(current + 1..end).all(selected) {
            return None;
        }
        Some(Self {
            row,
            column,
            width,
            height,
            active,
        })
    }

    /// A single value or a smaller TSV block tiles only an exact multiple.
    /// Directional fills leave the source row or column untouched.
    pub fn text<'a>(&self, input: &'a str, fill: Option<TableFill>) -> Option<Cow<'a, str>> {
        let (width, cells) = parse(input)?;
        let height = cells.len() / width;
        if self.width == 0
            || self.height == 0
            || self.width.checked_mul(self.height)? > MAX_CLIPBOARD_CELLS
        {
            return None;
        }
        let (rows, cols, repeat_rows, repeat_cols) = match fill {
            None => {
                if !self.width.is_multiple_of(width) || !self.height.is_multiple_of(height) {
                    return None;
                }
                if (self.width, self.height) == (width, height) {
                    return Some(Cow::Borrowed(input));
                }
                (self.height, self.width, height, width)
            }
            Some(TableFill::Down)
                if self.height > 1 && (width, height) == (self.width, self.height) =>
            {
                (self.height - 1, self.width, 1, width)
            }
            Some(TableFill::Right) if self.width > 1 && width == 1 && height == self.height => {
                (self.height, self.width - 1, height, 1)
            }
            _ => return None,
        };
        let mut output = String::new();
        for row in 0..rows {
            if row != 0 {
                output.push('\n');
            }
            for column in 0..cols {
                if column != 0 {
                    output.push('\t');
                }
                let value = &cells[(row % repeat_rows) * width + column % repeat_cols];
                if cols == 1 && value.is_empty() {
                    output.push_str("\"\"");
                    if output.len() > MAX_CLIPBOARD_BYTES {
                        return None;
                    }
                } else {
                    crate::table_selection::append_cell(&mut output, value)?;
                }
            }
        }
        Some(Cow::Owned(output))
    }
}

/// Validate and stage all rows before changing the model. Readers retain row identities.
#[doc(hidden)]
pub fn paste_table_text<T: Clone + PartialEq>(
    model: &VecModel<T>,
    stamp: (u64, u64),
    start: usize,
    columns: &[usize],
    text: &str,
    mut assign: impl FnMut(usize, usize, &T, &mut T, &str) -> Option<()>,
) -> Option<bool> {
    let input = TablePasteInput {
        stamp,
        row: start,
        columns,
        text,
    };
    let staged = try_stage_table_text(
        model,
        input,
        Some,
        || Ok(true),
        |row, column, before, after, text, _| {
            Ok::<_, std::convert::Infallible>(assign(row, column, before, after, text))
        },
        |_, _, _| {},
    )
    .unwrap_or_else(|error| match error {})?;
    Some(model.replace_rows_if_current(stamp, staged))
}

pub(crate) fn try_stage_table_text<T: Clone + PartialEq, E>(
    model: &VecModel<T>,
    input: TablePasteInput<'_>,
    source_index: impl Fn(usize) -> Option<usize>,
    mut still_current: impl FnMut() -> Result<bool, E>,
    mut assign: impl FnMut(
        usize,
        usize,
        &T,
        &mut T,
        &str,
        &mut dyn FnMut() -> Result<bool, E>,
    ) -> Result<Option<()>, E>,
    mut capture: impl FnMut(usize, &T, &T),
) -> Result<Option<Vec<(usize, T)>>, E> {
    crate::property::watch_reads(|reads| {
        let mut current_target = || {
            if reads.changed() || model.edit_stamp() != input.stamp {
                return Ok(false);
            }
            Ok(still_current()? && !reads.changed() && model.edit_stamp() == input.stamp)
        };
        if !current_target()? {
            return Ok(None);
        }
        let Some((width, cells)) = parse(input.text) else {
            return Ok(None);
        };
        let Some(columns) = input.columns.get(..width) else {
            return Ok(None);
        };
        let height = cells.len() / width;
        if input
            .row
            .checked_add(height)
            .is_none_or(|end| end > model.len())
        {
            return Ok(None);
        }
        let mut staged = Vec::with_capacity(height);
        for (offset, row) in cells.chunks_exact(width).enumerate() {
            let Some(index) = source_index(input.row + offset) else {
                return Ok(None);
            };
            let Some(current) = model.project_row_untracked(index, T::clone) else {
                return Ok(None);
            };
            let mut next = current.clone();
            for (&column, value) in columns.iter().zip(row) {
                if assign(
                    index,
                    column,
                    &current,
                    &mut next,
                    value,
                    &mut current_target,
                )?
                .is_none()
                    || !current_target()?
                {
                    return Ok(None);
                }
            }
            capture(index, &current, &next);
            if !current_target()? {
                return Ok(None);
            }
            staged.push((index, next));
        }
        Ok(Some(staged))
    })
}

/// Validate parsed numeric text before reading live bounds, stopping if the
/// paste target changes during either read.
#[doc(hidden)]
pub fn try_table_paste_number<T: PartialOrd, E>(
    parsed: Option<T>,
    mut current: impl FnMut() -> Result<bool, E>,
    minimum: impl FnOnce() -> Result<T, E>,
    maximum: impl FnOnce() -> Result<T, E>,
    upper_bound: impl FnOnce(T, T) -> T,
) -> Result<Option<T>, E> {
    let Some(value) = parsed else { return Ok(None) };
    if !current()? {
        return Ok(None);
    }
    let minimum = minimum()?;
    if !current()? {
        return Ok(None);
    }
    let maximum = maximum()?;
    if !current()? {
        return Ok(None);
    }
    let above_minimum = minimum <= value;
    Ok((above_minimum && value <= upper_bound(maximum, minimum)).then_some(value))
}

#[doc(hidden)]
pub fn table_paste_number<T: PartialOrd>(
    parsed: Option<T>,
    mut current: impl FnMut() -> bool,
    minimum: impl FnOnce() -> T,
    maximum: impl FnOnce() -> T,
    upper_bound: impl FnOnce(T, T) -> T,
) -> Option<T> {
    try_table_paste_number(
        parsed,
        || Ok::<_, std::convert::Infallible>(current()),
        || Ok(minimum()),
        || Ok(maximum()),
        upper_bound,
    )
    .unwrap_or_else(|error| match error {})
}

#[doc(hidden)]
pub fn table_paste_bool(input: &str) -> Option<bool> {
    let input = input.trim();
    if input == "1" || input.eq_ignore_ascii_case("true") {
        Some(true)
    } else if input == "0" || input.eq_ignore_ascii_case("false") {
        Some(false)
    } else {
        None
    }
}

#[doc(hidden)]
pub fn table_paste_check_state(input: &str, tristate: bool) -> Option<CheckState> {
    let input = input.trim();
    if input.eq_ignore_ascii_case("checked") {
        Some(CheckState::Checked)
    } else if input.eq_ignore_ascii_case("unchecked") {
        Some(CheckState::Unchecked)
    } else if tristate && input.eq_ignore_ascii_case("partiallychecked") {
        Some(CheckState::PartiallyChecked)
    } else {
        table_paste_bool(input).map(CheckState::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_rectangular_tsv_and_quoted_cells() {
        let (width, cells) = parse("α\t\"a\t\"\"b\"\"\r\nc\"\r\nβ\t\r\n").unwrap();
        assert_eq!(width, 2);
        assert_eq!(cells, ["α", "a\t\"b\"\r\nc", "β", ""]);
        assert_eq!(parse("\"\"").unwrap().1, [""]);
        assert_eq!(parse("first\n\"\"").unwrap().1, ["first", ""]);
        for input in ["", "a\tb\nc", "\"unterminated", "\"a\"suffix"] {
            assert!(parse(input).is_none(), "accepted {input:?}");
        }
    }

    #[test]
    fn rectangular_text_respects_quotes_limits_and_exact_dimensions() {
        let block = TableCellBlock {
            row: 0,
            column: 0,
            width: 2,
            height: 4,
            active: (Some(0), Some(0)),
        };
        let tile = block.text("\"a\tb\"\t\"c\"\"d\"\r\nz\t", None).unwrap();
        assert_eq!(
            parse(&tile).unwrap().1,
            ["a\tb", "c\"d", "z", "", "a\tb", "c\"d", "z", ""]
        );
        assert_eq!(
            block
                .text("x\ty\n1\t2\n3\t4\n5\t6", Some(TableFill::Down))
                .unwrap(),
            "x\ty\nx\ty\nx\ty"
        );
        assert_eq!(
            block.text("a\nb\nc\n\"\"", Some(TableFill::Right)).unwrap(),
            "a\nb\nc\n\"\""
        );
        for bad in ["", "a\tb\tc", "a\nb\nc", "a\tb\nc", "\"unterminated"] {
            assert!(block.text(bad, None).is_none());
        }
        assert!(
            block
                .text(&"x".repeat(MAX_CLIPBOARD_BYTES / 8 + 1), None)
                .is_none()
        );
    }

    #[test]
    fn batch_paste_invalidates_only_changed_rows_and_preserves_structure() {
        use crate::Property;
        use std::cell::Cell;

        let model = VecModel::from(vec![1, 2, 3]);
        let untouched = Property::default();
        let changed = Property::default();
        let stable_reads = Cell::new(0);
        let stable = || {
            untouched.get(|| {
                stable_reads.set(stable_reads.get() + 1);
                model.row(0).unwrap()
            })
        };
        let edited = || changed.get(|| model.row(1).unwrap());
        let structure = model.structure_stamp();
        let stamp = model.edit_stamp();
        assert_eq!((stable(), edited()), (1, 2));
        assert_eq!(
            paste_table_text(&model, stamp, 0, &[0], "1\n20", |_, _, _, next, text| {
                *next = text.parse().ok()?;
                Some(())
            }),
            Some(true),
        );
        assert_eq!(model.structure_stamp(), structure);
        assert_ne!(model.edit_stamp(), stamp);
        assert_eq!((stable(), edited()), (1, 20));
        assert_eq!(stable_reads.get(), 1);
    }
}
