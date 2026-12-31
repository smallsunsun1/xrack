//! Whole-frame SSA. The host validates resource versions and access contracts.
//! XRG owns liveness, ready-list ordering, queue clocks and reuse proposals.
//! No native module or device handle survives this call.
use super::native::with_session;
use crate::xrg_ffi::{XrgFrame, XrgIssue, xrackXrgFrame};
use std::{collections::BTreeMap, ffi::CStr, ops::Range};

#[derive(Debug)]
pub struct Resource<'a> {
    pub name: &'a str,
    pub units: u64,
    pub bytes: u64,
    /// Zero means imported or ineligible for descriptor reuse.
    pub storage: u32,
    pub imported: bool,
    pub exported: bool,
    /// Final writers of the exported subresources.
    pub writers: Vec<usize>,
}

#[derive(Debug)]
pub struct Access {
    pub resource: usize,
    /// A canonical interval. Split overlapping uses at all access boundaries.
    pub range: Range<u64>,
    pub bytes: u64,
    pub state: u32,
    pub reads: bool,
    pub writes: bool,
}

/// Certified filter entry points. Other programs have no fusion role.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    None,
    Stencil,
    Point,
}

#[derive(Default, Debug)]
pub struct Task<'a> {
    pub name: &'a str,
    /// Consuming a version keeps its producer alive.
    pub inputs: Vec<usize>,
    /// Physical hazards only constrain surviving work.
    pub barriers: Vec<usize>,
    pub accesses: Vec<Access>,
    pub compute: bool,
    pub pinned: bool,
    pub nanoseconds: Option<u64>,
    pub filter: Filter,
}

#[derive(Default)]
pub struct Frame<'a> {
    pub resources: Vec<Resource<'a>>,
    pub tasks: Vec<Task<'a>>,
    pub outputs: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Issue {
    pub task: usize,
    pub compute: bool,
    pub ready: u64,
    pub critical: u64,
    pub previous: Option<usize>,
}

#[derive(Debug)]
pub struct Schedule {
    pub order: Vec<Issue>,
    pub predecessor: Vec<Option<usize>>,
    pub span: u64,
    pub allocated: u64,
    pub read_bytes: u64,
    pub written_bytes: u64,
    pub waits: u32,
    pub measured: bool,
    pub dump: String,
}

