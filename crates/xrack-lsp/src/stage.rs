use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use xrack_syntax::stage_route::{StageRoute, StageRouteResult};

const MAX_CELLS: usize = 4096;
const MAX_MARKERS: usize = 1024;
const MAX_DIAGNOSTICS: usize = 100;
const MAX_TEXT_BYTES: usize = 1 << 20;
const TURN_PROFILE: &str = "// xrack: turn-grid";
const MARKER_KINDS: [&str; 8] = [
    "spawn",
    "pickup",
    "trigger",
    "waypoint",
    "portal",
    "checkpoint",
    "door",
    "switch",
];

fn marker_kinds(turn_grid: bool) -> &'static [&'static str] {
    if turn_grid {
        &MARKER_KINDS[..4]
    } else {
        &MARKER_KINDS
    }
}

#[derive(Clone, Copy, Default)]
struct Span {
    line: usize,
    start: usize,
    end: usize,
}

impl Span {
    fn line(line: usize, text: &str) -> Self {
        Self {
            line,
            start: 0,
            end: text.encode_utf16().count(),
        }
    }

    fn range(self) -> Value {
        json!({
            "start": { "line": self.line, "character": self.start },
            "end": { "line": self.line, "character": self.end },
        })
    }

    fn end(self) -> Self {
        Self {
            start: self.end,
            ..self
        }
    }

    fn contains(self, position: &Value) -> bool {
        position["line"].as_u64() == Some(self.line as u64)
            && position["character"]
                .as_u64()
                .is_some_and(|column| (self.start as u64..=self.end as u64).contains(&column))
    }

    fn edit(self, text: impl Into<String>) -> Value {
        json!({ "range": self.range(), "newText": text.into() })
    }
}

#[derive(Clone, Copy)]
struct Word<'a> {
    text: &'a str,
    span: Span,
}

fn words(line: usize, text: &str) -> Vec<Word<'_>> {
    let mut words = Vec::new();
    let trimmed = text.trim();
    let leading = text.len() - text.trim_start().len();
    let mut from = leading;
    let mut column = text[..leading].encode_utf16().count();
    for (offset, ch) in trimmed.char_indices() {
        let byte = leading + offset;
        if matches!(ch, ' ' | '\t') {
            if from < byte {
                let word = &text[from..byte];
                words.push(Word {
                    text: word,
                    span: Span {
                        line,
                        start: column - word.encode_utf16().count(),
                        end: column,
                    },
                });
            }
            from = byte + ch.len_utf8();
        }
        column += ch.len_utf16();
    }
    let end = leading + trimmed.len();
    if from < end {
        let word = &text[from..end];
        words.push(Word {
            text: word,
            span: Span {
                line,
                start: column - word.encode_utf16().count(),
                end: column,
            },
        });
    }
    words
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Terrain,
    Markers,
    Layer,
    Invalid,
}

struct Marker {
    kind: &'static str,
    id: String,
    cell: usize,
    tag: Option<(String, Span)>,
    span: Span,
    line: Span,
    kind_span: Span,
    coordinates: [Span; 2],
}

impl Marker {
    fn is_target_for(&self, source: &str) -> bool {
        match source {
            "portal" => matches!(self.kind, "portal" | "waypoint"),
            "switch" => self.kind == "door",
            _ => false,
        }
    }

    fn update(&self, kind: &str, id: &str, tag: &str) -> Vec<Value> {
        let mut edits = Vec::new();
        if self.kind != kind {
            edits.push(self.kind_span.edit(kind));
        }
        if self.id != id {
            edits.push(self.span.edit(id));
        }
        let after_row = self.coordinates[1].end();
        match (self.tag.as_ref(), tag) {
            (Some((_, span)), "") => edits.push(
                Span {
                    end: span.end,
                    ..after_row
                }
                .edit(""),
            ),
            (Some((previous, span)), tag) if previous != tag => edits.push(span.edit(tag)),
            (None, tag) if !tag.is_empty() => edits.push(after_row.edit(format!(" {tag}"))),
            _ => {}
        }
        edits
    }
}

struct Layer<'a> {
    id: &'a str,
    span: Span,
    rows: usize,
}

#[derive(Default)]
struct Analysis {
    diagnostics: Vec<Value>,
    symbols: Vec<Value>,
    terrain: Terrain,
    markers: Vec<Marker>,
    marker_header: Option<Span>,
    last_terrain_line: Option<Span>,
    editable: bool,
    turn_grid: bool,
}

