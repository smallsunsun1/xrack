//! Wall-clock spans use the actual worker start times; parallel systems
//! must never be laid end-to-end on the main thread.
use super::*;
use crate::studio_ui::WorkerBar;
use std::{collections::HashMap, thread::ThreadId, time::Instant};

fn lane(lanes: &mut HashMap<ThreadId, usize>, id: ThreadId) -> usize {
    let next = lanes.len();
    *lanes.entry(id).or_insert(next)
}
fn leaf(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}
fn short(name: &str, count: usize) -> String {
    leaf(name).chars().take(count).collect()
}
pub(super) fn display(ui: &mut Studio, selected: Option<&FrameSample>) {
    let mut bars = Vec::new();
    let mut columns = String::new();
    let mut queues = String::new();
    let mut workers = HashMap::new();
    let mut total = 0;
    let mut current = 0;
    if let Some(frame) = selected {
        let start = frame.started;
        let scale = frame.simulation.as_secs_f64().max(1e-9);
        for t in &frame.systems {
            if t.skipped {
                continue;
            }
            let (Some(worker), Some(begin)) = (t.worker, t.started) else {
                continue;
            };
            let lane = lane(&mut workers, worker);
            if lane >= 6 || bars.len() >= 1024 {
                continue;
            }
            let left = begin.saturating_duration_since(start).as_secs_f64() / scale;
            let width = (t.elapsed.as_secs_f64() / scale).min(1. - left);
            if width <= 0. {
                continue;
            }
            bars.push(WorkerBar {
                lane: lane as i64,
                left,
                span: width,
                name: leaf(t.name).to_owned(),
                stage: t.stage as i64,
            });
        }
        if let Some(ecs) = &frame.ecs {
            total = ecs.buffer_bytes();
            current = ecs.current_events();
            for c in ecs.components.iter().take(7) {
                let _ = writeln!(
                    columns,
                    "{:<23} {:>6} {:>10}",
                    short(c.name, 23),
                    c.rows,
                    c.reserved_bytes + c.index_bytes
                );
            }
            for q in ecs.events.iter().take(7) {
                let _ = writeln!(
                    queues,
                    "{:<22} {:>5} {:>5} {:>7}",
                    short(q.name, 22),
                    q.current,
                    q.previous,
                    q.sent
                );
            }
        }
    }
    ui.set_profile_timeline(bars);
    ui.set_profile_threads(workers.len() as i64);
    ui.set_profile_columns(columns);
    ui.set_profile_queues(queues);
    ui.set_profile_memory_bytes(total as i64);
    ui.set_profile_event_count(current as i64);
}

pub(super) fn export(dir: &Path, samples: &VecDeque<FrameSample>) -> io::Result<()> {
    use serde_json::json;
    let origin = samples.front().map_or_else(Instant::now, |s| s.started);
    let at = |t: Instant| t.saturating_duration_since(origin).as_secs_f64() * 1e6;
    let mut lanes = HashMap::new();
    let mut spans = Vec::new();
    let mut folded = BTreeMap::<String, u128>::new();
    let mut table = fs::File::create_new(dir.join("ecs-buffers.csv"))?;
    let mut events = fs::File::create_new(dir.join("ecs-events.csv"))?;
    writeln!(
        table,
        "frame,tick,component,rows,live_bytes,capacity_bytes,index_bytes,last_write"
    )?;
    writeln!(
        events,
        "frame,tick,type,current,previous,sent,capacity_bytes"
    )?;
    for s in samples {
        spans.push(
            json!({"ph":"X","name":"Simulation","cat":"Frame","pid":1,"tid":0,
          "ts":at(s.started),"dur":s.simulation.as_secs_f64()*1e6,
          "args":{"frame":s.frame,"tick":s.time.tick,"steps":s.step.steps,"entities":s.entities}}),
        );
        for t in &s.systems {
            if t.skipped {
                continue;
            }
            let (Some(begin), Some(worker)) = (t.started, t.worker) else {
                continue;
            };
            let lane = lane(&mut lanes, worker) + 1;
            let stage = format!("{:?}", t.stage);
            spans.push(json!({"ph":"X","name":t.name,"cat":stage,"pid":1,"tid":lane,"ts":at(begin),"dur":t.elapsed.as_secs_f64()*1e6,
                "args":{"frame":s.frame,"wave":t.wave,"batch":t.batch,"set":t.set,"rows":t.rows,"commands":t.commands}}));
            let clean = |s: &str| s.replace([';', '\n', '\r'], "_");
            let name = format!(
                "ECS;{};{};{}",
                stage,
                clean(t.set.unwrap_or("ungrouped")),
                clean(t.name)
            );
            *folded.entry(name).or_default() += t.elapsed.as_nanos();
        }
        if let Some(world) = &s.ecs {
            spans.push(json!({"ph":"C","name":"ECS buffers (bytes)","pid":1,"tid":0,"ts":at(s.started+s.simulation),
                "args":{"reserved":world.buffer_bytes()}}));
            spans.push(json!({"ph":"C","name":"ECS live","pid":1,"tid":0,"ts":at(s.started+s.simulation),
                "args":{"entities":world.entities,"current_events":world.current_events(),"resources":world.resource_count}}));
            for c in &world.components {
                writeln!(
                    table,
                    "{},{},\"{}\",{},{},{},{},{}",
                    s.frame,
                    s.time.tick,
                    c.name.replace('"', "\"\""),
                    c.rows,
                    c.live_bytes,
                    c.reserved_bytes,
                    c.index_bytes,
                    c.last_write
                )?;
            }
            for e in &world.events {
                writeln!(
                    events,
                    "{},{},\"{}\",{},{},{},{}",
                    s.frame,
                    s.time.tick,
                    e.name.replace('"', "\"\""),
                    e.current,
                    e.previous,
                    e.sent,
                    e.reserved_bytes
                )?;
            }
        }
    }
    let mut stacks = fs::File::create_new(dir.join("systems.folded"))?;
    for (path, ns) in folded {
        writeln!(stacks, "{path} {ns}")?;
    }
    let mut trace = fs::File::create_new(dir.join("timeline.json"))?;
    serde_json::to_writer(
        &mut trace,
        &json!({"traceEvents":spans,"displayTimeUnit":"ms"}),
    )?;
    for f in [table, events, stacks, trace] {
        f.sync_all()?;
    }
    Ok(())
}
