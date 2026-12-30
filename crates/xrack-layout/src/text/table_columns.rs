//! Intrinsic and preferred column sizes. Measure from all anchors before
//! wrapping so later rows cannot alter a previously laid out line.
use super::table_grid::Cell;
use std::ops::Range;
use xrack_runtime::{StyledParagraph, StyledText, TextWrap};

pub(super) fn cell_lines(
    text: &str,
    range: Range<usize>,
) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut start = range.start;
    text[range.clone()]
        .split(['\u{2028}', '\u{2029}'])
        .map(move |s| {
            let end = start + s.len();
            let next = start..end;
            start = end + 3;
            next
        })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn measure(
    document: &StyledText,
    table: &[StyledParagraph],
    available: f32,
    size: f32,
    wrap: TextWrap,
    advance: &impl Fn(Range<usize>) -> f32,
    children: &std::collections::BTreeMap<usize, (f32, f32)>,
    cells: &mut Vec<Cell>,
) -> (f32, f32) {
    let Some(first) = table.first().and_then(|p| p.style.cell) else {
        return (0., 0.);
    };
    let grid = first.table;
    let spacing = grid.gap();
    let n = first.columns as usize;
    let spaces = (n - 1) as f32 * spacing;
    let target = grid.width.preferred(available);
    let constraint = target.unwrap_or(available);
    let start = cells.len();
    let mut minimum = vec![size * 2.5; n];
    let mut desired = minimum.clone();
    let mut specified = vec![None; n];
    let mut spanning = Vec::new();
    for p in table {
        let Some(meta) = p.style.cell else {
            return (0., 0.);
        };
        let pad = grid.padding.map_or((size * 0.42).max(1.), |x| x.pixels());
        let vertical = grid.padding.map_or((size * 0.23).max(1.), |x| x.pixels());
        let mut edges = meta
            .format
            .padding
            .map_or([vertical, pad, vertical, pad], |v| v.map(|x| x.pixels()));
        for (inset, edge) in edges.iter_mut().zip(meta.resolved_borders()) {
            *inset = inset.max(edge.pixels());
        }
        let span = usize::from(meta.column_span);
        let col = usize::from(meta.column);
        let space =
            edges[1] + edges[3] + super::paragraph_layout::Insets::at(document, p.start).total();
        let mut unbreakable = 0.0f32;
        let mut line_width = 0.0f32;
        for range in cell_lines(document.text(), p.start..p.end).filter(|r| !r.is_empty()) {
            let start = range.start;
            let width = advance(range);
            line_width = line_width.max(width);
            if document.paragraph_style_at(start).no_wrap {
                unbreakable = unbreakable.max(width);
            }
        }
        let objects = document
            .images_in(p.start..p.end)
            .iter()
            .map(|i| i.image.width())
            .fold(0., f32::max);
        let max_face = document
            .spans(p.start..p.end)
            .filter_map(|(_, s, _)| {
                s.font_size
                    .map(|v| v.pixels())
                    .or_else(|| s.font_scale.map(|v| v.factor() * size))
            })
            .fold(size, f32::max);
        let hard = if wrap == TextWrap::NoWrap {
            line_width
        } else {
            objects.max(unbreakable).max(line_width.min(max_face))
        };
        let (child_min, child_width) = children.get(&p.start).copied().unwrap_or_default();
        let floor = hard.max(child_min) + space;
        let natural = line_width.max(child_width) + space;
        let preferred = meta.format.width.preferred(constraint);
        if span == 1 {
            minimum[col] = minimum[col].max(floor);
            desired[col] = desired[col].max(natural);
            if let Some(value) = preferred {
                specified[col] = Some(specified[col].unwrap_or(0.0f32).max(value));
            }
        } else {
            spanning.push((col..col + span, floor, preferred.unwrap_or(natural)));
        }
        cells.push(Cell::new(p, meta, edges));
    }
    for (columns, floor, ideal) in spanning {
        let gutter = (columns.len() - 1) as f32 * spacing;
        for (set, required) in [(&mut minimum, floor), (&mut desired, ideal)] {
            let values = &mut set[columns.clone()];
            let extra =
                (required - gutter - values.iter().sum::<f32>()).max(0.) / values.len() as f32;
            for w in values {
                *w += extra;
            }
        }
    }
    for i in 0..n {
        desired[i] = specified[i].unwrap_or(desired[i]).max(minimum[i]);
    }
    let natural = desired.iter().sum::<f32>();
    let floor = minimum.iter().sum::<f32>();
    let fixed = target.is_some() || specified.iter().any(Option::is_some);
    let goal = if !constraint.is_finite() || constraint >= f32::MAX {
        natural
    } else if fixed {
        (constraint - spaces).max(floor)
    } else {
        natural.min(constraint - spaces).max(floor)
    };
    // First shrink auto columns. If necessary, relax preferred widths as
    // well. Never shrink below the widest indivisible object in the track.
    let mut reduce = (natural - goal).max(0.);
    for pinned in [false, true] {
        let flexible = (0..n)
            .filter(|i| specified[*i].is_some() == pinned)
            .map(|i| desired[i] - minimum[i])
            .sum::<f32>();
        if flexible <= 0. || reduce <= 0. {
            continue;
        }
        let share = (reduce / flexible).min(1.);
        for i in 0..n {
            if specified[i].is_some() == pinned {
                desired[i] -= (desired[i] - minimum[i]) * share;
            }
        }
        reduce = (reduce - flexible).max(0.);
    }
    if goal > natural {
        let auto = specified.iter().filter(|n| n.is_none()).count();
        for i in 0..n {
            if auto == 0 {
                desired[i] += (goal - natural) / n as f32;
            } else if specified[i].is_none() {
                desired[i] += (goal - natural) / auto as f32;
            }
        }
    }
    let mut positions = Vec::with_capacity(n + 1);
    let mut x = 0.;
    for w in desired {
        positions.push(x);
        x += w + spacing;
    }
    positions.push(x);
    for cell in &mut cells[start..] {
        let col = cell.meta.column as usize;
        cell.rect.x = positions[col];
        cell.rect.width =
            (positions[col + cell.meta.column_span as usize] - positions[col] - spacing).max(1.);
        cell.table_width = x - spacing;
    }
    let min = target
        .unwrap_or_default()
        .min(available)
        .max(floor + spaces);
    (min, (x - spacing).max(min))
}