impl Analysis {
    fn error(&mut self, span: Span, code: &str, message: &str) {
        self.diagnostic(span, 1, code, message);
    }

    fn diagnostic(&mut self, span: Span, severity: u8, code: &str, message: &str) {
        if self.diagnostics.len() >= MAX_DIAGNOSTICS {
            return;
        }
        self.diagnostics.push(json!({
            "range": span.range(), "severity": severity, "source": "xrack-stage",
            "code": code, "message": message,
        }));
    }

    fn symbol(&mut self, name: &str, detail: &str, kind: u8, span: Span) {
        self.symbols.push(json!({
            "name": name, "detail": detail, "kind": kind,
            "range": span.range(), "selectionRange": span.range(),
        }));
    }
}

fn section(line: &str) -> Option<Section> {
    if line == "[markers]" {
        Some(Section::Markers)
    } else if line.starts_with("[layer") {
        Some(Section::Layer)
    } else if line.starts_with('[') {
        Some(Section::Invalid)
    } else {
        None
    }
}

#[derive(Default)]
struct Terrain {
    columns: usize,
    rows: usize,
    cells: Vec<Cell>,
    entrance: Option<usize>,
    exit: Option<usize>,
    empty_line: Option<Span>,
    uneven: bool,
}

#[derive(Clone, Copy)]
struct Cell {
    tile: char,
    span: Span,
}

impl Terrain {
    fn row(&mut self, tokens: &[Word<'_>], span: Span, output: &mut Analysis) {
        if let Some(blank) = self.empty_line.take() {
            output.error(
                blank,
                "terrain-blank-row",
                "Terrain rows must be contiguous.",
            );
        }
        if self.columns == 0 {
            self.columns = tokens.len();
        }
        if tokens.len() != self.columns {
            self.uneven = true;
            output.error(
                span,
                "terrain-width",
                "Terrain rows must have the same number of cells.",
            );
        }
        if self.cells.len() + tokens.len() > MAX_CELLS {
            if self.cells.len() <= MAX_CELLS {
                output.error(span, "terrain-size", "The terrain exceeds 4096 cells.");
                self.cells.push(Cell { tile: '?', span });
            }
            return;
        }
        for word in tokens {
            let cell = self.cells.len();
            let anchor = match word.text {
                "S" => Some(&mut self.entrance),
                "G" => Some(&mut self.exit),
                "#" | "." => None,
                _ => {
                    output.error(
                        word.span,
                        "terrain-token",
                        "Use '.', '#', 'S' or 'G' for terrain.",
                    );
                    None
                }
            };
            if let Some(part) = anchor {
                if part.is_some() {
                    output.error(
                        word.span,
                        "terrain-anchor",
                        "This terrain anchor is already present.",
                    );
                } else {
                    *part = Some(cell);
                }
            }
            let tile = match word.text {
                "#" => '#',
                "." => '.',
                "S" => 'S',
                "G" => 'G',
                _ => '?',
            };
            self.cells.push(Cell {
                tile,
                span: word.span,
            });
        }
        self.rows += 1;
    }

    fn open(&self, cell: usize) -> bool {
        self.cells
            .get(cell)
            .is_some_and(|cell| matches!(cell.tile, '.' | 'S' | 'G'))
    }

    fn reachable(
        &self,
        start: usize,
        end: usize,
        blocked: Option<usize>,
        landing: impl Fn(usize) -> usize,
    ) -> bool {
        let mut visited = HashSet::from([start]);
        let mut queue = VecDeque::from([start]);
        while let Some(cell) = queue.pop_front() {
            if cell == end {
                return true;
            }
            let column = cell % self.columns;
            let neighbors = [
                cell.checked_sub(self.columns),
                cell.checked_add(self.columns),
                if column > 0 {
                    cell.checked_sub(1)
                } else {
                    None
                },
                if column + 1 < self.columns {
                    cell.checked_add(1)
                } else {
                    None
                },
            ];
            for neighbor in neighbors.into_iter().flatten() {
                if Some(neighbor) != blocked && self.open(neighbor) {
                    let destination = landing(neighbor);
                    if visited.insert(destination) {
                        queue.push_back(destination);
                    }
                }
            }
        }
        false
    }
}

fn marker_token(text: &str) -> bool {
    text.trim() == text
        && !text.contains([' ', '\t', '\n', '\r', '\0'])
        && text.chars().count() <= 64
}

fn marker(
    tokens: &[Word<'_>],
    line: Span,
    terrain: &Terrain,
    output: &mut Analysis,
) -> Option<Marker> {
    let [kind, id, column, row, tag @ ..] = tokens else {
        output.error(
            tokens[0].span,
            "marker-fields",
            "Write kind, ID, column, row and an optional tag.",
        );
        return None;
    };
    if tag.len() > 1 {
        output.error(
            tag[1].span,
            "marker-fields",
            "A marker accepts one optional tag.",
        );
        return None;
    }
    let Some(spelling) = MARKER_KINDS.into_iter().find(|&name| name == kind.text) else {
        output.error(
            kind.span,
            "marker-kind",
            "Choose a recognized stage marker kind.",
        );
        return None;
    };
    if !marker_token(id.text) {
        output.error(
            id.span,
            "marker-id",
            "A marker ID must be one token of at most 64 characters.",
        );
        return None;
    }
    if let Some(tag) = tag.first()
        && !marker_token(tag.text)
    {
        output.error(
            tag.span,
            "marker-tag",
            "A marker tag must be one token of at most 64 characters.",
        );
        return None;
    }
    let read = |word: &Word<'_>, bound: usize| {
        word.text
            .parse::<i64>()
            .ok()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n < bound)
    };
    let x = read(column, terrain.columns);
    let y = read(row, terrain.rows);
    if x.is_none() {
        output.error(
            column.span,
            "marker-column",
            "Column must be a zero-based index inside the terrain.",
        );
    }
    if y.is_none() {
        output.error(
            row.span,
            "marker-row",
            "Row must be a zero-based index inside the terrain.",
        );
    }
    let cell = y? * terrain.columns + x?;
    if !terrain.open(cell) {
        output.error(id.span, "marker-wall", "Place this marker on a floor cell.");
        return None;
    }
    Some(Marker {
        kind: spelling,
        id: id.text.into(),
        cell,
        tag: tag.first().map(|tag| (tag.text.into(), tag.span)),
        span: id.span,
        line,
        kind_span: kind.span,
        coordinates: [column.span, row.span],
    })
}

