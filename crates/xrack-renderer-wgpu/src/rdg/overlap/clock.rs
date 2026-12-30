//! Resolve a series of non-overlapping compute intervals from one
//! primary readback. Do not treat gaps between the regions as overlap.
use super::*;

pub(super) type Native = mpsc::Receiver<Option<[u64; 3]>>;
pub(super) struct Pending {
    pub policy: QueuePolicy,
    pub commands: Option<Box<commands::Layout>>,
    pub primary: mpsc::Receiver<Option<Vec<u64>>>,
    pub windows: Vec<(usize, Option<Native>)>,
    pub times: Option<Vec<u64>>,
    pub ready: Vec<Option<[u64; 3]>>,
}
fn receive<T>(rx: &mpsc::Receiver<Option<T>>, lane: &str) -> Result<Option<T>, String> {
    match rx.try_recv() {
        Ok(Some(value)) => Ok(Some(value)),
        Err(mpsc::TryRecvError::Empty) => Ok(None),
        Ok(None) => Err(format!("{lane} timestamp readback or calibration failed")),
        Err(mpsc::TryRecvError::Disconnected) => {
            Err(format!("{lane} timestamp sender disconnected"))
        }
    }
}
impl Pending {
    fn read(&mut self, period: f32) -> Result<Option<QueueMeasurement>, String> {
        if self.times.is_none() {
            self.times = receive(&self.primary, "primary")?;
        }
        let Some(times) = &self.times else {
            return Ok(None);
        };
        while self.ready.len() < self.windows.len() {
            let i = self.ready.len();
            let next = if let Some(rx) = &self.windows[i].1 {
                let Some(t) =
                    receive(rx, "compute").map_err(|err| format!("interval {} · {err}", i + 1))?
                else {
                    return Ok(None);
                };
                Some(t)
            } else {
                None
            };
            self.ready.push(next)
        }
        let count = self.windows.iter().map(|w| w.0).sum::<usize>();
        let (batch, commands) = times
            .split_at_checked(count)
            .ok_or("truncated primary query readback")?;
        let mut result = trace(
            batch,
            self.windows.iter().map(|w| w.0).zip(&self.ready),
            period,
            self.policy,
        )?;
        if let Some(layout) = self.commands.take() {
            let start = *batch.first().ok_or("missing primary start")?;
            let end = *batch.last().ok_or("missing primary end")?;
            let origin = self
                .ready
                .first()
                .copied()
                .flatten()
                .map_or(start, |v| start.min(v[0]));
            match layout.resolve(commands, origin, end, period) {
                Ok(groups) => result.commands = groups,
                Err(err) => result.command_error = Some(err),
            }
        } else if !commands.is_empty() {
            return Err("unused submission timestamps".into());
        }
        Ok(Some(result))
    }
}

