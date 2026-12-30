//! Durations are expressed in nanoseconds. A gap between timestamp
//! intervals includes uninstrumented work and must not be called idle time.
use super::*;
use serde_json::{Value, json};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuSpan {
    pub elapsed_ns: u64,
    pub covered_ns: u64,
    pub largest_gap_ns: u64,
    pub gap_start_ns: u64,
}
impl GpuSpan {
    pub fn unlabelled_ns(self) -> u64 {
        self.elapsed_ns.saturating_sub(self.covered_ns)
    }
    pub fn json(self) -> Value {
        json!({"elapsed_ns":self.elapsed_ns,"covered_ns":self.covered_ns,
            "unlabelled_ns":self.unlabelled_ns(),"largest_gap_ns":self.largest_gap_ns,"gap_start_ns":self.gap_start_ns})
    }
}
impl Insights {
    pub fn gpu_span(&self) -> Option<GpuSpan> {
        let mut intervals = self.timeline.iter().map(|t| (t.2, t.3)).collect::<Vec<_>>();
        intervals.sort_unstable();
        let &(start, mut end) = intervals.first()?;
        let mut stats = GpuSpan {
            covered_ns: end.checked_sub(start)?,
            ..Default::default()
        };
        for &(lo, hi) in &intervals[1..] {
            if hi < lo {
                return None;
            }
            let gap = lo.saturating_sub(end);
            if gap > stats.largest_gap_ns {
                stats.largest_gap_ns = gap;
                stats.gap_start_ns = end;
            }
            stats.covered_ns += hi.saturating_sub(lo.max(end));
            end = end.max(hi);
        }
        stats.elapsed_ns = end.checked_sub(start)?;
        (stats.elapsed_ns > 0).then_some(stats)
    }
    /// Match repeated pass names within the same domain by occurrence.
    /// Missing passes are reported separately from changed measurements.
    pub fn compare(&self, reference: &Self) -> Value {
        fn durations(report: &Insights) -> BTreeMap<(&str, &str, usize), u64> {
            let mut occurrences = BTreeMap::new();
            let mut times = BTreeMap::new();
            for (domain, name, start, end) in &report.timeline {
                let instance = occurrences.entry((domain, name)).or_insert(0);
                if end >= start {
                    times.insert((domain.as_str(), name.as_str(), *instance), end - start);
                }
                *instance += 1;
            }
            times
        }
        let before = durations(reference);
        let after = durations(self);
        let keys = before
            .keys()
            .chain(after.keys())
            .copied()
            .collect::<BTreeSet<_>>();
        let mut diffs=keys.into_iter().map(|k|{
            let prior=before.get(&k).copied();
            let current=after.get(&k).copied();
            let delta=current.zip(prior).map(|(x,y)|i128::from(x)-i128::from(y));
            (delta,json!({"domain":k.0,"name":k.1,"instance":k.2,"old_ns":prior,"new_ns":current,"delta_ns":delta}))
        }).collect::<Vec<_>>();
        diffs.sort_by_key(|p| std::cmp::Reverse(p.0));
        json!({"before":reference.gpu_span().map(GpuSpan::json),
            "after":self.gpu_span().map(GpuSpan::json),"changes":diffs.into_iter().map(|p|p.1).collect::<Vec<_>>()})
    }
}
/// Return a heaviest dependency path. Use GPU costs only for a complete
/// one-to-one ordered correspondence with the captured commands. A partial
/// timeline cannot bias the path toward instrumented regions.
/// Validate the exact pass membership of each physical command before
/// using its weight. A partially observed frame retains the logical path.
fn groups<'a>(
    plan: &Plan,
    commands: &'a [QueueCommand],
) -> Option<BTreeMap<usize, (usize, &'a QueueCommand)>> {
    if commands.is_empty() {
        return None;
    }
    let mut by_head = BTreeMap::new();
    for (i, item) in commands.iter().enumerate() {
        let head = *item.passes.first()?;
        if item.passes.len() != item.labels.len()
            || item.range[0] >= item.range[1]
            || by_head.insert(head, (i + 1, item)).is_some()
        {
            return None;
        }
    }
    let mut pos = 0;
    let mut count = 0;
    while pos < plan.passes.len() {
        let (_, command) = by_head.get(&plan.passes[pos].index)?;
        for (&id, label) in command.passes.iter().zip(&command.labels) {
            let pass = plan.passes.get(pos)?;
            if pass.index != id
                || pass.name != *label
                || pass.on_compute != command.independent
                || pass.pipe != command.pipe
            {
                return None;
            }
            pos += 1;
        }
        count += 1;
    }
    (count == commands.len()).then_some(by_head)
}

