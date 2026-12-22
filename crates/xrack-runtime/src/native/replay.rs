//! Command and checkpoint codecs use the XR wire formats. No live model
//! handles are stored in a tape and no count can allocate past the input.
use crate::{
    Length, Point2D, Point3D, Vector3D, character_count, parse_float, parse_int, world::*,
};
use std::collections::HashSet;

fn finite2(p: Point2D) -> bool {
    p.x.0.is_finite() && p.y.0.is_finite()
}
fn finite3(p: Point3D) -> bool {
    p.x.is_finite() && p.y.is_finite() && p.z.is_finite()
}
fn finite_vec(p: Vector3D) -> bool {
    p.x.is_finite() && p.y.is_finite() && p.z.is_finite()
}

pub fn valid_frame(frame: GameInputFrame) -> bool {
    frame_ok(&frame)
}
fn frame_ok(frame: &GameInputFrame) -> bool {
    finite_vec(frame.movement)
        && finite_vec(frame.look)
        && frame.held >= 0
        && frame.pressed >= 0
        && frame.released >= 0
}
pub fn replay_length(input: ReplayInput) -> i64 {
    validate_runs(&input.runs, input.rate, input.limit)
}
fn validate_runs(runs: &[GameReplayRun], rate: i64, limit: i64) -> i64 {
    if !(1..=1000).contains(&rate) || runs.is_empty() || limit <= 0 {
        return -1;
    }
    let mut ticks = 0;
    for run in runs {
        if run.ticks <= 0 || run.ticks > limit - ticks || !frame_ok(&run.input) {
            return -1;
        }
        ticks += run.ticks;
    }
    ticks
}

fn command_ok(command: &GameCommand) -> bool {
    !command.name.is_empty()
        && match command.value {
            GameCommandValue::At2D(p) => finite2(p),
            GameCommandValue::At3D(p) => finite3(p),
            _ => true,
        }
}
pub fn valid_command(command: GameCommand) -> bool {
    command_ok(&command)
}
pub fn tape_count(
    tape: GameCommandTape,
    context: String,
    rate: i64,
    ticks: i64,
    capacity: i64,
) -> i64 {
    validate_tape(&tape, &context, rate, ticks, capacity)
}
pub(super) fn validate_tape(
    tape: &GameCommandTape,
    context: &str,
    rate: i64,
    ticks: i64,
    capacity: i64,
) -> i64 {
    if !(1..=1000).contains(&rate)
        || tape.context != context
        || rate != tape.rate
        || !(0..=ticks).contains(&tape.ticks)
        || capacity < 0
        || (tape.ticks == 0 && tape.batches.is_empty())
    {
        return -1;
    }
    let (mut count, mut previous) = (0, -1);
    for batch in &tape.batches {
        let n = batch.commands.len() as i64;
        if batch.tick <= previous
            || batch.tick > tape.ticks
            || n == 0
            || n > capacity - count
            || !batch.commands.iter().all(command_ok)
        {
            return -1;
        }
        previous = batch.tick;
        count += n;
    }
    count
}
fn escape(text: &str) -> String {
    text.replace('%', "%25")
        .replace('\n', "%0A")
        .replace('\r', "%0D")
        .replace('\0', "%00")
}
fn unescape(text: &str) -> Option<String> {
    let raw = text
        .replace("%00", "\0")
        .replace("%0D", "\r")
        .replace("%0A", "\n")
        .replace("%25", "%");
    (escape(&raw) == text).then_some(raw)
}

fn scalar(tag: &str, value: impl ToString) -> [String; 4] {
    [tag.into(), value.to_string(), String::new(), String::new()]
}
fn xy(p: Point2D) -> [String; 4] {
    [
        "2d".into(),
        p.x.0.to_string(),
        p.y.0.to_string(),
        String::new(),
    ]
}
fn xyz(p: Point3D) -> [String; 4] {
    [
        "3d".into(),
        p.x.to_string(),
        p.y.to_string(),
        p.z.to_string(),
    ]
}
fn read_xy(x: &str, y: &str) -> Option<Point2D> {
    Some(Point2D::new(
        Length(parse_float(x)?),
        Length(parse_float(y)?),
    ))
}
fn read_xyz(x: &str, y: &str, z: &str) -> Option<Point3D> {
    Some(Point3D::new(
        parse_float(x)?,
        parse_float(y)?,
        parse_float(z)?,
    ))
}

