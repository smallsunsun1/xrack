//! Level art and cross-marker checks. Invalid documents never expose a partial layer.
use crate::{character_count, parse_int, world::*};
use TileMarkerKind as Kind;
use TileStageIssue as Issue;
use std::collections::{HashMap, HashSet};
mod codec;
pub use codec::*;
pub const MAX_LAYERS: usize = 8;

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && character_count(id) <= 64
        && id.trim() == id
        && !id.contains([' ', '\t', '\r', '\n', '\0', '[', ']'])
}
pub fn valid_cell(frame: i64, t: i64) -> bool {
    (-1..=4095).contains(&frame) && (0..=7).contains(&t) && (frame >= 0 || t == 0)
}
pub fn check(size: i64, layers: StageLayers) -> Issue {
    if layers.layers.len() > MAX_LAYERS {
        return Issue::TooLarge;
    }
    let mut seen = HashSet::new();
    for l in &layers.layers {
        if !valid_id(&l.id)
            || l.frames.len() as i64 != size
            || (!l.transforms.is_empty() && l.transforms.len() as i64 != size)
        {
            return Issue::InvalidSection;
        }
        if !seen.insert(&l.id) {
            return Issue::DuplicateId;
        }
        if l.frames
            .iter()
            .enumerate()
            .any(|(i, &f)| !valid_cell(f, l.transforms.get(i).copied().unwrap_or(0)))
        {
            return Issue::InvalidCell;
        }
    }
    Issue::Valid
}
fn error(issue: Issue, line: i64) -> TileStageLayerDocument {
    TileStageLayerDocument {
        issue,
        line,
        ..Default::default()
    }
}
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split([' ', '\t']).filter(|s| !s.is_empty())
}
fn read_cell(word: &str) -> Option<(i64, i64)> {
    let (tile, t) = match word.split_once('@') {
        Some((f, t)) => (f, parse_int(t)?),
        None => (word, 0),
    };
    let frame = if tile == "." { -1 } else { parse_int(tile)? };
    valid_cell(frame, t).then_some((frame, t))
}
pub fn decode(columns: i64, size: i64, rows: StageRows) -> TileStageLayerDocument {
    use TileStageLayerPlane::*;
    let mut layers = Vec::<TileStageLayer>::new();
    let mut header = 0;
    for line in rows.lines {
        if line.text.starts_with("[layer") {
            if layers.last().is_some_and(|l| l.frames.len() as i64 != size) {
                return error(Issue::InvalidSection, header);
            }
            let mut w = words(&line.text);
            let (Some("[layer"), Some(id), Some(plane), None) =
                (w.next(), w.next(), w.next(), w.next())
            else {
                return error(Issue::InvalidSection, line.line);
            };
            let plane = match plane {
                "below]" => Below,
                "above]" => Above,
                _ => return error(Issue::InvalidSection, line.line),
            };
            if !valid_id(id) {
                return error(Issue::InvalidSection, line.line);
            }
            if layers.len() >= MAX_LAYERS {
                return error(Issue::TooLarge, line.line);
            }
            if layers.iter().any(|l| l.id == id) {
                return error(Issue::DuplicateId, line.line);
            }
            header = line.line;
            layers.push(TileStageLayer {
                id: id.into(),
                plane,
                ..Default::default()
            });
        } else {
            let Some(layer) = layers.last_mut() else {
                return error(Issue::InvalidSection, line.line);
            };
            if columns <= 0
                || layer.frames.len() as i64 >= size
                || words(&line.text).count() as i64 != columns
            {
                return error(Issue::InvalidSection, line.line);
            }
            for word in words(&line.text) {
                let Some((frame, t)) = read_cell(word) else {
                    return error(Issue::InvalidCell, line.line);
                };
                if t != 0 && layer.transforms.is_empty() {
                    layer.transforms.resize(layer.frames.len(), 0);
                }
                if t != 0 || !layer.transforms.is_empty() {
                    layer.transforms.push(t);
                }
                layer.frames.push(frame);
            }
        }
    }
    if layers.last().is_some_and(|l| l.frames.len() as i64 != size) {
        return error(Issue::InvalidSection, header);
    }
    TileStageLayerDocument {
        layers,
        ..Default::default()
    }
}