fn marker_links(
    markers: &[Marker],
    terrain: &Terrain,
    turn_grid: bool,
    output: &mut Analysis,
) -> HashMap<usize, usize> {
    let mut occupied = HashSet::new();
    let mut checkpoints = HashSet::new();
    let mut occupants = HashMap::new();
    for marker in markers {
        *occupants.entry(marker.cell).or_insert(0) += 1;
    }
    let mut links = HashMap::new();
    for marker in markers {
        if matches!(marker.kind, "door" | "switch") {
            if turn_grid {
                output.error(
                    marker.kind_span,
                    "turn-door",
                    "Use trigger markers for the turn-grid gate and switch.",
                );
            } else if marker.kind == "door" {
                let anchor = [terrain.entrance, terrain.exit].contains(&Some(marker.cell));
                if anchor || occupants[&marker.cell] > 1 {
                    output.error(
                        marker.span,
                        "door-cell",
                        "Give the door a floor cell of its own, away from the entry and objective.",
                    );
                }
            } else if !marker.tag.as_ref().is_some_and(|(name, _)| {
                markers
                    .iter()
                    .any(|door| door.id == *name && door.kind == "door")
            }) {
                output.error(
                    marker.tag.as_ref().map_or(marker.span, |(_, span)| *span),
                    "switch-door",
                    "Choose the ID of the door this switch opens.",
                );
            }
            continue;
        }
        if marker.kind == "checkpoint" {
            if turn_grid {
                output.error(
                    marker.kind_span,
                    "turn-checkpoint",
                    "Checkpoints are available in the standard stage player.",
                );
            } else if !checkpoints.insert(marker.cell) {
                output.error(
                    marker.span,
                    "checkpoint-cell",
                    "Only one checkpoint can occupy a cell.",
                );
            }
            continue;
        }
        if marker.kind != "portal" {
            continue;
        }
        if turn_grid {
            output.error(
                marker.kind_span,
                "turn-portal",
                "Portals are available in the standard stage player.",
            );
            continue;
        }
        let target = marker
            .tag
            .as_ref()
            .and_then(|(id, _)| markers.iter().find(|target| target.id == *id));
        if let Some(target) =
            target.filter(|target| target.is_target_for("portal") && marker.cell != target.cell)
        {
            links.insert(marker.cell, target.cell);
        } else {
            output.error(
                marker.tag.as_ref().map_or(marker.span, |(_, span)| *span),
                "portal-destination",
                "Choose a portal or waypoint ID on a different cell.",
            );
        }
        if !occupied.insert(marker.cell) {
            output.error(
                marker.span,
                "portal-cell",
                "Only one portal can occupy a cell.",
            );
        }
    }
    links
}

