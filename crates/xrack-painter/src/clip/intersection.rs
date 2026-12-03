//! Intersection of filled outlines in device space. Between vertices and
//! edge crossings, the order of all edges is fixed and each filled span
//! sweeps a trapezoid. Resolve each outline's winding in that order, then
//! intersect the spans before passing them to the pixel coverage rasterizer.

use std::collections::{BTreeMap, BTreeSet};

use super::{THIN_FILL_SPAN, mask::MaskOutline};
use crate::{FillRule, Path, geometry::Bounds};

// Limit the work of a mask containing very dense outlines or crossings.
const SWEEP_WORK: usize = THIN_FILL_SPAN as usize * 8;
const SAMPLED_WORK: usize = SWEEP_WORK * 8;
const SAMPLED_ROW_WORK: usize = SAMPLED_WORK / 16;
const MAX_SUBROWS: usize = 32;

struct Edge {
    top: f64,
    bottom: f64,
    x: f64,
    slope: f64,
    child: usize,
    winding: i32,
}

impl Edge {
    fn at(&self, y: f64) -> f64 {
        (y - self.top).mul_add(self.slope, self.x)
    }

    fn geometry_order(&self, other: &Self) -> std::cmp::Ordering {
        self.top
            .total_cmp(&other.top)
            .then_with(|| self.bottom.total_cmp(&other.bottom))
            .then_with(|| self.x.total_cmp(&other.x))
            .then_with(|| self.slope.total_cmp(&other.slope))
            .then_with(|| self.child.cmp(&other.child))
    }
}

struct Child {
    group: usize,
    rule: FillRule,
}

pub(super) fn append_contour(path: &mut Path, contour: &[[f32; 2]]) {
    let Some((&[x, y], rest)) = contour.split_first() else {
        return;
    };
    path.move_to(x, y);
    for &[x, y] in rest {
        path.line_to(x, y);
    }
    path.close();
}

pub(super) fn intersect(
    rule: FillRule,
    subject: &[Vec<[f32; 2]>],
    clips: &[MaskOutline],
    bounds: Bounds,
) -> Option<Path> {
    let children = std::iter::once((0, rule, subject)).chain(clips.iter().enumerate().flat_map(
        |(index, clip)| {
            clip.children
                .iter()
                .map(move |(rule, contours)| (index + 1, *rule, contours.as_slice()))
        },
    ));
    let mut outline = Path::new();
    sweep(children, clips.len() + 1, bounds, |trapezoid| {
        append_contour(&mut outline, &trapezoid);
    })?;
    Some(outline)
}

/// Emit disjoint trapezoids. Fill children independently, take their union
/// within each group, and emit only the intersection of all groups.
pub(super) fn sweep<'a>(
    children: impl Iterator<Item = (usize, FillRule, &'a [Vec<[f32; 2]>])>,
    groups: usize,
    bounds: Bounds,
    mut emit: impl FnMut([[f32; 2]; 4]),
) -> Option<()> {
    let [top, bottom] = [f64::from(bounds.miny), f64::from(bounds.maxy)];
    if !(top.is_finite() && bottom.is_finite() && top < bottom) {
        return Some(());
    }
    let mut budget = SWEEP_WORK;
    let (edges, rules) = prepare_edges(children, top, bottom, false, &mut budget)?;
    let events = boundaries(&edges, &mut budget)?;
    sweep_bands(
        &edges,
        &rules,
        groups,
        &events,
        &mut budget,
        |left, right, top, bottom| {
            emit([
                [left.at(top) as f32, top as f32],
                [right.at(top) as f32, top as f32],
                [right.at(bottom) as f32, bottom as f32],
                [left.at(bottom) as f32, bottom as f32],
            ]);
        },
    )
}