pub(super) fn sample(
    values: &[u64],
    native: Option<[u64; 3]>,
    period: f32,
    offset: u64,
) -> Result<QueueSample, &'static str> {
    if !period.is_finite() || period <= 0. {
        return Err("invalid timestamp period");
    }
    // Convert endpoints relative to the submission origin. Rounding offsets
    // and local spans separately can overlap consecutive windows by one ns.
    let ns = |ticks: u64| (ticks as f64 * f64::from(period)).round() as u64;
    let stamp = |ticks: u64| ns(offset.saturating_add(ticks));
    if let [start, end] = *values {
        if native.is_some() {
            return Err("serial interval contains a compute queue timestamp");
        }
        if start == 0 || end <= start {
            return Err("serial timestamps are missing or non-increasing");
        }
        let a = stamp(0);
        let b = stamp(end - start);
        let span = b - a;
        if !(1..=1_000_000_000).contains(&span) {
            return Err("serial interval falls outside the valid 1 ns to 1 s range");
        }
        return Ok(QueueSample {
            policy: QueuePolicy::Serial,
            independent: false,
            gpu_ns: span,
            compute_ns: 0,
            graphics_ns: span,
            overlap_ns: 0,
            compute_range: [a, a],
            graphics_range: [a, b],
            join_range: [b, b],
        });
    }
    let (front, values) = match values {
        [start, upload, a, ..]
            if values.len() == 6 && *start != 0 && start <= upload && upload <= a =>
        {
            (Some(*start), &values[2..])
        }
        [_, _, _, _, _, _] => return Err("invalid upload timestamps"),
        _ => (None, values),
    };
    let &[a, b, c, d] = values else {
        return Err("unexpected primary query count");
    };
    if a == 0 || b < a || c < b || d < c {
        return Err("primary timestamps are missing or out of order");
    }
    let start = if let Some([first, x, y]) = native {
        #[cfg(test)]
        if std::env::var_os("XRACK_TEST_QUEUE_TRACE").is_some() {
            println!("clock,{a},{b},{c},{d},{first},{x},{y}");
        }
        if first == 0 || first > x || y <= x {
            return Err("compute timestamps are missing or out of order");
        }
        if y > c {
            return Err("compute timestamp falls after the primary join");
        }
        a.min(first)
    } else {
        a
    };
    let origin = front.map_or(start, |v| v.min(start));
    let gpu_ns = stamp(d - origin) - stamp(0);
    let range = |x, y| [stamp(x - origin), stamp(y - origin)];
    let (compute_range, graphics_range, join_range) = if let Some([_, x, y]) = native {
        (range(x, y), range(a, b), range(b, c))
    } else {
        (range(a, b), range(b, c), range(c, c))
    };
    let compute = compute_range[1] - compute_range[0];
    let graphics = graphics_range[1] - graphics_range[0];
    let overlap = compute_range[1]
        .min(graphics_range[1])
        .saturating_sub(compute_range[0].max(graphics_range[0]));
    if compute == 0 {
        return Err("compute span has zero duration");
    }
    if graphics == 0 {
        return Err("graphics span has zero duration");
    }
    if !(1..=1_000_000_000).contains(&gpu_ns) {
        return Err("interval falls outside the valid 1 ns to 1 s range");
    }
    Ok(QueueSample {
        policy: if native.is_some() {
            QueuePolicy::Overlap
        } else {
            QueuePolicy::Serial
        },
        compute_range,
        graphics_range,
        join_range,
        independent: native.is_some(),
        gpu_ns,
        compute_ns: compute,
        graphics_ns: graphics,
        overlap_ns: overlap,
    })
}

fn trace<'a>(
    times: &[u64],
    windows: impl ExactSizeIterator<Item = (usize, &'a Option<[u64; 3]>)>,
    period: f32,
    policy: QueuePolicy,
) -> Result<QueueMeasurement, String> {
    let mut intervals = Vec::with_capacity(windows.len());
    let mut first = None;
    let mut end = 0;
    let mut start = 0usize;
    for (i, (width, &native)) in windows.enumerate() {
        let next = start
            .checked_add(width)
            .ok_or("queue query count overflow")?;
        let data = times.get(start..next).ok_or("truncated queue readback")?;
        let begin = *data.first().ok_or("empty queue interval")?;
        let origin = native.map_or(begin, |t| t[0].min(begin));
        if origin < end {
            return Err(format!(
                "interval {} starts before the previous interval completed",
                i + 1
            ));
        }
        let offset = origin - *first.get_or_insert(origin);
        let mut reading = sample(data, native, period, offset)
            .map_err(|reason| format!("interval {} · {reason}", i + 1))?;
        if reading.independent != (policy != QueuePolicy::Serial) {
            return Err("queue assignment differs from the measured policy".into());
        }
        end = *data.last().ok_or("empty queue interval")?;
        reading.policy = policy;
        intervals.push(reading);
        start = next;
    }
    if start != times.len() {
        return Err("surplus primary timestamps".into());
    }
    let mut summary = *intervals.first().ok_or("missing queue intervals")?;
    let last = intervals.last().ok_or("missing queue intervals")?;
    let ticks = end
        .checked_sub(first.ok_or("missing submission origin")?)
        .ok_or("submission ends before its origin")?;
    summary.gpu_ns = (ticks as f64 * f64::from(period)).round() as u64;
    if !(1..=1_000_000_000).contains(&summary.gpu_ns) {
        return Err("submission falls outside the valid 1 ns to 1 s range".into());
    }
    summary.compute_range[1] = last.compute_range[1];
    summary.graphics_range[1] = last.graphics_range[1];
    summary.join_range[1] = last.join_range[1];
    for v in intervals.iter().skip(1) {
        summary.compute_ns += v.compute_ns;
        summary.graphics_ns += v.graphics_ns;
        summary.overlap_ns += v.overlap_ns;
    }
    Ok(QueueMeasurement {
        summary,
        intervals,
        commands: Vec::new(),
        command_error: None,
    })
}