impl Frame<'_> {
    pub fn compile(&self, dump: bool) -> Result<Schedule, String> {
        if self.resources.len().max(self.tasks.len()) > i32::MAX as usize {
            return Err("XRG frame is too large".into());
        }
        with_session(|session| {
            let mut module = session.build(|root| {
                let ops = crate::xrg_ops::Builder(root);
                let mut resources = Vec::with_capacity(self.resources.len());
                for (id, r) in self.resources.iter().enumerate() {
                    if r.units == 0
                        || (r.imported && r.storage != 0)
                        || (!r.exported && !r.writers.is_empty())
                    {
                        return Err(format!("invalid XRG frame resource {}", r.name));
                    }
                    // Labels have no scheduling semantics. Avoid permanently
                    // interning per-frame strings in a reusable MLIR context.
                    let label = if dump { r.name } else { "" };
                    let handle = ops.resource(id as u32, r.storage, r.units, r.bytes, label)?;
                    resources.push((handle, None));
                }
                let mut tasks = Vec::with_capacity(self.tasks.len());
                let mut inputs = Vec::new();
                let mut views = BTreeMap::new();
                for (id, t) in self.tasks.iter().enumerate() {
                    inputs.clear();
                    for &input in &t.inputs {
                        inputs.push(*tasks.get(input).ok_or("invalid XRG task input")?);
                    }
                    let task = ops.task(
                        &inputs,
                        id as u32,
                        u32::from(t.compute),
                        match t.filter {
                            Filter::None => 0,
                            Filter::Stencil => 10,
                            Filter::Point => 11,
                        },
                        u32::from(t.pinned),
                        0,
                        if dump { t.name } else { "" },
                    )?;
                    for &prior in &t.barriers {
                        ops.barrier(
                            *tasks.get(prior).ok_or("invalid XRG order constraint")?,
                            task,
                        )?;
                    }
                    if let Some(ns) = t.nanoseconds {
                        if !(1..=1_000_000_000).contains(&ns) {
                            return Err(format!("invalid GPU time at {}", t.name));
                        }
                        ops.profile(task, ns)?;
                    }
                    for a in &t.accesses {
                        let r = self
                            .resources
                            .get(a.resource)
                            .ok_or("missing XRG resource")?;
                        if a.range.is_empty()
                            || a.range.end > r.units
                            || a.bytes > r.bytes
                            || !(a.reads || a.writes)
                        {
                            return Err(format!("invalid XRG access at {}", t.name));
                        }
                        // Most allocations have a single whole view. Reserve
                        // ordered range lookup for sliced buffers and planes.
                        let (allocation, whole) = &mut resources[a.resource];
                        let slot = if a.range.start == 0 && a.range.end == r.units {
                            whole
                        } else {
                            views
                                .entry((a.resource, a.range.start, a.range.end))
                                .or_default()
                        };
                        let (view, bytes) = if let Some(value) = *slot {
                            value
                        } else {
                            let v = ops.view(*allocation, a.range.start, a.range.end, a.bytes)?;
                            *slot = Some((v, a.bytes));
                            (v, a.bytes)
                        };
                        if bytes != a.bytes {
                            return Err("inconsistent XRG view size".into());
                        }
                        ops.access(task, view, a.state, a.reads, a.writes)?;
                    }
                    tasks.push(task);
                }
                for (r, (allocation, _)) in self.resources.iter().zip(resources) {
                    if r.imported || r.exported {
                        inputs.clear();
                        for &i in &r.writers {
                            inputs.push(*tasks.get(i).ok_or("invalid XRG history writer")?);
                        }
                        ops.history(allocation, &inputs, r.imported, r.exported)?;
                    }
                }
                inputs.clear();
                for &id in &self.outputs {
                    inputs.push(*tasks.get(id).ok_or("invalid XRG output")?);
                }
                ops.outputs(&inputs)
            })?;
            let mut issues = vec![
                XrgIssue {
                    task: u32::MAX,
                    lane: 0,
                    previous: u32::MAX,
                    ready: 0,
                    critical: 0
                };
                self.tasks.len()
            ];
            let mut predecessor = vec![u32::MAX; self.resources.len()];
            let mut frame = XrgFrame {
                issues: issues.as_mut_ptr(),
                predecessor: predecessor.as_mut_ptr(),
                tasks: issues.len(),
                resources: predecessor.len(),
                span: 0,
                allocated: 0,
                reads: 0,
                writes: 0,
                waits: 0,
                measured: false,
            };
            // SAFETY: Both vectors live for the duration of the synchronous
            // call and have exactly the supplied capacities. No SSA value or
            // borrowed diagnostic is retained after the session.
            let result = unsafe { xrackXrgFrame(module.as_raw_mut(), &mut frame, i32::from(dump)) };
            let copy = |s: *const std::ffi::c_char| {
                if s.is_null() {
                    return String::new();
                }
                // SAFETY: XrgResult strings are terminated and valid until
                // the next invocation on this thread.
                unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned()
            };
            if !result.error.is_null() {
                return Err(copy(result.error));
            }
            let mut order = Vec::with_capacity(result.tasks.min(issues.len()));
            let mut seen = vec![false; issues.len()];
            for q in issues
                .get(..result.tasks)
                .ok_or("excess XRG queue instructions")?
            {
                let id = q.task as usize;
                let t = self.tasks.get(id).ok_or("unknown XRG task")?;
                if seen[id]
                    || t.inputs.iter().any(|&i| !seen[i])
                    || q.lane != u32::from(t.compute)
                    || q.critical == 0
                    || frame.measured != t.nanoseconds.is_some()
                {
                    return Err(format!("invalid XRG issue for {}", t.name));
                }
                let previous = (q.previous != u32::MAX).then_some(q.previous as usize);
                if let Some(p) = previous
                    && (t.filter != Filter::Point
                        || t.inputs != [p]
                        || !seen[p]
                        || self.tasks[p].filter == Filter::None
                        || self.tasks[p].compute != t.compute)
                {
                    return Err("invalid XRG filter predecessor".into());
                }
                seen[id] = true;
                order.push(Issue {
                    task: id,
                    compute: t.compute,
                    previous,
                    ready: q.ready,
                    critical: q.critical,
                });
            }
            if self
                .outputs
                .iter()
                .chain(self.resources.iter().flat_map(|r| &r.writers))
                .any(|&i| !seen[i])
            {
                return Err("XRG dropped a live output".into());
            }
            let mut consumed = vec![false; predecessor.len()];
            let predecessor = predecessor
                .into_iter()
                .enumerate()
                .map(|(next, id)| {
                    if id == u32::MAX {
                        return Ok(None);
                    }
                    let i = id as usize;
                    let r = self.resources.get(i).ok_or("unknown XRG allocation")?;
                    if i == next
                        || r.exported
                        || r.storage == 0
                        || consumed[i]
                        || r.storage != self.resources[next].storage
                        || r.bytes != self.resources[next].bytes
                    {
                        return Err("invalid XRG alias".to_string());
                    }
                    consumed[i] = true;
                    Ok(Some(i))
                })
                .collect::<Result<_, String>>()?;
            Ok(Schedule {
                order,
                predecessor,
                span: frame.span,
                allocated: frame.allocated,
                read_bytes: frame.reads,
                written_bytes: frame.writes,
                waits: frame.waits,
                measured: frame.measured,
                dump: copy(result.dump),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resource(bytes: u64) -> Resource<'static> {
        Resource {
            name: "plane",
            units: bytes,
            bytes,
            storage: 1,
            imported: false,
            exported: false,
            writers: Vec::new(),
        }
    }

    fn write(id: usize, compute: bool) -> Task<'static> {
        Task {
            name: "work",
            accesses: vec![Access {
                resource: id,
                range: 0..4,
                bytes: 4,
                state: 1,
                reads: false,
                writes: true,
            }],
            compute,
            ..Task::default()
        }
    }

    #[test]
    fn frame_history_only_retains_reaching_writers() -> Result<(), String> {
        let mut f = Frame {
            resources: vec![resource(1 << 35), resource(1 << 35), resource(1 << 35)],
            tasks: vec![
                write(0, false),
                write(1, false),
                write(2, false),
                write(1, false),
            ],
            outputs: vec![0, 2],
        };
        f.tasks[1].name = "obsolete";
        f.tasks[3].barriers.push(1);
        f.tasks[3].barriers.push(2);
        f.tasks[2].accesses[0].range = (1 << 34)..(1 << 34) + 4;
        for i in [1, 3] {
            f.tasks[i].accesses[0].range = 0..1 << 35;
            f.tasks[i].accesses[0].bytes = 1 << 35;
        }
        f.resources[1].exported = true;
        f.resources[1].writers.push(3);
        let s = f.compile(true)?;
        assert_eq!(
            s.order.iter().map(|i| i.task).collect::<Vec<_>>(),
            [0, 2, 3]
        );
        assert_eq!(s.allocated, 1 << 35);
        assert_eq!(s.predecessor, [None, Some(2), Some(0)]);
        assert_eq!(s.written_bytes, (1 << 35) + 8);
        assert!(!s.measured);
        let scheduled = s
            .dump
            .split_once("// Scheduled frame")
            .ok_or("missing dump")?
            .1;
        assert!(!scheduled.contains("obsolete"));
        assert!(scheduled.contains("\"plane\"") && scheduled.contains("\"work\""));
        for name in [
            "resource", "view", "access", "barrier", "history", "queue", "variant", "alias",
        ] {
            assert!(scheduled.contains(&format!("xrg.{name}")), "{name}");
        }
        Ok(())
    }

    #[test]
    fn frame_history_rejects_stale_missing_or_nonwriting_producers() -> Result<(), String> {
        let mut f = Frame {
            resources: vec![resource(8)],
            tasks: (0..4).map(|_| write(0, false)).collect(),
            outputs: Vec::new(),
        };
        f.tasks[1].accesses[0].range = 4..8;
        f.tasks[3].accesses[0].writes = false;
        f.tasks[3].accesses[0].reads = true;
        f.tasks[3].inputs.push(2);
        f.resources[0].exported = true;
        for writers in [vec![0, 1], vec![2], vec![1, 3], vec![1, 2, 2]] {
            f.resources[0].writers = writers;
            assert!(f.compile(false).is_err());
        }
        f.resources[0].writers = vec![2, 1];
        let s = f.compile(false)?;
        assert_eq!(s.order.len(), 2);
        assert!(s.order.iter().all(|i| i.task == 1 || i.task == 2));
        f.tasks[1].accesses[0].range = 3..7;
        assert!(f.compile(false).is_err());
        f.tasks[1].accesses[0].range = 5..8;
        f.tasks[1].accesses[0].bytes = 3;
        assert!(f.compile(false).is_err());
        f.resources[0].imported = true;
        f.resources[0].storage = 0;
        assert_eq!(f.compile(false)?.order.len(), 2);
        Ok(())
    }

    #[test]
    fn frame_alias_waits_for_all_readers_and_uses_complete_profiles() -> Result<(), String> {
        let mut f = Frame {
            resources: vec![resource(4), resource(4)],
            tasks: vec![
                write(0, false),
                write(0, true),
                write(0, false),
                write(1, false),
            ],
            outputs: vec![1, 2, 3],
        };
        for id in [1, 2] {
            let t = &mut f.tasks[id];
            t.inputs.push(0);
            t.accesses[0].reads = true;
            t.accesses[0].writes = false;
        }
        f.tasks[3].barriers.push(2);
        for (task, time) in f.tasks.iter_mut().zip([3, 100, 2, 20]) {
            task.nanoseconds = Some(time);
        }
        let s = f.compile(true)?;
        assert!(s.measured && s.dump.contains("xrg.profile"));
        assert_eq!(
            (s.span, s.waits, s.read_bytes, s.written_bytes),
            (103, 1, 8, 8)
        );
        assert_eq!(s.predecessor, [None, None]);
        assert_eq!(s.allocated, 8);
        f.tasks[3].barriers.push(1);
        let s = f.compile(false)?;
        assert_eq!(s.predecessor, [None, Some(0)]);
        assert_eq!((s.span, s.waits, s.allocated), (123, 2, 4));
        f.tasks[2].nanoseconds = None;
        assert!(f.compile(false).is_err());
        f.tasks[2].nanoseconds = Some(2);
        f.tasks[1].accesses[0].range = 3..5;
        assert!(f.compile(false).is_err());
        f.tasks[1].accesses[0].range = 0..4;
        f.tasks[1].inputs.push(3);
        assert!(f.compile(false).is_err());
        Ok(())
    }

    #[test]
    fn frame_no_tasks_and_no_resources_are_valid() -> Result<(), String> {
        let empty = Frame::default().compile(false)?;
        assert_eq!((empty.order.len(), empty.span), (0, 0));
        let f = Frame {
            tasks: vec![Task {
                name: "fence",
                pinned: true,
                ..Task::default()
            }],
            outputs: vec![0],
            ..Frame::default()
        };
        let s = f.compile(false)?;
        assert_eq!(s.order.len(), 1);
        assert_eq!(s.allocated, 0);
        Ok(())
    }
}
