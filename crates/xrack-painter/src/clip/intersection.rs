//! Intersection of filled outlines in device space. Between vertices and
//! edge crossings, the order of all edges is fixed and each filled span
//! sweeps a trapezoid. Resolve each outline's winding in that order, then
//! intersect the spans before passing them to the pixel coverage rasterizer.

use super::{THIN_FILL_SPAN, mask::MaskOutline};
use crate::{FillRule, Path, geometry::Bounds};

// Limit the work of a mask containing very dense outlines or crossings.
// The caller retains its ordinary mask path when exact integration is too costly.
const SWEEP_WORK: usize = THIN_FILL_SPAN as usize * 8;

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
    let [top, bottom] = [f64::from(bounds.miny), f64::from(bounds.maxy)];
    if !(top.is_finite() && bottom.is_finite() && top < bottom) {
        return Some(Path::new());
    }
    let mut edges = Vec::new();
    let mut children = vec![Child { group: 0, rule }];
    let mut budget = SWEEP_WORK;
    add_edges(&mut edges, subject, 0, top, bottom, &mut budget)?;
    for (index, clip) in clips.iter().enumerate() {
        for (rule, contours) in &clip.children {
            add_edges(
                &mut edges,
                contours,
                children.len(),
                top,
                bottom,
                &mut budget,
            )?;
            children.push(Child {
                group: index + 1,
                rule: *rule,
            });
        }
    }
    edges.sort_unstable_by(|a, b| a.top.total_cmp(&b.top));
    let events = boundaries(&edges, &mut budget)?;
    let mut active = Vec::<&Edge>::new();
    let mut first = 0;
    let mut sweep = Sweep {
        children: &children,
        winding: vec![0; children.len()],
        filled: vec![0; clips.len() + 1],
    };
    let mut outline = Path::new();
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
        budget = budget.checked_sub(sort_work + first - start)?;
        active.sort_unstable_by(|a, b| a.at(middle).total_cmp(&b.at(middle)));
        sweep.emit(&mut outline, &active, top, bottom);
    }
    Some(outline)
}

fn add_edges(
    edges: &mut Vec<Edge>,
    contours: &[Vec<[f32; 2]>],
    child: usize,
    top: f64,
    bottom: f64,
    budget: &mut usize,
) -> Option<()> {
    for contour in contours {
        *budget = budget.checked_sub(contour.len())?;
        for (&a, &b) in contour.iter().zip(contour.iter().cycle().skip(1)) {
            if a[1] == b[1] || !a.into_iter().chain(b).all(f32::is_finite) {
                continue;
            }
            let (a, b, winding) = if a[1] < b[1] { (a, b, 1) } else { (b, a, -1) };
            let [x0, y0] = a.map(f64::from);
            let [x1, y1] = b.map(f64::from);
            let (start, end) = (top.max(y0), bottom.min(y1));
            if start < end {
                let slope = (x1 - x0) / (y1 - y0);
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

fn boundaries(edges: &[Edge], budget: &mut usize) -> Option<Vec<f64>> {
    let mut events = Vec::new();
    let mut active = Vec::<&Edge>::new();
    for edge in edges {
        events.extend([edge.top, edge.bottom]);
        active.retain(|other| other.bottom > edge.top);
        *budget = budget.checked_sub(active.len())?;
        for other in &active {
            let slope = edge.slope - other.slope;
            if slope != 0.0 {
                let y = edge.top + (other.at(edge.top) - edge.x) / slope;
                if y > edge.top && y < edge.bottom.min(other.bottom) {
                    events.push(y);
                }
            }
        }
        active.push(edge);
    }
    events.sort_unstable_by(f64::total_cmp);
    events.dedup();
    Some(events)
}

struct Sweep<'a> {
    children: &'a [Child],
    winding: Vec<i32>,
    filled: Vec<usize>,
}

impl Sweep<'_> {
    fn emit(&mut self, path: &mut Path, edges: &[&Edge], top: f64, bottom: f64) {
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
                        && left.at(top.midpoint(bottom)) < edge.at(top.midpoint(bottom))
                    {
                        append_contour(
                            path,
                            &[
                                [left.at(top) as f32, top as f32],
                                [edge.at(top) as f32, top as f32],
                                [edge.at(bottom) as f32, bottom as f32],
                                [left.at(bottom) as f32, bottom as f32],
                            ],
                        );
                    }
                }
            }
        }
    }
}
