use super::*;
use crate::{TileCells::Slice, check_stage_route, find_linked_tile_path};
use TileLevelIssue as MapIssue;
use std::fmt::Write;

pub fn token(value: String) -> bool {
    valid_token(&value)
}
fn valid_token(s: &str) -> bool {
    character_count(s) <= 64 && s.trim() == s && !s.contains([' ', '\t', '\n', '\r', '\0'])
}

const KINDS: [(&str, Kind); 8] = [
    ("spawn", Kind::Spawn),
    ("pickup", Kind::Pickup),
    ("trigger", Kind::Trigger),
    ("waypoint", Kind::Waypoint),
    ("portal", Kind::Portal),
    ("checkpoint", Kind::Checkpoint),
    ("door", Kind::Door),
    ("switch", Kind::Switch),
];
fn spelling(kind: Kind) -> &'static str {
    KINDS.iter().find(|(_, k)| *k == kind).map_or("", |v| v.0)
}
fn kind(token: &str) -> Kind {
    KINDS
        .iter()
        .find(|(s, _)| *s == token)
        .map_or(Kind::Unknown, |v| v.1)
}

fn check_marker(level: &TileLevel, m: &TileStageMarker) -> Issue {
    if m.id.is_empty() || !valid_token(&m.id) || !valid_token(&m.tag) {
        return Issue::InvalidMarker;
    }
    if m.kind == Kind::Unknown {
        return Issue::UnknownKind;
    }
    let Some(&cell) = usize::try_from(m.cell)
        .ok()
        .and_then(|i| level.cells.get(i))
        .filter(|&&x| x >= 0)
    else {
        return Issue::InvalidCell;
    };
    if m.kind == Kind::Door && (m.cell == level.entrance || m.cell == level.exit) {
        return Issue::InvalidDoor;
    }
    if cell != 0 {
        Issue::WallCell
    } else {
        Issue::Valid
    }
}

fn validate(stage: &TileStage, limit: i64, lines: &[TileMarkerLine]) -> (Issue, i64) {
    if stage.markers.len() as i64 > limit.clamp(0, 1024) {
        return (Issue::TooLarge, 0);
    }
    let mut ids = HashSet::new();
    for (i, m) in stage.markers.iter().enumerate() {
        let mut issue = check_marker(&stage.level, m);
        if issue == Issue::Valid && !ids.insert(&m.id) {
            issue = Issue::DuplicateId;
        }
        if issue != Issue::Valid {
            return (issue, lines.get(i).map_or(0, |line| line.line));
        }
    }
    let result = check_special(&stage.markers, lines);
    (result.issue, result.line)
}

pub fn validate_markers(stage: TileStage, limit: i64) -> Issue {
    validate(&stage, limit, &[]).0
}

pub fn portals(stage: TileStage, limit: i64) -> Vec<i64> {
    portal_cells(&stage, limit)
}
fn portal_cells(stage: &TileStage, limit: i64) -> Vec<i64> {
    let count = stage.level.cells.len();
    let mut result = Vec::new();
    if count as i64 > limit.clamp(1, 4096) {
        return result;
    }
    let mut ids = HashMap::new();
    for m in &stage.markers {
        ids.entry(&m.id).or_insert(m);
    }
    for m in &stage.markers {
        if m.kind == Kind::Portal
            && check_marker(&stage.level, m) == Issue::Valid
            && let Some(t) = ids.get(&m.tag)
            && valid_destination(m, t)
            && check_marker(&stage.level, t) == Issue::Valid
        {
            if result.is_empty() {
                result.resize(count, -1);
            }
            let value = &mut result[m.cell as usize];
            if *value == -1 {
                *value = t.cell;
            }
        }
    }
    result
}

pub fn route_status(stage: TileStage, limit: i64) -> i64 {
    status(&stage, limit)
}
fn status(stage: &TileStage, limit: i64) -> i64 {
    let l = &stage.level;
    let links = portal_cells(stage, limit);
    let data = route_inputs(&stage.markers, &[]);
    let pair = [l.entrance, l.exit];
    if data.doors.is_empty() && data.switches.is_empty() {
        i64::from(
            !find_linked_tile_path(
                Slice(&l.cells),
                l.columns,
                pair,
                Slice(&[1]),
                Slice(&links),
                Slice(&[]),
                false,
            )
            .is_empty(),
        )
    } else {
        check_stage_route(
            Slice(&l.cells),
            l.columns,
            pair,
            Slice(&links),
            Slice(&data.doors),
            Slice(&data.switches),
        )
    }
}

fn parse_marker(text: &str, level: &TileLevel) -> Result<TileStageMarker, Issue> {
    let mut it = words(text);
    let (Some(ty), Some(id), Some(x), Some(y)) = (it.next(), it.next(), it.next(), it.next())
    else {
        return Err(Issue::InvalidMarker);
    };
    let tag = it.next().unwrap_or_default();
    if it.next().is_some() {
        return Err(Issue::InvalidMarker);
    }
    let col = parse_int(x).ok_or(Issue::InvalidCell)?;
    let row = parse_int(y).ok_or(Issue::InvalidCell)?;
    if !(0..level.columns).contains(&col)
        || !(0..level.cells.len() as i64 / level.columns).contains(&row)
    {
        return Err(Issue::InvalidCell);
    }
    Ok(TileStageMarker {
        id: id.into(),
        kind: kind(ty),
        cell: row * level.columns + col,
        tag: tag.into(),
    })
}
fn invalid(issue: Issue, map_issue: MapIssue, line: i64) -> TileStageDocument {
    TileStageDocument {
        issue,
        map_issue,
        line,
        ..Default::default()
    }
}