const FORMAT: &str = "XRACK-COMMAND-TAPE/1";
pub fn encode_tape(tape: GameCommandTape, limit: i64) -> String {
    use GameCommandValue::*;
    let mut lines = vec![
        FORMAT.into(),
        escape(&tape.context),
        tape.rate.to_string(),
        tape.ticks.to_string(),
        tape.batches.len().to_string(),
    ];
    for batch in tape.batches {
        lines.extend([batch.tick.to_string(), batch.commands.len().to_string()]);
        for command in batch.commands {
            lines.push(escape(&command.name));
            lines.extend(match command.value {
                None => scalar("none", ""),
                Index(v) => scalar("index", v),
                Text(v) => scalar("text", escape(&v)),
                At2D(p) => xy(p),
                At3D(p) => xyz(p),
            });
        }
    }
    lines.push("END".into());
    let text = lines.join("\n");
    if character_count(&text) > limit {
        String::new()
    } else {
        text
    }
}

fn read_command(row: &[&str]) -> Option<GameCommand> {
    let [name, tag, x, y, z] = row else {
        return None;
    };
    let name = unescape(name)?;
    if name.is_empty() {
        return None;
    }
    let value = match (*tag, *x, *y, *z) {
        ("none", "", "", "") => GameCommandValue::None,
        ("index", v, "", "") => GameCommandValue::Index(parse_int(v)?),
        ("text", v, "", "") => GameCommandValue::Text(unescape(v)?),
        ("2d", x, y, "") => GameCommandValue::At2D(read_xy(x, y)?),
        ("3d", x, y, z) => GameCommandValue::At3D(read_xyz(x, y, z)?),
        _ => return None,
    };
    Some(GameCommand { name, value })
}
fn read_tape(text: &str, mut capacity: i64, tick_limit: i64) -> Option<GameCommandTape> {
    let text = text.replace("\r\n", "\n");
    let lines = text.trim().split('\n').collect::<Vec<_>>();
    let [version, context, rate, ticks, count, body @ .., "END"] = lines.as_slice() else {
        return None;
    };
    let (rate, ticks, count) = (parse_int(rate)?, parse_int(ticks)?, parse_int(count)?);
    if *version != FORMAT
        || !(1..=1000).contains(&rate)
        || !(0..=tick_limit).contains(&ticks)
        || !(0..=capacity).contains(&count)
        || count as usize > body.len() / 7
        || (ticks == 0 && count == 0)
    {
        return None;
    }
    let mut tape = GameCommandTape {
        context: unescape(context)?,
        rate,
        ticks,
        batches: Vec::new(),
    };
    let mut previous = -1;
    let mut lines = body;
    for _ in 0..count {
        let [tick, n, remaining @ ..] = lines else {
            return None;
        };
        let (tick, n) = (parse_int(tick)?, parse_int(n)?);
        if tick <= previous
            || tick > ticks
            || !(1..=capacity).contains(&n)
            || n as usize > remaining.len() / 5
        {
            return None;
        }
        let (rows, rest) = remaining.split_at(n as usize * 5);
        let commands = rows
            .as_chunks::<5>()
            .0
            .iter()
            .map(|row| read_command(row))
            .collect::<Option<Vec<_>>>()?;
        tape.batches.push(GameCommandBatch { tick, commands });
        capacity -= n;
        previous = tick;
        lines = rest;
    }
    lines.is_empty().then_some(tape)
}
pub fn decode_tape(text: String, capacity: i64, ticks: i64, limit: i64) -> GameCommandDocument {
    if character_count(&text) <= limit
        && let Some(tape) = read_tape(&text, capacity, ticks)
    {
        GameCommandDocument { valid: true, tape }
    } else {
        Default::default()
    }
}

pub fn valid_value(value: CheckpointValue) -> bool {
    value_ok(&value)
}

fn value_ok(value: &CheckpointValue) -> bool {
    use CheckpointValue::*;
    match *value {
        Missing => false,
        Number(v) => v.is_finite(),
        Position2D(p) => finite2(p),
        Position3D(p) => finite3(p),
        _ => true,
    }
}

pub(super) fn fields_ok(fields: &[CheckpointField]) -> bool {
    let mut seen = HashSet::new();
    fields
        .iter()
        .all(|f| !f.key.is_empty() && seen.insert(&f.key) && value_ok(&f.value))
}

pub(super) fn checkpoint_ok(snapshot: &CheckpointSnapshot, required: bool) -> bool {
    let spawn = match snapshot.spawn {
        CheckpointSpawn::Unset => !required,
        CheckpointSpawn::At2D(p) => finite2(p),
        CheckpointSpawn::At3D(p) => finite3(p),
    };
    spawn && !snapshot.id.is_empty() && fields_ok(&snapshot.fields)
}