#[test]
fn rdg_multiple_intervals_exclude_intervening_work_and_retain_async_replies() {
    let (a, b) = mpsc::sync_channel(1);
    let (c, d) = mpsc::sync_channel(1);
    let (e, f) = mpsc::sync_channel(1);
    a.send(Some(vec![20, 35, 45, 60, 80, 85, 90, 115, 130, 150]))
        .unwrap();
    c.send(Some([10, 15, 40])).unwrap();
    let mut pending = Pending {
        policy: QueuePolicy::Overlap,
        primary: b,
        windows: vec![(4, Some(d)), (6, Some(f))],
        times: None,
        commands: None,
        ready: Vec::new(),
    };
    assert!(pending.read(1.).unwrap().is_none());
    e.send(Some([86, 95, 120])).unwrap();
    let QueueMeasurement {
        summary: total,
        intervals: details,
        ..
    } = pending.read(1.).unwrap().unwrap();
    assert_eq!(details.len(), 2);
    assert_eq!(details[1].compute_range, [85, 110]);
    assert_eq!(
        (
            total.gpu_ns,
            total.compute_ns,
            total.graphics_ns,
            total.overlap_ns
        ),
        (140, 50, 40, 35)
    );
    assert!(
        trace(
            &[20, 35, 45, 60, 55, 65, 70, 85],
            [(4, &Some([10, 15, 40])), (4, &Some([50, 60, 69]))].into_iter(),
            1.,
            QueuePolicy::Overlap,
        )
        .unwrap_err()
        .contains("interval 2 starts")
    );
}

#[test]
fn rdg_fractional_ticks_round_once_across_forks() {
    let QueueMeasurement {
        summary: sample,
        intervals: details,
        ..
    } = trace(
        &[1, 4, 4, 7],
        [(2, &None), (2, &None)].into_iter(),
        0.5,
        QueuePolicy::Serial,
    )
    .unwrap();
    assert_eq!(sample.gpu_ns, 3);
    assert_eq!(details[0].graphics_range, [0, 2]);
    assert_eq!(details[1].graphics_range, [2, 3]);
    assert_eq!(sample.graphics_ns, 3);
}

/// A whole submission and its constituent fork intervals in the same
/// time domain. Intervals exclude the gaps between successive forks.
#[derive(Clone, Debug)]
pub struct QueueMeasurement {
    pub summary: QueueSample,
    pub intervals: Vec<QueueSample>,
    /// Physical commands, available for inspected frames outside calibration.
    pub commands: Vec<QueueCommand>,
    pub command_error: Option<String>,
}
enum Reading {
    Waiting(Pending, f32),
    Ready(std::sync::Arc<QueueMeasurement>),
    Failed(String),
}
/// A clonable, nonblocking receipt. It only holds timestamp channels and
/// resolved numbers. Polling it does not commit samples to the optimizer.
#[derive(Clone)]
pub struct QueueTiming {
    id: usize,
    state: std::sync::Arc<std::sync::Mutex<Reading>>,
}
impl QueueTiming {
    pub(super) fn new(data: Pending, period: f32) -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            state: std::sync::Arc::new(std::sync::Mutex::new(Reading::Waiting(data, period))),
        }
    }
    pub fn id(&self) -> usize {
        self.id
    }
    /// Call after normal device progress. None means the batch is pending.
    /// A rejected clock or failed transfer never produces an estimated cost.
    pub fn poll(&self) -> Result<Option<std::sync::Arc<QueueMeasurement>>, String> {
        let mut state = match self.state.try_lock() {
            Ok(data) => data,
            Err(std::sync::TryLockError::WouldBlock) => return Ok(None),
            Err(_) => return Err("queue receipt lock failed".into()),
        };
        if let Reading::Waiting(data, period) = &mut *state {
            *state = match data.read(*period) {
                Ok(Some(item)) => Reading::Ready(std::sync::Arc::new(item)),
                Ok(None) => return Ok(None),
                Err(reason) => Reading::Failed(reason),
            };
        }
        match &*state {
            Reading::Ready(result) => Ok(Some(result.clone())),
            Reading::Failed(reason) => Err(reason.clone()),
            Reading::Waiting(..) => Ok(None),
        }
    }
}