fn check_objective_route(
    terrain: &Terrain,
    entry: usize,
    exit: usize,
    markers: &[Marker],
    links: &HashMap<usize, usize>,
    output: &mut Analysis,
) {
    let span = terrain.cells[exit].span;
    let doors: HashMap<_, _> = markers
        .iter()
        .filter(|marker| marker.kind == "door")
        .map(|marker| (marker.id.as_str(), marker.cell as i64))
        .collect();
    if doors.is_empty() {
        if !terrain.reachable(entry, exit, None, |cell| {
            links.get(&cell).copied().unwrap_or(cell)
        }) {
            output.error(
                span,
                "stage-route",
                "The entry needs a route to the objective.",
            );
        }
        return;
    }
    let route = StageRoute {
        tiles: terrain
            .cells
            .iter()
            .map(|cell| i64::from(cell.tile == '#'))
            .collect(),
        columns: terrain.columns as i64,
        start: entry as i64,
        goal: exit as i64,
        links: (0..terrain.cells.len())
            .map(|cell| links.get(&cell).map_or(-1, |target| *target as i64))
            .collect(),
        doors: doors.values().copied().collect(),
        switches: markers
            .iter()
            .filter(|marker| marker.kind == "switch")
            .filter_map(|marker| {
                Some([
                    marker.cell as i64,
                    *doors.get(marker.tag.as_ref()?.0.as_str())?,
                ])
            })
            .flatten()
            .collect(),
    };
    match route.check() {
        StageRouteResult::Unreachable => output.error(span, "stage-door-route",
            "The objective is unreachable from the entry with the authored switches and portals."),
        StageRouteResult::Limit => output.diagnostic(span, 2, "stage-door-route-limit",
            "The stage route check reached its search budget. The objective's accessibility is unverified."),
        StageRouteResult::Invalid => output.error(span, "stage-door-route", "The stage has invalid route geometry."),
        StageRouteResult::Reachable => {}
    }
}

fn start_layer<'a>(tokens: &[Word<'a>], output: &mut Analysis) -> Option<Layer<'a>> {
    if let [keyword, id, plane] = tokens
        && keyword.text == "[layer"
        && id.text.chars().count() <= 64
        && !id.text.contains(['[', ']', '\0'])
        && matches!(plane.text, "below]" | "above]")
    {
        return Some(Layer {
            id: id.text,
            span: id.span,
            rows: 0,
        });
    }
    output.error(
        tokens[0].span,
        "layer-header",
        "Write [layer ID below] or [layer ID above].",
    );
    None
}

