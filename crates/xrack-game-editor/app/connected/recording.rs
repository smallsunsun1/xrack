//! Record only accepted fixed-step batches. Frame presentation and failed
//! requests never enter the tape. One output file represents one trial.
use super::{Input, invalid};
use std::{io, path::PathBuf};
use xrack_game_editor::TrialBatch;

pub(super) struct Capture {
    output: PathBuf,
    started: bool,
    stopped: bool,
    discontinuity: bool,
    tick: u64,
    steps: u32,
    bytes: usize,
    batches: Vec<TrialBatch>,
}

impl Capture {
    pub fn new(output: PathBuf) -> io::Result<Self> {
        if output.try_exists()? {
            return Err(invalid("Choose a new trial input file"));
        }
        Ok(Self {
            output,
            started: false,
            stopped: false,
            discontinuity: false,
            tick: 0,
            steps: 0,
            bytes: 2,
            batches: vec![],
        })
    }
    pub fn start(&mut self, tick: u64) {
        if self.started {
            self.invalidate();
            return;
        }
        self.tick = tick;
        self.started = true;
    }
    pub fn invalidate(&mut self) {
        if !self.stopped {
            self.discontinuity = true;
        }
    }
    pub fn pending(&self, steps: u32, events: &[Input]) -> Option<TrialBatch> {
        (self.started && !self.stopped && !self.discontinuity && (steps != 0 || !events.is_empty()))
            .then(|| TrialBatch {
                steps,
                events: events.to_vec(),
            })
    }
    pub fn accept(&mut self, batch: TrialBatch, tick: u64) {
        if self.stopped || self.discontinuity {
            return;
        }
        let Ok(data) = serde_json::to_vec(&batch) else {
            self.invalidate();
            return;
        };
        self.bytes += data.len() + usize::from(!self.batches.is_empty());
        if tick.checked_sub(self.tick) != Some(u64::from(batch.steps))
            || batch.steps > TrialBatch::MAX_TICKS - self.steps
            || self.batches.len() >= TrialBatch::MAX_BATCHES
            || self.bytes > TrialBatch::MAX_BYTES
        {
            self.invalidate();
            return;
        }
        self.tick = tick;
        self.steps += batch.steps;
        self.batches.push(batch);
    }
    pub fn finish(&mut self) -> io::Result<()> {
        if self.stopped {
            return Ok(());
        }
        if self.discontinuity {
            return Err(invalid(
                "Trial changed timeline or exceeded recording limits. No input file was written.",
            ));
        }
        TrialBatch::write_new(&self.output, &self.batches, self.steps)?;
        self.stopped = true;
        println!(
            "Recorded {} ticks in {} batches to {}",
            self.steps,
            self.batches.len(),
            self.output.display()
        );
        Ok(())
    }
}