pub fn final_boundary(tape: GameCommandTape) -> i64 {
    boundary(tape.ticks, &tape.batches)
}

pub(super) fn boundary(ticks: i64, batches: &[GameCommandBatch]) -> i64 {
    ticks.saturating_add(i64::from(batches.last().is_some_and(|b| b.tick == ticks)))
}

pub fn accept_checkpoint(snapshot: CheckpointSnapshot, required: bool) -> bool {
    checkpoint_ok(&snapshot, required)
}
pub fn encode_checkpoint(snapshot: CheckpointSnapshot) -> Vec<String> {
    if !checkpoint_ok(&snapshot, false) {
        return Vec::new();
    }
    let mut tokens = vec!["xrack-checkpoint-1".into(), snapshot.id];
    tokens.extend(match snapshot.spawn {
        CheckpointSpawn::Unset => scalar("", ""),
        CheckpointSpawn::At2D(p) => xy(p),
        CheckpointSpawn::At3D(p) => xyz(p),
    });
    tokens.extend(encode_fields(CheckpointFields {
        fields: snapshot.fields,
    }));
    tokens
}
pub fn encode_fields(input: CheckpointFields) -> Vec<String> {
    use CheckpointValue::*;
    let mut tokens = Vec::new();
    for f in input.fields {
        tokens.push(f.key);
        tokens.extend(match f.value {
            Missing => scalar("", ""),
            Flag(b) => scalar("flag", b),
            Count(n) => scalar("count", n),
            Number(v) => scalar("number", v),
            Text(s) => scalar("text", s),
            Position2D(p) => xy(p),
            Position3D(p) => xyz(p),
        });
    }
    tokens
}
fn read_checkpoint(tokens: &[String]) -> Option<CheckpointSnapshot> {
    let [version, id, tag, x, y, z, rows @ ..] = tokens else {
        return None;
    };
    if version != "xrack-checkpoint-1" || !rows.len().is_multiple_of(5) {
        return None;
    }
    let spawn = match (tag.as_str(), x.as_str(), y.as_str(), z.as_str()) {
        ("", "", "", "") => CheckpointSpawn::Unset,
        ("2d", x, y, "") => CheckpointSpawn::At2D(read_xy(x, y)?),
        ("3d", x, y, z) => CheckpointSpawn::At3D(read_xyz(x, y, z)?),
        _ => return None,
    };
    let fields = rows
        .as_chunks::<5>()
        .0
        .iter()
        .map(read_field)
        .collect::<Option<Vec<_>>>()?;
    let snapshot = CheckpointSnapshot {
        id: id.clone(),
        spawn,
        fields,
    };
    checkpoint_ok(&snapshot, false).then_some(snapshot)
}
pub(super) fn read_field([key, tag, x, y, z]: &[String; 5]) -> Option<CheckpointField> {
    use CheckpointValue::*;
    let value = match (tag.as_str(), x.as_str(), y.as_str(), z.as_str()) {
        ("flag", v, "", "") => Flag(v.parse().ok()?),
        ("count", v, "", "") => Count(parse_int(v)?),
        ("number", v, "", "") => Number(parse_float(v)?),
        ("text", s, "", "") => Text(s.into()),
        ("2d", x, y, "") => Position2D(read_xy(x, y)?),
        ("3d", x, y, z) => Position3D(read_xyz(x, y, z)?),
        _ => return None,
    };
    Some(CheckpointField {
        key: key.clone(),
        value,
    })
}
pub fn decode_fields(tokens: Vec<String>, offset: i64, count: i64) -> CheckpointFields {
    let Some(data) = tokens.get(offset as usize..) else {
        return Default::default();
    };
    let Some(rows) = data.as_chunks::<5>().0.get(..count as usize) else {
        return Default::default();
    };
    CheckpointFields {
        fields: rows
            .iter()
            .map(|row| {
                read_field(row).unwrap_or_else(|| CheckpointField {
                    key: row[0].clone(),
                    value: CheckpointValue::Missing,
                })
            })
            .collect(),
    }
}
pub fn decode_checkpoint(tokens: Vec<String>) -> CheckpointSnapshot {
    read_checkpoint(&tokens).unwrap_or_default()
}

// Long recordings live in the component. Only snapshot and load transfer the tape.
#[derive(Default)]
pub struct GameCommandReplay {
    status: CommandStatus,
    batches: Vec<GameCommandBatch>,
    read: usize,
}

