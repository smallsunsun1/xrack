//! Replay validation, first-difference reporting and versioned archives.
use super::replay;
use crate::{character_count, parse_int, world::*};
use std::collections::HashMap;

fn bounded(fields: &[CheckpointField], limit: i64) -> bool {
    !fields.is_empty() && fields.len() as i64 <= limit && replay::fields_ok(fields)
}

pub fn valid_fields(values: CheckpointFields, limit: i64) -> bool {
    bounded(&values.fields, limit)
}

fn valid_samples(samples: &[ReplayAuditSample], capacity: i64, limit: i64) -> bool {
    samples.len() as i64 <= capacity
        && samples.first().is_some_and(|s| s.tick == 0)
        && samples.windows(2).all(|pair| pair[0].tick < pair[1].tick)
        && samples.iter().all(|s| bounded(&s.fields, limit))
}

pub fn compare_sample(sample: ReplayAuditSample, actual: CheckpointFields) -> ReplayDifference {
    compare(&sample, &actual.fields)
}

fn compare(sample: &ReplayAuditSample, actual: &[CheckpointField]) -> ReplayDifference {
    use ReplayDifferenceKind as Kind;
    // Preserve recording order for missing/changed fields and live order for extras.
    let mut seen = actual
        .iter()
        .map(|f| (&f.key, &f.value))
        .collect::<HashMap<_, _>>();
    for f in &sample.fields {
        let value = seen.remove(&f.key);
        if value != Some(&f.value) {
            return ReplayDifference {
                kind: if value.is_none() {
                    Kind::MissingField
                } else {
                    Kind::ChangedField
                },
                tick: sample.tick,
                key: f.key.clone(),
                expected: f.value.clone(),
                actual: value.cloned().unwrap_or_default(),
            };
        }
    }
    if let Some(f) = actual.iter().find(|f| seen.contains_key(&f.key)) {
        return ReplayDifference {
            kind: Kind::ExtraField,
            tick: sample.tick,
            key: f.key.clone(),
            actual: f.value.clone(),
            ..Default::default()
        };
    }
    ReplayDifference::default()
}

pub struct GameReplayAudit {
    samples: Vec<ReplayAuditSample>,
    status: AuditStatus,
}

impl Default for GameReplayAudit {
    fn default() -> Self {
        Self {
            samples: vec![],
            status: AuditStatus {
                last: -1,
                checked: -1,
                ..Default::default()
            },
        }
    }
}
impl GameReplayAudit {
    pub fn status(&self) -> &AuditStatus {
        &self.status
    }
    pub fn samples(&self) -> &[ReplayAuditSample] {
        &self.samples
    }
    fn reset(&mut self, mode: ReplayAuditMode) {
        self.status = AuditStatus {
            mode,
            checked: -1,
            ..Default::default()
        };
    }
    fn validate_step(
        &mut self,
        tick: i64,
        fields: &[CheckpointField],
        limit: i64,
        finish: bool,
    ) -> bool {
        use ReplayDifferenceKind as Kind;
        let next = self.samples.get(self.status.matched as usize);
        let issue = |kind, tick| ReplayDifference {
            kind,
            tick,
            ..Default::default()
        };
        let difference = match next {
            None if finish && tick == self.status.checked => {
                self.status.mode = ReplayAuditMode::Passed;
                return true;
            }
            None => issue(Kind::InvalidTick, tick),
            Some(_) if !finish && tick <= self.status.checked => issue(Kind::InvalidTick, tick),
            Some(s) if finish || tick > s.tick => issue(Kind::SkippedSample, s.tick),
            Some(s) if tick < s.tick => {
                self.status.checked = tick;
                return true;
            }
            Some(_) if !bounded(fields, limit) => issue(Kind::InvalidFields, tick),
            Some(s) => compare(s, fields),
        };
        if difference.kind == Kind::None {
            self.status.checked = tick;
            self.status.matched += 1;
            true
        } else {
            self.status.difference = difference;
            self.status.mode = ReplayAuditMode::Diverged;
            false
        }
    }
    pub fn apply(&mut self, input: AuditInput) -> AuditOutput {
        use AuditOp::*;
        use ReplayAuditMode as Mode;
        let mut out = AuditOutput::default();
        let mode = self.status.mode;
        let tick = input.tick;
        out.ok = match input.op {
            Record => {
                self.samples.clear();
                self.reset(Mode::Recording);
                true
            }
            Capture
                if mode == Mode::Recording
                    && self.status.count < input.capacity
                    && self.samples.last().map_or(tick == 0, |s| tick > s.tick)
                    && bounded(&input.values, input.limit) =>
            {
                self.samples.push(ReplayAuditSample {
                    tick,
                    fields: input.values,
                });
                true
            }
            Snapshot => {
                out.samples = self.samples.clone();
                true
            }
            CanLoad => valid_samples(&input.samples, input.capacity, input.limit),
            Load if valid_samples(&input.samples, input.capacity, input.limit) => {
                self.samples = input.samples;
                self.reset(Mode::Idle);
                true
            }
            Check if !self.samples.is_empty() => {
                self.reset(Mode::Checking);
                true
            }
            Verify | Finish if mode == Mode::Checking => {
                self.validate_step(tick, &input.values, input.limit, input.op == Finish)
            }
            Matches if self.status.current => {
                bounded(&input.values, input.limit)
                    && compare(
                        &self.samples[self.status.matched as usize - 1],
                        &input.values,
                    )
                    .kind
                        == ReplayDifferenceKind::None
            }
            Branch
                if matches!(mode, Mode::Checking | Mode::Passed)
                    && self.status.matched > 0
                    && (0..=self.status.checked).contains(&tick) =>
            {
                self.samples
                    .truncate(self.samples.partition_point(|s| s.tick <= tick));
                self.reset(Mode::Recording);
                true
            }
            _ => false,
        };
        let s = &mut self.status;
        s.count = self.samples.len() as i64;
        s.last = self.samples.last().map_or(-1, |s| s.tick);
        s.current = matches!(s.mode, Mode::Checking | Mode::Passed)
            && s.matched > 0
            && self.samples[s.matched as usize - 1].tick == s.checked;
        out.diverged = mode != Mode::Diverged && s.mode == Mode::Diverged;
        out.status = s.clone();
        out
    }
}
pub fn control_audit(service: &mut GameReplayAudit, input: AuditInput) -> AuditOutput {
    service.apply(input)
}