fn path(plan: &Plan, timeline: &[(String, String, u64, u64)], commands: &[QueueCommand]) -> Value {
    let observed = groups(plan, commands);
    let timed = !timeline.is_empty()
        && plan.passes.len() == timeline.len()
        && plan
            .passes
            .iter()
            .zip(timeline)
            .all(|(p, (_, label, a, b))| &p.name == label && b >= a);
    let mut best = BTreeMap::<usize, (u64, usize, usize)>::new();
    let mut links = Vec::new();
    let mut tail = None;
    let mut maximum = (0u64, 0usize);
    let mut i = 0;
    while i < plan.passes.len() {
        let head = plan.passes[i].index;
        let (width, weight, number) = if let Some(groups) = &observed {
            let (n, group) = groups[&head];
            (group.passes.len(), group.range[1] - group.range[0], Some(n))
        } else {
            let duration = if timed {
                timeline[i].3 - timeline[i].2
            } else {
                1
            };
            (1, duration, None)
        };
        let members = &plan.passes[i..i + width];
        // Insert all members only after visiting all incoming edges. An
        // internal edge can never add this group's own duration twice.
        let prev = members
            .iter()
            .flat_map(|p| &p.dependencies)
            .filter_map(|id| best.get(id))
            .copied()
            .max();
        let (duration, count, _) = prev.unwrap_or_default();
        let candidate = (duration.saturating_add(weight), count + 1);
        let link = links.len();
        links.push((members, number, prev.map(|v| v.2)));
        for task in members {
            best.insert(task.index, (candidate.0, candidate.1, link));
        }
        if candidate > maximum {
            maximum = candidate;
            tail = Some(link);
        }
        i += width;
    }
    let mut ordered = Vec::with_capacity(maximum.1);
    let mut physical = Vec::new();
    while let Some(index) = tail {
        let (members, id, prior) = links[index];
        ordered.extend(members.iter().rev().map(|p| p.index));
        physical.extend(id);
        tail = prior;
    }
    ordered.reverse();
    physical.reverse();
    json!({"tasks":ordered,"groups":physical,"work_ns":(observed.is_some() || timed).then_some(maximum.0)})
}

#[test]
fn rdg_physical_path_requires_exact_groups_and_counts_merged_time_once() -> Result<(), String> {
    let mut g = FrameGraph::default();
    let a = g.pass("repeat", Pipe::Graphics, [], true);
    let b = g.pass("repeat", Pipe::Graphics, [], true);
    let c = g.pass("repeat", Pipe::Graphics, [], true);
    let other = g.pass("repeat", Pipe::Graphics, [], true);
    g.depends_on(b, a)?;
    g.depends_on(c, b)?;
    let plan = g.compile(false)?;
    let group = |passes: Vec<usize>, range| QueueCommand {
        labels: vec!["repeat".into(); passes.len()],
        passes,
        range,
        independent: false,
        pipe: Pipe::Graphics,
    };
    let mut commands = vec![
        group(vec![other], [0, 11]),
        group(vec![a, b], [3, 12]),
        group(vec![c], [16, 21]),
    ];
    let measured = path(&plan, &[], &commands);
    assert_eq!(measured["groups"], json!([2, 3]));
    assert_eq!(measured["tasks"], json!([a, b, c]));
    assert_eq!(measured["work_ns"], 14);
    assert!(path(&plan, &[], &commands[1..])["work_ns"].is_null());
    commands[0].range = [0, 16];
    assert_eq!(path(&plan, &[], &commands)["tasks"], json!([other]));
    commands[1].passes.reverse();
    assert!(path(&plan, &[], &commands)["work_ns"].is_null());
    commands[1].passes.reverse();
    commands[1].independent = true;
    assert!(path(&plan, &[], &commands)["work_ns"].is_null());
    commands[1].independent = false;
    commands[2].range = [1, 1];
    assert!(path(&plan, &[], &commands)["work_ns"].is_null());
    Ok(())
}