impl GameCommandReplay {
    pub fn status(&self) -> &CommandStatus {
        &self.status
    }
    fn stop(&mut self) {
        self.status.mode = CommandReplayMode::Idle;
        self.status.cursor = 0;
        self.read = 0;
    }
    pub fn snapshot(&self) -> GameCommandTape {
        let complete = !self.status.full && !self.status.interrupted;
        GameCommandTape {
            context: self.status.context.clone(),
            rate: self.status.rate,
            ticks: if complete { self.status.total } else { 0 },
            batches: if complete {
                self.batches.clone()
            } else {
                vec![]
            },
        }
    }
    pub fn apply(&mut self, request: CommandInput) -> CommandOutput {
        use CommandOp::*;
        use CommandReplayMode as Mode;
        let mut reply = CommandOutput::default();
        let rate = request.rate.clamp(1, 1000);
        let compatible = rate == self.status.rate && self.status.context == request.context;
        let playable = compatible
            && !self.status.full
            && !self.status.interrupted
            && (self.status.total > 0 || self.status.commands > 0);
        let mode = self.status.mode;
        reply.ok = match request.op {
            Record => {
                self.batches.clear();
                self.read = 0;
                self.status = CommandStatus {
                    mode: Mode::Recording,
                    rate,
                    context: request.context,
                    ..Default::default()
                };
                true
            }
            Stop => {
                self.stop();
                true
            }
            Snapshot => {
                reply.tape = self.snapshot();
                true
            }
            Submit | Tick if mode == Mode::Recording => {
                let room = if request.op == Submit {
                    self.status.commands < request.capacity
                } else {
                    self.status.total < request.ticks
                };
                if !room || !compatible {
                    self.status.full = !room;
                    self.status.interrupted = !compatible;
                    self.stop();
                    false
                } else if request.op == Tick {
                    self.status.total += 1;
                    true
                } else if command_ok(&request.command) {
                    let tick = self.status.total;
                    if let Some(last) = self.batches.last_mut().filter(|batch| batch.tick == tick) {
                        last.commands.push(request.command);
                    } else {
                        self.batches.push(GameCommandBatch {
                            tick,
                            commands: vec![request.command],
                        });
                    }
                    self.status.commands += 1;
                    true
                } else {
                    false
                }
            }
            Load => {
                let n = validate_tape(
                    &request.tape,
                    &request.context,
                    rate,
                    request.ticks,
                    request.capacity,
                );
                if n < 0 {
                    false
                } else {
                    self.stop();
                    self.status = CommandStatus {
                        context: request.tape.context,
                        rate,
                        total: request.tape.ticks,
                        commands: n,
                        ..Default::default()
                    };
                    self.batches = request.tape.batches;
                    true
                }
            }
            Play if playable => {
                self.stop();
                self.status.mode = Mode::Playing;
                true
            }
            Pause if mode == Mode::Playing => {
                self.status.mode = Mode::Paused;
                true
            }
            Resume if mode == Mode::Paused && playable => {
                self.status.mode = Mode::Playing;
                true
            }
            Branch if playable && matches!(mode, Mode::Paused | Mode::Playing | Mode::Finished) => {
                self.batches.truncate(self.read);
                self.status.commands = self.batches.iter().map(|b| b.commands.len() as i64).sum();
                self.status.total = self.status.cursor;
                self.stop();
                self.status.mode = Mode::Recording;
                true
            }
            Next | Step | Sample => {
                let active = match request.op {
                    Next => mode == Mode::Playing,
                    Step => mode == Mode::Paused,
                    _ => matches!(mode, Mode::Playing | Mode::Paused),
                };
                if active || request.op == Sample {
                    let tick = self.status.cursor;
                    reply.frame.tick = tick;
                    let next = self
                        .batches
                        .get(self.read)
                        .filter(|batch| batch.tick == tick);
                    if active && playable && (tick < self.status.total || next.is_some()) {
                        reply.frame.available = true;
                        if let Some(batch) = next {
                            reply.frame.commands = batch.commands.clone();
                            self.read += 1;
                        }
                        if tick < self.status.total {
                            reply.frame.simulate = true;
                            self.status.cursor += 1;
                        }
                        if self.status.cursor == self.status.total
                            && self.read == self.batches.len()
                        {
                            self.status.mode = Mode::Finished;
                        }
                    }
                }
                reply.frame.available
            }
            _ => false,
        };
        self.status.boundary = boundary(self.status.total, &self.batches);
        reply.status = self.status.clone();
        reply
    }
}

pub fn control_commands(service: &mut GameCommandReplay, request: CommandInput) -> CommandOutput {
    service.apply(request)
}