impl QueueMeasurement {
    pub(in crate::rdg) fn event(&self, id: usize) -> serde_json::Value {
        let v = self.summary;
        serde_json::json!({"type":"queues","timing_id":id,"policy":format!("{:?}",v.policy),
            "independent":v.independent,"gpu_ns":v.gpu_ns,
            "compute_ns":v.compute_ns,"graphics_ns":v.graphics_ns,"overlap_ns":v.overlap_ns,
            "commands":self.commands.iter().map(QueueCommand::json).collect::<Vec<_>>(),
            "command_error":self.command_error,
            "intervals":self.intervals.iter().map(|s|serde_json::json!({"compute":s.compute_range,"graphics":s.graphics_range,"join":s.join_range})).collect::<Vec<_>>()
        })
    }
}

/// Only the submission owner advances or expires a live policy trial.
pub(super) struct Tracked {
    pub auto: bool,
    pub age: u8,
    pub receipt: QueueTiming,
}

#[test]
fn rdg_queue_receipts_follow_submission_even_when_resolved_in_reverse() {
    fn issue() -> (mpsc::SyncSender<Option<Vec<u64>>>, QueueTiming, Insights) {
        let (tx, rx) = mpsc::sync_channel(1);
        let (receipt, report) = capture(|| {
            let receipt = QueueTiming::new(
                Pending {
                    policy: QueuePolicy::Serial,
                    primary: rx,
                    windows: vec![(2, None)],
                    times: None,
                    commands: None,
                    ready: Vec::new(),
                },
                1.,
            );
            inspect::frame::queue(&receipt);
            receipt
        });
        (tx, receipt, report)
    }
    let (a, first, before) = issue();
    let (b, second, after) = issue();
    assert_ne!(first.id(), second.id());
    assert_eq!(before.json()["pending_timings"], 1);
    b.send(Some(vec![5, 13])).unwrap();
    let event = |report: &Insights| {
        report.json()["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["type"] == "queues")
            .cloned()
    };
    assert!(event(&before).is_none());
    assert_eq!(event(&after).unwrap()["gpu_ns"], 8);
    let one = second.poll().unwrap().unwrap();
    assert!(std::sync::Arc::ptr_eq(
        &one,
        &second.poll().unwrap().unwrap()
    ));
    a.send(Some(vec![2, 5])).unwrap();
    assert_eq!(event(&before).unwrap()["gpu_ns"], 3);
    assert_eq!(event(&after).unwrap()["timing_id"], second.id());
    assert_eq!(before.json()["pending_timings"], 0);
    let (c, bad, report) = issue();
    c.send(Some(vec![31, 30])).unwrap();
    let reason = bad.poll().unwrap_err();
    assert_eq!(bad.poll().unwrap_err(), reason);
    assert!(reason.contains("serial timestamps"));
    let data = report.json();
    let rejected = data["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["type"] == "rejected_clock")
        .unwrap();
    assert_eq!(rejected["type"], "rejected_clock");
    assert_eq!(rejected["reason"], reason);
    assert_eq!(rejected["timing_id"], bad.id());
    assert!(event(&report).is_none());
    assert_eq!(report.json()["pending_timings"], 0);
}

#[test]
fn rdg_clock_diagnostics_explain_dead_receivers_and_malformed_ranges() {
    let (tx, rx) = mpsc::sync_channel::<Option<[u64; 3]>>(1);
    assert!(receive(&rx, "compute").unwrap().is_none());
    tx.send(None).unwrap();
    assert!(receive(&rx, "compute").unwrap_err().contains("readback"));
    drop(tx);
    assert!(
        receive(&rx, "compute")
            .unwrap_err()
            .contains("disconnected")
    );
    let reason = |data: &[u64], native| {
        trace(
            data,
            [(data.len(), &Some(native))].into_iter(),
            1.,
            QueuePolicy::Overlap,
        )
        .unwrap_err()
    };
    assert!(reason(&[1, 1, 8, 10], [2, 3, 6]).contains("graphics span has zero duration"));
    assert!(reason(&[1, 4, 8, 10], [2, 3, 9]).contains("after the primary join"));
    assert!(reason(&[1, 4, 8, 10], [2, 6, 5]).contains("compute timestamps"));
    assert!(
        trace(&[1, 2], [(4, &None)].into_iter(), 1., QueuePolicy::Serial)
            .unwrap_err()
            .contains("truncated")
    );
}