pub fn encode(columns: i64, layers: StageLayers) -> String {
    use std::fmt::Write;
    let Ok(cols) = usize::try_from(columns) else {
        return String::new();
    };
    if cols == 0 {
        return String::new();
    }
    let mut out = String::new();
    for layer in layers.layers {
        if !out.is_empty() {
            out.push('\n');
        }
        let side = if layer.plane == TileStageLayerPlane::Below {
            "below"
        } else {
            "above"
        };
        let _ = write!(out, "[layer {} {side}]", layer.id);
        for (i, frame) in layer.frames.into_iter().enumerate() {
            out.push(if i % cols == 0 { '\n' } else { ' ' });
            if frame < 0 {
                out.push('.');
                continue;
            }
            let _ = write!(out, "{frame}");
            if let Some(t) = layer.transforms.get(i).filter(|&&t| t != 0) {
                let _ = write!(out, "@{t}");
            }
        }
    }
    out
}

pub fn paint(size: i64, brush: TileStageLayerBrush, mut before: TileStageLayer) -> PaintResult {
    let p = brush.paint;
    let t = brush.transform;
    if !(1..=16384).contains(&size)
        || p.cells.len() as i64 > size
        || !(-1..=4095).contains(&p.frame)
        || !(0..=7).contains(&t)
        || p.cells.iter().any(|i| !(0..size).contains(i))
    {
        return Default::default();
    }
    if p.cells.is_empty() || (before.id.is_empty() && p.frame < 0) {
        return PaintResult {
            valid: true,
            ..Default::default()
        };
    }
    before.id = p.id;
    before.plane = p.plane;
    before.frames.resize(size as usize, -1);
    if !before.transforms.is_empty() || p.frame >= 0 && t != 0 {
        before.transforms.resize(size as usize, 0);
    }
    for i in p.cells {
        before.frames[i as usize] = p.frame;
        if let Some(v) = before.transforms.get_mut(i as usize) {
            *v = if p.frame < 0 { 0 } else { t };
        }
    }
    PaintResult {
        valid: true,
        changed: true,
        layer: before,
    }
}

fn check_special(markers: &[TileStageMarker], lines: &[TileMarkerLine]) -> TileStageLayerDocument {
    let mut ids = HashMap::new();
    let mut cells = HashMap::new();
    for m in markers {
        ids.entry(&m.id).or_insert(m);
        *cells.entry(m.cell).or_insert(0usize) += 1;
    }
    let mut portals = HashSet::new();
    let mut checkpoints = HashSet::new();
    for (index, m) in markers.iter().enumerate() {
        let target = ids.get(&m.tag);
        let issue = match m.kind {
            Kind::Portal
                if !portals.insert(m.cell)
                    || target.is_none_or(|t| {
                        t.id.is_empty()
                            || t.cell == m.cell
                            || !matches!(t.kind, Kind::Portal | Kind::Waypoint)
                    }) =>
            {
                Issue::InvalidPortal
            }
            Kind::Checkpoint if !checkpoints.insert(m.cell) => Issue::InvalidCheckpoint,
            Kind::Door if cells[&m.cell] != 1 => Issue::InvalidDoor,
            Kind::Switch if target.is_none_or(|t| t.id.is_empty() || t.kind != Kind::Door) => {
                Issue::InvalidSwitch
            }
            _ => continue,
        };
        return error(issue, lines.get(index).map_or(0, |r| r.line));
    }
    Default::default()
}
pub fn inputs(markers: StageMarkers, opened: StageMarkers) -> TileStageRouteInputs {
    route_inputs(&markers.markers, &opened.markers)
}
fn route_inputs(markers: &[TileStageMarker], opened: &[TileStageMarker]) -> TileStageRouteInputs {
    let open: HashSet<_> = opened.iter().map(|m| &m.id).collect();
    let mut ids = HashMap::new();
    for marker in markers {
        ids.entry(&marker.id).or_insert(marker.cell);
    }
    let mut result = TileStageRouteInputs::default();
    for m in markers {
        match m.kind {
            Kind::Door if !open.contains(&m.id) => result.doors.push(m.cell),
            Kind::Switch if !open.contains(&m.tag) => result
                .switches
                .extend([m.cell, ids.get(&m.tag).copied().unwrap_or(-1)]),
            _ => {}
        }
    }
    result
}