#[derive(Default)]
pub struct GameReplay {
    status: InputStatus,
    runs: Vec<GameReplayRun>,
    index: usize,
    offset: i64,
}
impl GameReplay {
    pub fn status(&self) -> &InputStatus {
        &self.status
    }
    pub fn snapshot(&self) -> Vec<GameReplayRun> {
        self.runs.clone()
    }
    /// Continue recording at the playback cursor without expanding runs or
    /// modifying the source. A cursor inside a hold splits only that run.
    pub fn fork_recording(&self) -> Option<Self> {
        if !matches!(
            self.status.mode,
            GameReplayMode::Playback | GameReplayMode::Paused
        ) {
            return None;
        }
        let mut runs = self.runs.get(..self.index)?.to_vec();
        if self.offset != 0 {
            let run = self.runs.get(self.index)?;
            runs.push(GameReplayRun {
                ticks: self.offset,
                input: run.input.clone(),
            });
        }
        Some(Self {
            status: InputStatus {
                mode: GameReplayMode::Recording,
                rate: self.status.rate,
                ticks: self.status.cursor,
                runs: runs.len() as i64,
                ..Default::default()
            },
            runs,
            ..Default::default()
        })
    }
    fn stop(&mut self) {
        self.status.mode = GameReplayMode::Live;
        self.status.cursor = 0;
        self.index = 0;
        self.offset = 0;
    }
    fn sample(&mut self, compatible: bool) -> GameReplaySample {
        if !matches!(
            self.status.mode,
            GameReplayMode::Playback | GameReplayMode::Paused
        ) {
            return Default::default();
        }
        let run = self
            .runs
            .get(self.index)
            .filter(|r| compatible && self.status.cursor < self.status.ticks && r.ticks > 0);
        let mut sample = GameReplaySample::default();
        if let Some(run) = run {
            self.status.cursor += 1;
            self.offset += 1;
            if self.offset == run.ticks {
                self.index += 1;
                self.offset = 0;
            }
            sample.available = true;
            sample.input = run.input.clone();
        }
        if !sample.available || self.status.cursor == self.status.ticks {
            self.status.mode = GameReplayMode::Finished;
        }
        sample
    }
    pub fn apply(&mut self, request: InputControl) -> InputOutput {
        use GameReplayMode as Mode;
        use ReplayOp::*;
        let mut result = InputOutput::default();
        let limit = request.capacity.clamp(1, 360000);
        let rate = request.rate.clamp(1, 1000);
        let compatible = self.status.rate == rate && self.status.ticks > 0;
        let mode = self.status.mode;
        result.ok = match request.op {
            Record => {
                self.stop();
                self.runs.clear();
                self.status = InputStatus {
                    mode: Mode::Recording,
                    rate,
                    ..Default::default()
                };
                true
            }
            Stop => {
                self.stop();
                true
            }
            Snapshot => {
                result.tape = self.snapshot();
                true
            }
            Load => {
                let ticks = validate_runs(&request.tape, request.recorded_rate, limit);
                if ticks < 0 {
                    false
                } else {
                    self.stop();
                    self.runs = request.tape;
                    self.status.rate = request.recorded_rate;
                    self.status.ticks = ticks;
                    true
                }
            }
            Play if compatible => {
                self.stop();
                self.status.mode = Mode::Playback;
                true
            }
            Pause if mode == Mode::Playback => {
                self.status.mode = Mode::Paused;
                true
            }
            Resume if mode == Mode::Paused && compatible => {
                self.status.mode = Mode::Playback;
                true
            }
            Next if matches!(mode, Mode::Live | Mode::Recording) => {
                let fresh = if frame_ok(&request.input) {
                    request.input
                } else {
                    GameInputFrame::default()
                };
                if mode == Mode::Recording {
                    if self.status.ticks < limit && rate == self.status.rate {
                        if let Some(last) = self.runs.last_mut().filter(|r| r.input == fresh) {
                            last.ticks += 1;
                        } else {
                            self.runs.push(GameReplayRun {
                                ticks: 1,
                                input: fresh.clone(),
                            });
                        }
                        self.status.ticks += 1;
                    }
                    if self.status.ticks >= limit || rate != self.status.rate {
                        self.stop();
                    }
                }
                result.sample = GameReplaySample {
                    input: fresh,
                    available: true,
                };
                true
            }
            Next if mode == Mode::Playback => {
                result.sample = self.sample(compatible);
                result.sample.available
            }
            Sample | Step if request.op == Sample || (mode == Mode::Paused && compatible) => {
                result.sample = self.sample(compatible);
                result.sample.available
            }
            _ => false,
        };
        self.status.runs = self.runs.len() as i64;
        result.status = self.status.clone();
        result
    }
}
pub fn control_input(service: &mut GameReplay, request: InputControl) -> InputOutput {
    service.apply(request)
}