fn layer_row(tokens: &[Word<'_>], span: Span, terrain: &Terrain, output: &mut Analysis) {
    if tokens.len() != terrain.columns {
        output.error(
            span,
            "layer-width",
            "A layer row must match the terrain width.",
        );
    }
    for word in tokens {
        let (frame, transform) = word.text.split_once('@').unwrap_or((word.text, "0"));
        let frame = if frame == "." {
            Some(-1)
        } else {
            frame.parse::<i32>().ok()
        };
        let valid = frame.is_some_and(|frame| {
            (-1..=4095).contains(&frame)
                && transform
                    .parse::<u8>()
                    .ok()
                    .is_some_and(|flags| flags <= 7 && (frame >= 0 || flags == 0))
        });
        if !valid {
            output.error(
                word.span,
                "layer-frame",
                "Use '.', '-1' or a frame 0–4095 with an optional @0–7 transform.",
            );
        }
    }
}

fn turn_profile(markers: &[Marker], terrain: &Terrain, profile: Span, output: &mut Analysis) {
    let find = |id: &str| markers.iter().find(|m| m.id == id);
    let scout = find("scout");
    let gate = find("gate");
    let switch = find("switch");
    match scout {
        None => output.error(
            profile,
            "turn-scout",
            "A turn-grid stage requires 'spawn scout column row'.",
        ),
        Some(m) if m.kind != "spawn" => {
            output.error(m.span, "turn-scout", "The scout marker must use spawn.")
        }
        Some(_) => {}
    }
    if gate.is_some() != switch.is_some() {
        let span = gate.or(switch).map_or(profile, |m| m.span);
        output.error(
            span,
            "turn-gate-pair",
            "A gate and switch must be declared together.",
        );
    }
    for m in [gate, switch].into_iter().flatten() {
        if m.kind != "trigger" {
            output.error(
                m.span,
                "turn-gate-kind",
                "Gate and switch markers must use trigger.",
            );
        }
    }
    let mut priced = HashSet::new();
    for m in markers {
        if let Some((tag, span)) = &m.tag
            && let Some(cost) = tag.strip_prefix("cost=")
        {
            if m.kind != "waypoint" || !cost.parse::<i64>().is_ok_and(|n| n > 0) {
                output.error(
                    *span,
                    "turn-cost",
                    "Use cost= followed by a positive integer on a waypoint.",
                );
            } else if !priced.insert(m.cell) {
                output.error(
                    *span,
                    "turn-duplicate-cost",
                    "This cell already has a movement cost.",
                );
            }
        }
    }
    let (Some(pilot), Some(signal), Some(scout)) = (terrain.entrance, terrain.exit, scout) else {
        return;
    };
    if scout.cell == pilot || scout.cell == signal {
        output.error(
            scout.span,
            "turn-role-cell",
            "Scout, player and signal need distinct cells.",
        );
    }
    if let Some(gate) = gate {
        if [pilot, signal, scout.cell].contains(&gate.cell)
            || Some(gate.cell) == switch.map(|m| m.cell)
        {
            output.error(gate.span, "turn-role-cell", "The gate needs its own cell.");
        }
        if let Some(switch) = switch {
            if switch.cell == signal || switch.cell == scout.cell {
                output.error(
                    switch.span,
                    "turn-role-cell",
                    "The switch cannot share the scout or signal cell.",
                );
            }
            if !terrain.reachable(pilot, switch.cell, Some(gate.cell), |cell| cell) {
                output.error(
                    switch.span,
                    "turn-switch-route",
                    "The player must be able to reach the switch with the gate closed.",
                );
            }
        }
    }
    if !terrain.reachable(pilot, signal, None, |cell| cell)
        || !terrain.reachable(scout.cell, signal, None, |cell| cell)
    {
        output.error(
            profile,
            "turn-signal-route",
            "Both starting units need a route to the signal with the gate open.",
        );
    }
}

fn analyze(text: &str) -> Analysis {
    let mut output = Analysis::default();
    if text.len() > MAX_TEXT_BYTES {
        output.error(Span::default(), "stage-size", "This stage exceeds 1 MiB.");
        return output;
    }
    let mut current = Section::Terrain;
    let mut terrain = Terrain::default();
    let mut markers = Vec::new();
    let mut ids = HashSet::new();
    let mut layers: Vec<Layer<'_>> = Vec::new();
    let mut active_layer = None;
    let mut profile = None;
    let mut map_valid = false;
    for (line, text) in text.lines().enumerate() {
        let span = Span::line(line, text);
        let trimmed = text.trim();
        if trimmed.starts_with("//") {
            if trimmed == TURN_PROFILE {
                profile = Some(span);
            }
            continue;
        }
        if trimmed.is_empty() {
            if current == Section::Terrain && terrain.rows > 0 {
                terrain.empty_line.get_or_insert(span);
            }
            continue;
        }
        if let Some(next) = section(trimmed) {
            if current == Section::Terrain {
                map_valid = output.diagnostics.is_empty() && terrain.rows > 0;
            }
            let previous = current;
            current = next;
            active_layer = None;
            match next {
                Section::Markers if previous == Section::Terrain => {
                    output.marker_header = Some(span)
                }
                Section::Markers if previous != Section::Terrain => {
                    output.error(
                        span,
                        "marker-section",
                        "[markers] must occur once, before layers.",
                    );
                    current = Section::Invalid;
                }
                Section::Layer => {
                    if let Some(layer) = start_layer(&words(line, text), &mut output) {
                        if layers.iter().any(|seen| seen.id == layer.id) {
                            output.error(
                                layer.span,
                                "layer-id",
                                "This layer ID is already present.",
                            );
                        } else if layers.len() >= 8 {
                            output.error(
                                layer.span,
                                "layer-count",
                                "A stage supports at most eight layers.",
                            );
                        } else {
                            output.symbol(layer.id, "Layer", 3, layer.span);
                            active_layer = Some(layers.len());
                            layers.push(layer);
                        }
                    }
                }
                Section::Invalid => output.error(span, "stage-section", "Unknown stage section."),
                _ => {}
            }
            continue;
        }
        let tokens = words(line, text);
        match current {
            Section::Terrain => {
                terrain.row(&tokens, span, &mut output);
                output.last_terrain_line = Some(span);
            }
            Section::Markers if map_valid => {
                if let Some(marker) = marker(&tokens, span, &terrain, &mut output) {
                    if markers.len() >= MAX_MARKERS {
                        output.error(
                            marker.span,
                            "marker-count",
                            "A stage supports at most 1024 markers.",
                        );
                    } else if !ids.insert(marker.id.clone()) {
                        output.error(
                            marker.span,
                            "duplicate-marker",
                            "This marker ID is already present.",
                        );
                    } else {
                        output.symbol(&marker.id, marker.kind, 13, marker.span);
                        markers.push(marker);
                    }
                }
            }
            Section::Layer if map_valid => {
                if let Some(layer) = active_layer {
                    layers[layer].rows += 1;
                    layer_row(&tokens, span, &terrain, &mut output);
                }
            }
            _ => {}
        }
    }
    if terrain.entrance.is_none() || terrain.exit.is_none() {
        output.error(
            Span::default(),
            "terrain-endpoints",
            "Terrain requires an entry 'S' and an objective 'G'.",
        );
    }
    if map_valid {
        for layer in layers {
            if layer.rows != terrain.rows {
                output.error(
                    layer.span,
                    "layer-height",
                    "A layer must have the same number of rows as the terrain.",
                );
            }
        }
    }
    output.editable = output.diagnostics.is_empty();
    output.turn_grid = profile.is_some();
    let links = marker_links(&markers, &terrain, output.turn_grid, &mut output);
    if output.diagnostics.is_empty() {
        if let Some(profile) = profile {
            turn_profile(&markers, &terrain, profile, &mut output);
        } else if let (Some(entry), Some(exit)) = (terrain.entrance, terrain.exit) {
            check_objective_route(&terrain, entry, exit, &markers, &links, &mut output);
        }
    }
    output.terrain = terrain;
    output.markers = markers;
    output
}

pub(crate) struct Document {
    pub version: i64,
    text: String,
    analysis: Analysis,
}

impl Document {
    pub(crate) fn new(version: i64, text: &str) -> Self {
        Self {
            version,
            text: text.into(),
            analysis: analyze(text),
        }
    }

    pub(crate) fn diagnostics(&self, uri: &str) -> Value {
        json!({ "uri": uri, "version": self.version, "diagnostics": self.analysis.diagnostics })
    }

    pub(crate) fn symbols(&self) -> Value {
        json!(self.analysis.symbols)
    }

    pub(crate) fn definition(&self, uri: &str, position: &Value) -> Value {
        let markers = &self.analysis.markers;
        let target = markers
            .iter()
            .filter(|marker| matches!(marker.kind, "portal" | "switch"))
            .filter_map(|marker| marker.tag.as_ref())
            .find(|(_, span)| span.contains(position))
            .and_then(|(id, _)| markers.iter().find(|marker| marker.id == *id));
        target.map_or(
            Value::Null,
            |marker| json!({ "uri": uri, "range": marker.span.range() }),
        )
    }

    pub(crate) fn grid(&self) -> Value {
        let terrain = &self.analysis.terrain;
        let layout = if terrain.uneven
            || terrain.cells.is_empty()
            || terrain.cells.len() > MAX_CELLS
        {
            Value::Null
        } else {
            let editable = self.analysis.editable;
            let mut markers = vec![Vec::new(); terrain.cells.len()];
            for marker in &self.analysis.markers {
                if let Some(cell) = markers.get_mut(marker.cell) {
                    cell.push(json!({
                        "id": marker.id, "kind": marker.kind,
                        "tag": marker.tag.as_ref().map(|(tag, _)| tag),
                        "range": marker.span.range(),
                    }));
                }
            }
            let cells: Vec<_> = terrain.cells.iter().zip(markers).map(|(cell, markers)| {
                let paintable = editable && markers.is_empty() && matches!(cell.tile, '.' | '#');
                json!({ "tile": cell.tile, "range": cell.span.range(), "markers": markers, "paintable": paintable })
            }).collect();
            json!({
                "columns": terrain.columns, "rows": terrain.rows, "editable": editable,
                "cells": cells, "markerKinds": marker_kinds(self.analysis.turn_grid),
            })
        };
        json!({
            "version": self.version,
            "diagnosticCount": self.analysis.diagnostics.len(),
            "layout": layout,
        })
    }

    pub(crate) fn edit_objects(&self, action: &Value) -> Value {
        match self.object_edits(action) {
            Ok(edits) => json!({ "version": self.version, "edits": edits }),
            Err(message) => json!({ "version": self.version, "message": message }),
        }
    }

    fn object_edits(&self, action: &Value) -> Result<Vec<Value>, &'static str> {
        let analysis = &self.analysis;
        if !analysis.editable {
            return Err("Resolve terrain or marker diagnostics before editing objects.");
        }
        let terrain = &analysis.terrain;
        let marker = || {
            let id = action["marker"].as_str().ok_or("Select a marker.")?;
            analysis
                .markers
                .iter()
                .find(|marker| marker.id == id)
                .ok_or("The marker is no longer present.")
        };
        let destination = || {
            action["cell"]
                .as_u64()
                .and_then(|cell| usize::try_from(cell).ok())
                .filter(|&cell| terrain.open(cell))
                .ok_or("Choose an open terrain cell.")
        };
        match action["kind"].as_str() {
            Some("moveAnchor") => {
                let (anchor, tile) = match action["anchor"].as_str() {
                    Some("S") => (terrain.entrance, "S"),
                    Some("G") => (terrain.exit, "G"),
                    _ => return Err("Select the entry or objective."),
                };
                let old = anchor.ok_or("This stage has no matching anchor.")?;
                let cell = destination()?;
                if cell == old {
                    return Ok(Vec::new());
                }
                if terrain.cells[cell].tile != '.' {
                    return Err("Entry and objective need distinct cells.");
                }
                Ok(vec![
                    terrain.cells[old].span.edit("."),
                    terrain.cells[cell].span.edit(tile),
                ])
            }
            Some("moveMarker") => {
                let marker = marker()?;
                let cell = destination()?;
                let coordinates = |cell| [cell % terrain.columns, cell / terrain.columns];
                Ok(marker
                    .coordinates
                    .into_iter()
                    .zip(coordinates(marker.cell))
                    .zip(coordinates(cell))
                    .filter(|((_, old), new)| old != new)
                    .map(|((span, _), new)| span.edit(new.to_string()))
                    .collect())
            }
            Some("removeMarker") => {
                let line = marker()?.line;
                let end = if line.line + 1 < self.text.split('\n').count() {
                    json!({ "line": line.line + 1, "character": 0 })
                } else {
                    json!({ "line": line.line, "character": line.end })
                };
                Ok(vec![json!({ "range": {
                    "start": { "line": line.line, "character": 0 }, "end": end,
                }, "newText": "" })])
            }
            Some("addMarker") => self.write_marker(action, None, destination()?),
            Some("updateMarker") => {
                let marker = marker()?;
                self.write_marker(action, Some(marker), marker.cell)
            }
            _ => Err("Unknown stage object edit."),
        }
    }

    fn write_marker(
        &self,
        action: &Value,
        previous: Option<&Marker>,
        cell: usize,
    ) -> Result<Vec<Value>, &'static str> {
        let analysis = &self.analysis;
        let kind = action["markerKind"]
            .as_str()
            .filter(|kind| marker_kinds(analysis.turn_grid).contains(kind))
            .ok_or("Choose a marker kind available for this stage.")?;
        let id = action["id"]
            .as_str()
            .filter(|id| !id.is_empty() && marker_token(id))
            .ok_or("Use an ID of 1–64 characters without spaces.")?;
        let tag = action["tag"]
            .as_str()
            .filter(|tag| marker_token(tag))
            .ok_or("Use an optional tag of up to 64 characters without spaces.")?;
        if analysis.markers.iter().any(|marker| {
            marker.id == id && previous.is_none_or(|previous| previous.id != marker.id)
        }) {
            return Err("This marker ID is already present.");
        }
        if let Some(previous) = previous {
            let mut edits = previous.update(kind, id, tag);
            if previous.id != id {
                for marker in &analysis.markers {
                    if matches!(marker.kind, "portal" | "switch")
                        && marker.id != previous.id
                        && let Some((target, span)) = &marker.tag
                        && *target == previous.id
                    {
                        edits.push(span.edit(id));
                    }
                }
            }
            return Ok(edits);
        }
        let columns = analysis.terrain.columns;
        let mut fields = format!("{kind} {id} {} {}", cell % columns, cell / columns);
        if !tag.is_empty() {
            fields.push(' ');
            fields.push_str(tag);
        }
        if analysis.markers.len() >= MAX_MARKERS {
            return Err("A stage supports at most 1024 markers.");
        }
        if let Some(line) = analysis
            .markers
            .last()
            .map(|marker| marker.line)
            .or(analysis.marker_header)
        {
            return Ok(vec![line.end().edit(format!("\n{fields}"))]);
        }
        let line = analysis
            .last_terrain_line
            .ok_or("The stage has no terrain.")?;
        Ok(vec![line.end().edit(format!("\n[markers]\n{fields}"))])
    }

    pub(crate) fn completion(&self, position: &Value) -> Value {
        let item = || {
            if self.text.len() > MAX_TEXT_BYTES {
                return None;
            }
            let line = usize::try_from(position["line"].as_u64()?).ok()?;
            let character = usize::try_from(position["character"].as_u64()?).ok()?;
            let current = self
                .text
                .lines()
                .nth(line)
                .or_else(|| (line == self.text.lines().count()).then_some(""))?;
            let byte = crate::analysis::Source::new(current).offset_at(0, character)?;
            let before = &current[..byte];
            let start = before.rfind(char::is_whitespace).map_or(0, |at| {
                at + before[at..].chars().next().map_or(0, char::len_utf8)
            });
            let end = current[byte..]
                .find(char::is_whitespace)
                .map_or(current.len(), |at| byte + at);
            let span = Span {
                line,
                start: before[..start].encode_utf16().count(),
                end: current[..end].encode_utf16().count(),
            };
            let fields: Vec<_> = before[..start].split_whitespace().collect();
            let section = self
                .text
                .lines()
                .take(line)
                .filter_map(|row| section(row.trim()))
                .last();
            let turn = self.analysis.turn_grid;
            if section == Some(Section::Markers)
                && !turn
                && let [kind @ ("portal" | "switch"), source, column, row] = fields.as_slice()
            {
                let terrain = &self.analysis.terrain;
                let cell = column
                    .parse::<usize>()
                    .ok()
                    .zip(row.parse::<usize>().ok())
                    .filter(|&(column, row)| column < terrain.columns && row < terrain.rows)
                    .map(|(column, row)| row * terrain.columns + column);
                return Some(
                    self.analysis
                        .markers
                        .iter()
                        .filter(|marker| {
                            marker.is_target_for(kind)
                                && marker.id != *source
                                && Some(marker.cell) != cell
                                && marker.id.starts_with(&before[start..])
                        })
                        .map(|marker| {
                            json!({
                                "label": marker.id, "kind": 18, "detail": marker.kind,
                                "textEdit": {"range": span.range(), "newText": marker.id},
                            })
                        })
                        .collect(),
                );
            }
            let choices: &[&str] = match (section, fields.as_slice()) {
                _ if current.trim_start().starts_with('[') && fields.is_empty() => {
                    &["[markers]", "[layer floor below]", "[layer canopy above]"]
                }
                (Some(Section::Markers), []) => marker_kinds(turn),
                (Some(Section::Markers), ["spawn"]) if turn => &["scout"],
                (Some(Section::Markers), ["trigger"]) if turn => &["gate", "switch"],
                (Some(Section::Markers), ["waypoint", _, _, _]) if turn => {
                    &["cost=1", "cost=2", "cost=3"]
                }
                _ => &[],
            };
            Some(choices.iter().filter(|label| label.starts_with(&before[start..])).map(|label| json!({
                "label": label, "kind": 14, "textEdit": {"range": span.range(), "newText": label},
            })).collect::<Vec<_>>())
        };
        json!({ "isIncomplete": false, "items": item().unwrap_or_default() })
    }
}