/// Integrate horizontal filled spans at subrow midpoints when the exact
/// crossing sweep exceeds its budget. Each visible row gets its own
/// sampling budget and writes straight into the mask.
pub(super) fn rasterize_sampled<'a>(
    children: impl Iterator<Item = (usize, FillRule, &'a [Vec<[f32; 2]>])>,
    groups: usize,
    size: [usize; 2],
    transposed: bool,
    mask: &mut [u8],
) -> Option<()> {
    let [width, height] = if transposed { [size[1], size[0]] } else { size };
    if width == 0 || height == 0 {
        return Some(());
    }
    let mut budget = SAMPLED_WORK;
    let (edges, rules) = prepare_edges(children, 0.0, height as f64, transposed, &mut budget)?;
    let Some(first) = edges.first() else {
        return Some(());
    };
    let top = first.top.floor() as usize;
    let bottom = edges
        .iter()
        .fold(first.bottom, |bottom, edge| bottom.max(edge.bottom))
        .ceil() as usize;
    let row_budget = (budget / (bottom - top).max(1)).max(SAMPLED_ROW_WORK);
    let mut sweep = Sweep {
        children: &rules,
        winding: vec![0; rules.len()],
        filled: vec![0; groups],
    };
    let mut pending = edges.iter().peekable();
    let mut active = Vec::<&Edge>::new();
    let mut ordered = Vec::<&Edge>::new();
    let mut events = Vec::new();
    let mut area = vec![0.0_f64; width + 2];

    for y in top..bottom {
        let y0 = y as f64;
        let y1 = y0 + 1.0;
        active.retain(|edge| edge.bottom > y0);
        while pending.peek().is_some_and(|edge| edge.top < y1) {
            active.extend(pending.next());
        }
        if active.is_empty() {
            continue;
        }
        let top = active
            .iter()
            .fold(y1, |top, edge| top.min(edge.top))
            .max(y0);
        let bottom = active
            .iter()
            .fold(y0, |bottom, edge| bottom.max(edge.bottom))
            .min(y1);

        let sort_work = active
            .len()
            .saturating_mul(active.len().ilog2() as usize + 1);
        let bands = (row_budget / sort_work).clamp(1, MAX_SUBROWS);
        sample_bands(&active, top, bottom, bands, &mut events);
        area.fill(0.0);
        ordered.clear();
        let mut row_edges = active.iter().copied().peekable();
        for slab in events.windows(2) {
            let y = slab[0].midpoint(slab[1]);
            let weight = slab[1] - slab[0];
            ordered.retain(|edge| edge.bottom > y);
            while row_edges.peek().is_some_and(|edge| edge.top <= y) {
                ordered.extend(row_edges.next().filter(|edge| edge.bottom > y));
            }
            ordered.sort_unstable_by(|a, b| a.at(y).total_cmp(&b.at(y)));
            sweep.spans(&ordered, y, |left, right| {
                accumulate_span(&mut area, width, left.at(y), right.at(y), weight);
            });
        }
        let mut coverage = 0.0;
        let (start, stride) = if transposed {
            (y, height)
        } else {
            (y * width, 1)
        };
        for (x, delta) in area[..width].iter().enumerate() {
            coverage += delta;
            mask[start + x * stride] = (coverage.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    Some(())
}

fn sample_bands(edges: &[&Edge], top: f64, bottom: f64, bands: usize, events: &mut Vec<f64>) {
    events.clear();
    events.extend([top, bottom]);
    for y in edges.iter().flat_map(|edge| [edge.top, edge.bottom]) {
        if top < y && y < bottom {
            events.push(y);
        }
    }
    events.sort_unstable_by(f64::total_cmp);
    events.dedup();
    // Vertices are on the mask's subpixel grid and mark actual changes in
    // the active edges. The budget controls only extra regular samples.
    let regular = (bands + 2).saturating_sub(events.len()).max(1);
    let regular = 1 << regular.ilog2();
    for i in 1..regular {
        events.push((bottom - top).mul_add(i as f64 / regular as f64, top));
    }
    events.sort_unstable_by(f64::total_cmp);
    events.dedup();
}

/// Add a span to the scanline as coverage differences. A prefix sum then
/// fills its interior pixels without walking each of them per subrow.
fn accumulate_span(area: &mut [f64], width: usize, left: f64, right: f64, weight: f64) {
    let left = left.max(0.0);
    let right = right.min(width as f64);
    if left >= right {
        return;
    }
    let first = left.floor() as usize;
    let last = right.floor() as usize;
    if first == last {
        let coverage = (right - left) * weight;
        area[first] += coverage;
        area[first + 1] -= coverage;
    } else {
        let head = (first as f64 + 1.0 - left) * weight;
        let tail = (right - last as f64) * weight;
        area[first] += head;
        area[first + 1] += weight - head;
        area[last] += tail - weight;
        area[last + 1] -= tail;
    }
}

fn prepare_edges<'a>(
    children: impl Iterator<Item = (usize, FillRule, &'a [Vec<[f32; 2]>])>,
    top: f64,
    bottom: f64,
    swap_axes: bool,
    budget: &mut usize,
) -> Option<(Vec<Edge>, Vec<Child>)> {
    let mut edges = Vec::new();
    let mut rules = Vec::new();
    for (group, rule, contours) in children {
        add_edges(
            &mut edges,
            contours,
            rules.len(),
            top,
            bottom,
            swap_axes,
            budget,
        )?;
        rules.push(Child { group, rule });
    }
    // Coincident edges change winding together. Collapse them within one
    // child so duplicated contours do not create crossing candidates.
    edges.sort_unstable_by(Edge::geometry_order);
    edges.dedup_by(|later, earlier| {
        if later.geometry_order(earlier).is_eq() {
            earlier.winding += later.winding;
            true
        } else {
            false
        }
    });
    edges.retain(|edge| match rules[edge.child].rule {
        FillRule::NonZero => edge.winding != 0,
        FillRule::EvenOdd => edge.winding & 1 != 0,
    });
    Some((edges, rules))
}

fn sweep_bands(
    edges: &[Edge],
    rules: &[Child],
    groups: usize,
    events: &[f64],
    budget: &mut usize,
    mut emit: impl FnMut(&Edge, &Edge, f64, f64),
) -> Option<()> {
    let mut active = Vec::<&Edge>::new();
    let mut first = 0;
    let mut sweep = Sweep {
        children: rules,
        winding: vec![0; rules.len()],
        filled: vec![0; groups],
    };
    for slab in events.windows(2) {
        let (top, bottom) = (slab[0], slab[1]);
        let middle = top.midpoint(bottom);
        active.retain(|edge| edge.bottom > middle);
        let start = first;
        while let Some(edge) = edges.get(first).filter(|edge| edge.top <= middle) {
            if edge.bottom > middle {
                active.push(edge);
            }
            first += 1;
        }
        if active.is_empty() {
            continue;
        }
        let sort_work = active
            .len()
            .saturating_mul(active.len().ilog2() as usize + 1);
        *budget = budget.checked_sub(sort_work + first - start)?;
        active.sort_unstable_by(|a, b| a.at(middle).total_cmp(&b.at(middle)));
        sweep.spans(&active, middle, |left, right| {
            emit(left, right, top, bottom)
        });
    }
    Some(())
}

fn add_edges(
    edges: &mut Vec<Edge>,
    contours: &[Vec<[f32; 2]>],
    child: usize,
    top: f64,
    bottom: f64,
    swap_axes: bool,
    budget: &mut usize,
) -> Option<()> {
    for contour in contours {
        *budget = budget.checked_sub(contour.len())?;
        for (&a, &b) in contour.iter().zip(contour.iter().cycle().skip(1)) {
            let [a, b] = if swap_axes {
                [[a[1], a[0]], [b[1], b[0]]]
            } else {
                [a, b]
            };
            if a[1] == b[1] || !a.into_iter().chain(b).all(f32::is_finite) {
                continue;
            }
            let (a, b, winding) = if a[1] < b[1] { (a, b, 1) } else { (b, a, -1) };
            let [x0, y0] = a.map(f64::from);
            let [x1, y1] = b.map(f64::from);
            let (start, end) = (top.max(y0), bottom.min(y1));
            if start < end {
                let slope = if x0 == x1 { 0.0 } else { (x1 - x0) / (y1 - y0) };
                edges.push(Edge {
                    top: start,
                    bottom: end,
                    x: (start - y0).mul_add(slope, x0),
                    slope,
                    child,
                    winding,
                });
            }
        }
    }
    Some(())
}

#[derive(Clone, Copy)]
struct Span {
    start: f64,
    end: f64,
    edge: usize,
}

struct SpanOrder {
    starts: Vec<Span>,
    ends: Vec<Span>,
    overlaps: usize,
}

impl SpanOrder {
    fn new(edges: &[Edge], interval: impl Fn(&Edge) -> [f64; 2]) -> Self {
        let mut starts: Vec<_> = edges
            .iter()
            .enumerate()
            .map(|(edge, shape)| {
                let [a, b] = interval(shape);
                Span {
                    start: a.min(b),
                    end: a.max(b),
                    edge,
                }
            })
            .collect();
        starts.sort_unstable_by(|a, b| a.start.total_cmp(&b.start));
        let mut ends = starts.clone();
        ends.sort_unstable_by(|a, b| a.end.total_cmp(&b.end));
        let mut expired = 0;
        let mut overlaps = 0usize;
        for (index, span) in starts.iter().enumerate() {
            while ends
                .get(expired)
                .is_some_and(|other| other.end <= span.start)
            {
                expired += 1;
            }
            overlaps = overlaps.saturating_add(index.saturating_sub(expired));
        }
        Self {
            starts,
            ends,
            overlaps,
        }
    }
}

fn boundaries(edges: &[Edge], budget: &mut usize) -> Option<Vec<f64>> {
    let mut events: Vec<_> = edges
        .iter()
        .flat_map(|edge| [edge.top, edge.bottom])
        .collect();
    if !edges.windows(2).all(|pair| pair[0].slope == pair[1].slope) {
        crossing_events(edges, &mut events, budget)?;
    }
    events.sort_unstable_by(f64::total_cmp);
    events.dedup();
    Some(events)
}

fn crossing_events(edges: &[Edge], events: &mut Vec<f64>, budget: &mut usize) -> Option<()> {
    // A crossing in both edges' interiors requires overlapping projections
    // on both axes. Sweep along the axis with fewer overlapping spans.
    let horizontal = SpanOrder::new(edges, |edge| [edge.x, edge.at(edge.bottom)]);
    let vertical = SpanOrder::new(edges, |edge| [edge.top, edge.bottom]);
    let SpanOrder { starts, ends, .. } = if horizontal.overlaps < vertical.overlaps {
        horizontal
    } else {
        vertical
    };
    let mut active = BTreeMap::<u64, BTreeSet<usize>>::new();
    let mut expired = 0;
    for span in starts {
        while let Some(other) = ends.get(expired).filter(|other| other.end <= span.start) {
            let slope = edges[other.edge].slope.to_bits();
            if let Some(group) = active.get_mut(&slope) {
                group.remove(&other.edge);
                if group.is_empty() {
                    active.remove(&slope);
                }
            }
            expired += 1;
        }
        let edge = &edges[span.edge];
        let slope = edge.slope.to_bits();
        for (_, group) in active.iter().filter(|(key, _)| **key != slope) {
            *budget = budget.checked_sub(group.len())?;
            for &index in group {
                let other = &edges[index];
                let top = edge.top.max(other.top);
                let bottom = edge.bottom.min(other.bottom);
                if top < bottom {
                    let y = top + (other.at(top) - edge.at(top)) / (edge.slope - other.slope);
                    if y > top && y < bottom {
                        events.push(y);
                    }
                }
            }
        }
        // A vertical edge has zero span in X. Check it against edges that
        // pass through its X coordinate without leaving it in the active set.
        if span.start < span.end {
            active.entry(slope).or_default().insert(span.edge);
        }
    }
    Some(())
}

struct Sweep<'a> {
    children: &'a [Child],
    winding: Vec<i32>,
    filled: Vec<usize>,
}

impl Sweep<'_> {
    fn spans(&mut self, edges: &[&Edge], y: f64, mut emit: impl FnMut(&Edge, &Edge)) {
        self.winding.fill(0);
        self.filled.fill(0);
        let mut groups = 0;
        let mut left: Option<&Edge> = None;
        for &edge in edges {
            let child = &self.children[edge.child];
            let winding = &mut self.winding[edge.child];
            let contains = |w| match child.rule {
                FillRule::NonZero => w != 0,
                FillRule::EvenOdd => w & 1 != 0,
            };
            let before = contains(*winding);
            *winding += edge.winding;
            let after = contains(*winding);
            if before == after {
                continue;
            }
            let filled = &mut self.filled[child.group];
            if after {
                let first = *filled == 0;
                groups += usize::from(first);
                *filled += 1;
                if first && groups == self.filled.len() {
                    left = Some(edge);
                }
            } else {
                *filled -= 1;
                if *filled == 0 {
                    groups -= 1;
                    if let Some(left) = left.take()
                        && left.at(y) < edge.at(y)
                    {
                        emit(left, edge);
                    }
                }
            }
        }
    }
}