pub fn decode_stage(text: String, settings: StageSettings) -> TileStageDocument {
    let limit = settings.cells.clamp(1, 4096);
    let max = settings.markers.clamp(0, 1024);
    let mut map = Vec::new();
    let mut markers = Vec::new();
    let mut layers = Vec::new();
    let mut section = false;
    let mut fault = None;
    if character_count(&text) > limit * 64 + max * 192 + 1024 {
        fault = Some((Issue::TooLarge, 0));
    } else {
        for (i, row) in text.split('\n').enumerate() {
            let line = i as i64 + 1;
            let row = row.trim();
            if row.starts_with("//") {
                continue;
            }
            if !layers.is_empty() || row.starts_with("[layer") {
                if !row.is_empty() {
                    layers.push(TileMarkerLine {
                        text: row.into(),
                        line,
                    });
                }
            } else if row == "[markers]" {
                if section {
                    fault = Some((Issue::InvalidSection, line));
                    break;
                }
                section = true;
            } else if section {
                if !row.is_empty() {
                    if markers.len() as i64 >= max {
                        fault = Some((Issue::TooLarge, line));
                        break;
                    }
                    markers.push(TileMarkerLine {
                        text: row.into(),
                        line,
                    });
                }
            } else {
                map.push(row);
            }
        }
    }
    let terrain = super::super::level::decode(map.join("\n"), limit, false);
    if let Some((issue, line)) = fault {
        return invalid(issue, terrain.issue, line);
    }
    if terrain.issue != MapIssue::Valid {
        return invalid(Issue::InvalidMap, terrain.issue, 0);
    }
    let mut stage = TileStage {
        level: terrain.level,
        markers: Vec::with_capacity(markers.len()),
    };
    let mut seen = HashSet::new();
    for row in &markers {
        let marker = match parse_marker(&row.text, &stage.level) {
            Ok(m) => m,
            Err(issue) => return invalid(issue, MapIssue::Valid, row.line),
        };
        let issue = check_marker(&stage.level, &marker);
        if issue != Issue::Valid {
            return invalid(issue, MapIssue::Valid, row.line);
        }
        if !seen.insert(marker.id.clone()) {
            return invalid(Issue::DuplicateId, MapIssue::Valid, row.line);
        }
        stage.markers.push(marker);
    }
    let special = check_special(&stage.markers, &markers);
    if special.issue != Issue::Valid {
        return invalid(special.issue, MapIssue::Valid, special.line);
    }
    if settings.require_route && !matches!(status(&stage, limit), 1 | -1) {
        return invalid(Issue::InvalidMap, MapIssue::Unreachable, 0);
    }
    let art = decode(
        stage.level.columns,
        stage.level.cells.len() as i64,
        StageRows { lines: layers },
    );
    if art.issue != Issue::Valid {
        return invalid(art.issue, MapIssue::Valid, art.line);
    }
    TileStageDocument {
        stage,
        layers: art.layers,
        ..Default::default()
    }
}

pub fn encode_stage(stage: TileStage, settings: StageSettings) -> String {
    if validate(&stage, settings.markers, &[]).0 != Issue::Valid {
        return String::new();
    }
    let columns = stage.level.columns;
    if columns <= 0 || settings.require_route && !matches!(status(&stage, settings.cells), 1 | -1) {
        return String::new();
    }
    let mut text = super::super::level::encode(stage.level, settings.cells.clamp(1, 4096), false);
    if text.is_empty() || stage.markers.is_empty() {
        return text;
    }
    text.push_str("\n[markers]");
    for m in stage.markers {
        let _ = write!(
            text,
            "\n{} {} {} {}",
            spelling(m.kind),
            m.id,
            m.cell % columns,
            m.cell / columns
        );
        if !m.tag.is_empty() {
            text.push(' ');
            text.push_str(&m.tag);
        }
    }
    text
}

pub fn marker_kind(name: String) -> Kind {
    kind(&name)
}
pub fn marker_spelling(kind: Kind) -> String {
    spelling(kind).to_owned()
}
pub fn marker_issue(level: TileLevel, marker: TileStageMarker) -> Issue {
    check_marker(&level, &marker)
}

fn valid_destination(source: &TileStageMarker, target: &TileStageMarker) -> bool {
    source.kind == Kind::Portal
        && !target.id.is_empty()
        && source.cell != target.cell
        && matches!(target.kind, Kind::Portal | Kind::Waypoint)
}

pub fn destination(markers: StageMarkers, source: TileStageMarker) -> TileStageMarker {
    markers
        .markers
        .into_iter()
        .find(|m| m.id == source.tag)
        .filter(|target| valid_destination(&source, target))
        .unwrap_or_default()
}

pub fn portal_at(stage: TileStage, cell: i64) -> TileStagePortal {
    let mut ids = HashMap::new();
    for m in &stage.markers {
        ids.entry(&m.id).or_insert(m);
    }
    for m in &stage.markers {
        if m.cell == cell
            && m.kind == Kind::Portal
            && check_marker(&stage.level, m) == Issue::Valid
            && let Some(&t) = ids.get(&m.tag)
            && valid_destination(m, t)
            && check_marker(&stage.level, t) == Issue::Valid
        {
            return TileStagePortal {
                found: true,
                source: m.clone(),
                destination: t.clone(),
            };
        }
    }
    TileStagePortal::default()
}

pub fn project(mut stage: TileStage, opened: StageMarkers) -> TileStage {
    let open: HashSet<_> = opened.markers.into_iter().map(|m| m.id).collect();
    stage.markers.retain(|m| match m.kind {
        Kind::Switch => false,
        Kind::Door => {
            if !open.contains(&m.id)
                && let Ok(i) = usize::try_from(m.cell)
                && let Some(cell) = stage.level.cells.get_mut(i)
            {
                *cell = 1;
            }
            false
        }
        _ => true,
    });
    stage
}