#[test]
fn rdg_inspect_path_requires_complete_ordered_timings() -> Result<(), String> {
    let mut g = FrameGraph::default();
    let a = g.pass("repeated", Pipe::Graphics, [], true);
    g.pass("culled", Pipe::Graphics, [], false);
    let b = g.pass("repeated", Pipe::Graphics, [], true);
    let c = g.pass("independent", Pipe::Compute, [], true);
    let d = g.pass("join", Pipe::Graphics, [], true);
    g.depends_on(b, a)?;
    g.depends_on(d, b)?;
    g.depends_on(d, c)?;
    let p = g.compile(false)?;
    assert_eq!(path(&p, &[], &[])["tasks"], json!([a, b, d]));
    let mut timeline = vec![
        ("repeated", 3, 8),
        ("repeated", 7, 10),
        ("independent", 4, 18),
        ("join", 18, 22),
    ]
    .into_iter()
    .map(|(label, a, b)| (String::new(), label.to_owned(), a, b))
    .collect::<Vec<_>>();
    let weighted = path(&p, &timeline, &[]);
    assert_eq!(weighted["tasks"], json!([c, d]));
    assert_eq!(weighted["work_ns"], 18);
    timeline.swap(2, 3);
    assert!(path(&p, &timeline, &[])["work_ns"].is_null());
    assert_eq!(path(&p, &timeline[..2], &[])["tasks"], json!([a, b, d]));
    Ok(())
}

impl Plan {
    pub(super) fn metrics(
        &self,
        timeline: &[(String, String, u64, u64)],
        commands: &[QueueCommand],
    ) -> Value {
        let mut by_slot = vec![Vec::new(); self.slots.len()];
        let mut peak = 0;
        let mut current = 0u64;
        let mut start = vec![0u64; self.passes.len() + 2];
        let mut stop = start.clone();
        for (id, life) in self.resources.iter().enumerate() {
            if let Some(life) = life
                && let Some(slot) = life.slot
            {
                by_slot[slot].push(id);
                start[life.first] = start[life.first].saturating_add(life.bytes);
                stop[life.last + 1] = stop[life.last + 1].saturating_add(life.bytes);
            }
        }
        for i in 0..self.passes.len() {
            current = current.saturating_sub(stop[i]).saturating_add(start[i]);
            peak = peak.max(current);
        }
        let slots: Vec<_> = by_slot
            .into_iter()
            .enumerate()
            .map(|(i, mut ids)| {
                ids.sort_by_key(|&id| self.resources[id].as_ref().map(|r| r.first));
                json!({"id":i,"bytes":self.slots[i].bytes(),"resources":ids})
            })
            .collect();
        json!({"path":path(self,timeline,commands),"peak_live_bytes":peak,"slots":slots,"aliases":self.passes.iter().flat_map(|p|&p.barriers).filter(|t|t.alias.is_some()).count(),
            "recording_groups":(!self.passes.iter().any(|p|p.on_compute)).then(|| batch::groups(self)),
            "waits":self.passes.iter().map(|p|p.waits.len()).sum::<usize>(),
            "transitions":self.passes.iter().map(|p|p.barriers.len()).sum::<usize>()})
    }
}

#[test]
fn rdg_inspect_intervals_union_and_repeated_labels() {
    let (_, mut report) = capture(|| ());
    assert!(report.gpu_span().is_none());
    report.timeline = vec![
        ("a".into(), "blur".into(), 22, 42),
        ("a".into(), "blur".into(), 4, 15),
        ("b".into(), "other".into(), 10, 16),
    ];
    assert_eq!(
        report.gpu_span(),
        Some(GpuSpan {
            elapsed_ns: 38,
            covered_ns: 32,
            largest_gap_ns: 6,
            gap_start_ns: 16
        })
    );
    let (_, mut other) = capture(|| ());
    other.timeline = vec![
        ("a".into(), "blur".into(), 0, 12),
        ("a".into(), "blur".into(), 12, 23),
    ];
    let diff = report.compare(&other);
    assert_eq!(diff["changes"][0]["delta_ns"], 8);
    assert!(diff["changes"][2]["old_ns"].is_null());
}