impl ArchiveLimits {
    /// Defaults of GameReplayArchiveCodec. Both token count and total text are bounded.
    pub const STANDARD: Self = Self {
        tokens: 131072,
        text: 1048576,
        commands: 16384,
        ticks: 360000,
        samples: 4096,
        fields: 128,
    };

    fn fits(&self, tokens: &[String]) -> bool {
        let mut left = self.text;
        left >= 0
            && tokens.len() as i64 <= self.tokens
            && tokens.iter().all(|t| {
                left -= character_count(t);
                left >= 0
            })
    }
    fn accepts(&self, tape: &GameCommandTape, samples: &[ReplayAuditSample]) -> bool {
        tape.ticks < i64::MAX
            && valid_samples(samples, self.samples, self.fields)
            && samples
                .last()
                .is_some_and(|s| s.tick == replay::boundary(tape.ticks, &tape.batches))
    }
}

pub fn encode_archive(archive: GameReplayArchive, limits: ArchiveLimits) -> Vec<String> {
    let GameReplayArchive {
        initial,
        tape,
        samples,
    } = archive;
    if initial.is_empty()
        || !limits.fits(&initial)
        || !limits.accepts(&tape, &samples)
        || replay::validate_tape(
            &tape,
            &tape.context,
            tape.rate,
            limits.ticks,
            limits.commands,
        ) < 0
    {
        return vec![];
    }
    let commands = replay::encode_tape(tape, limits.text);
    if commands.is_empty() {
        return vec![];
    }
    let mut records = vec!["replay-samples-1".to_owned(), samples.len().to_string()];
    for sample in samples {
        records.push(sample.tick.to_string());
        records.push(sample.fields.len().to_string());
        records.extend(replay::encode_fields(CheckpointFields {
            fields: sample.fields,
        }));
    }
    let section = |id: &str, tokens| GameSaveSection {
        id: id.to_owned(),
        tokens,
    };
    let tokens = GameSaveBundle {
        valid: true,
        sections: vec![
            section("replay-archive", vec!["1".into()]),
            section("initial", initial),
            section("commands", vec![commands]),
            section("samples", records),
        ],
    }
    .encode();
    if limits.fits(&tokens) { tokens } else { vec![] }
}

fn read_samples(tokens: &[String], limits: &ArchiveLimits) -> Option<Vec<ReplayAuditSample>> {
    let [format, count, rows @ ..] = tokens else {
        return None;
    };
    let n = parse_int(count)?;
    if format != "replay-samples-1"
        || !(1..=limits.samples).contains(&n)
        || n > (rows.len() / 7) as i64
    {
        return None;
    }
    let mut rest = rows;
    let mut samples = Vec::new();
    for _ in 0..n {
        let [tick, len, body @ ..] = rest else {
            return None;
        };
        let count = parse_int(len)?;
        if !(1..=limits.fields).contains(&count) || count > (body.len() / 5) as i64 {
            return None;
        }
        let (data, tail) = body.split_at(count as usize * 5);
        let fields = data
            .as_chunks::<5>()
            .0
            .iter()
            .map(replay::read_field)
            .collect::<Option<Vec<_>>>()?;
        samples.push(ReplayAuditSample {
            tick: parse_int(tick)?,
            fields,
        });
        rest = tail;
    }
    rest.is_empty().then_some(samples)
}
fn read_archive(tokens: &[String], limits: &ArchiveLimits) -> Option<GameReplayArchive> {
    if !limits.fits(tokens) {
        return None;
    }
    let mut sections = GameSaveBundle::decode(tokens)?
        .sections
        .into_iter()
        .map(|s| (s.id, s.tokens))
        .collect::<HashMap<_, _>>();
    if sections.len() != 4 || sections.remove("replay-archive")? != ["1"] {
        return None;
    }
    let initial = sections.remove("initial")?;
    let mut journal = sections.remove("commands")?;
    if initial.is_empty() || journal.len() != 1 {
        return None;
    }
    let document = replay::decode_tape(journal.pop()?, limits.commands, limits.ticks, limits.text);
    if !document.valid {
        return None;
    }
    let samples = read_samples(&sections.remove("samples")?, limits)?;
    limits
        .accepts(&document.tape, &samples)
        .then_some(GameReplayArchive {
            initial,
            tape: document.tape,
            samples,
        })
}
pub fn decode_archive(tokens: Vec<String>, limits: ArchiveLimits) -> ReplayArchiveDocument {
    read_archive(&tokens, &limits)
        .map(|archive| ReplayArchiveDocument {
            valid: true,
            archive,
        })
        .unwrap_or_default()
}
