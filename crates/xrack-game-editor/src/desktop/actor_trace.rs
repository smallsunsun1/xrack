//! Reproduce a script session from a named scene and an optional input
//! recording. Trace the actual interpreter stops used by Studio. No extra
//! script evaluator or parallel breakpoint state is involved.
use super::{Editor, GameProfile, invalid};
use crate::{
    logic::{
        ActorSource, NAME, fields,
        host::live::Plan,
        marks::{Marks, Rule, Watch},
        source::Projection,
    },
    play::{self, ActionReplay},
};
use serde::Serialize;
use std::{
    io::{self, Write},
    path::Path,
    sync::Arc,
};

pub struct ActorTrace<'a> {
    pub scene: Option<usize>,
    pub actor: u32,
    pub ticks: u32,
    pub watches: &'a [String],
    pub stop_line: Option<usize>,
    pub when_changed: Option<&'a str>,
    pub replay: Option<&'a Path>,
}
#[derive(Serialize, Debug)]
pub struct TraceReport {
    pub scene: String,
    pub actor: u32,
    pub last_tick: u64,
    pub samples: usize,
    pub stopped_at: Option<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<crate::plugin_api::TraceNote>,
}
pub fn trace_actor(
    root: &Path,
    profile: GameProfile,
    options: ActorTrace<'_>,
    output: &Path,
) -> io::Result<TraceReport> {
    trace_actor_with_extension(root, profile, options, output, None)
}

pub fn trace_actor_with_extension(
    root: &Path,
    profile: GameProfile,
    options: ActorTrace<'_>,
    output: &Path,
    extension: Option<&super::ProcessPlugin>,
) -> io::Result<TraceReport> {
    use crate::plugin_api::{ActorSamples, Observation, VERSION};
    if output.symlink_metadata().is_ok()
        || options.ticks > 7200
        || options.watches.len() > 3
        || options.when_changed.is_some() && options.stop_line.is_none()
    {
        return Err(invalid(
            "Choose a new trace file, up to 7200 ticks and three watch fields",
        ));
    }
    let tape = options.replay.map(ActionReplay::read).transpose()?;
    let mut editor = Editor::project_levels(root, profile, false)?;
    let index = options
        .scene
        .or_else(|| {
            tape.as_ref().and_then(|t| {
                editor
                    .levels
                    .catalog
                    .names()
                    .iter()
                    .position(|n| n == t.scene())
            })
        })
        .unwrap_or(editor.levels.index);
    editor.switch_level(index)?;
    let name = editor.level_name();
    let id = options.actor;
    let map = editor.doc.current();
    let source = play::read::<ActorSource>(map, id, NAME)
        .ok_or_else(|| invalid("Select an actor with an XRack component"))?;
    let projection = Projection::for_editor(&source.source)?;
    let profile = editor.inspector.profile();
    let available = fields::catalog(profile, map, id, None)?;
    let mut marks = Marks::default();
    for key in options.watches {
        if let Some(name) = key.strip_prefix("signal.") {
            projection.validate_signal(name)?;
            if marks
                .watches
                .iter()
                .any(|w| w.owner == "signal" && w.path == name)
            {
                return Err(invalid("Duplicate signal watch"));
            }
            marks.watches.push(Watch {
                owner: "signal".into(),
                path: name.into(),
            });
            continue;
        }
        let watch = available
            .iter()
            .map(|f| &f.access)
            .find(|a| a.via.is_none() && format!("{}.{}", a.owner, a.path) == *key)
            .ok_or_else(|| io::Error::other(format!("Unknown watch field {key}")))?;
        let pin = Watch {
            owner: watch.owner.clone(),
            path: watch.path.clone(),
        };
        if marks.watches.contains(&pin) {
            return Err(invalid("Duplicate watch field"));
        }
        marks.watches.push(pin);
    }
    if let Some(line) = options.stop_line {
        if let Some(key) = options.when_changed
            && !options.watches.iter().any(|s| s == key)
        {
            return Err(invalid("Watch the field before using it as a condition"));
        }
        for (i, _) in projection
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| node.span.line == line)
        {
            let key = projection.anchors[i].clone();
            marks.stops.insert(key.clone());
            if let Some(value) = options.when_changed {
                marks.rules.insert(
                    key,
                    Rule {
                        source: value.into(),
                        comparison: 6,
                        threshold: 0,
                        every: 1,
                    },
                );
            }
        }
        if marks.stops.is_empty() {
            return Err(invalid("No executable node starts on that source line"));
        }
    }
    let plan = Plan::new(Some(&[(id, marks)].into()), Some(id));
    let mut session = profile.start_level(name, map, plan)?;
    if let Some(replay) = tape {
        if options.ticks > replay.ticks() {
            return Err(invalid("Trace exceeds the recording length"));
        }
        session.replay_actions(name, Arc::new(replay))?;
    }
    let dir = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut pending = tempfile::NamedTempFile::new_in(dir)?;
    let mut report = TraceReport {
        scene: name.into(),
        actor: id,
        last_tick: 0,
        samples: 0,
        stopped_at: None,
        notes: vec![],
    };
    let mut observations = Vec::new();
    {
        let mut writer = io::BufWriter::new(&mut pending);
        for n in 0..=options.ticks {
            if n != 0 {
                session.step().map_err(io::Error::other)?;
            }
            report.last_tick = session.runtime.app.time().tick;
            let monitor = &session.actors.monitor;
            if let Some(history) = monitor.history(id) {
                for sample in history.iter().filter(|s| s.tick == report.last_tick) {
                    let position = session.position(id);
                    let entity = session.entity(id);
                    let world = &session.runtime.app.world;
                    let weapon=entity.and_then(|actor|{
                        let swing=world.get::<xrack_game::melee::Swing>(actor)?;
                        let clip=world.get::<xrack_game::melee::AttackSet>(actor)?.get(swing.slot)?;
                        let pose=xrack_game::melee::socket(world,actor,&clip.socket)?;
                        Some(serde_json::json!({"clip":clip.clip,"socket":clip.socket,"frame":swing.frame,"grip":pose.grip,"tip":pose.tip,"hit":swing.hit,"queued":swing.queued}))
                    });
                    let projectiles = entity
                        .and_then(|e| world.get::<xrack_game::delivery::Flights>(e))
                        .map(|f| f.shots.iter().map(|p| p.position).collect::<Vec<_>>())
                        .unwrap_or_default();
                    let row = serde_json::json!({"schema":1,"scene":name,"actor":id,"tick":sample.tick,
                        "position":position,"projectiles":projectiles,"weapon":weapon,
                        "event":sample.trace.entry.as_deref().unwrap_or("tick"),"arguments":sample.args,
                        "watched":sample.watches,"accesses":sample.trace.fields,"stops":sample.trace.steps,
                        "signals":sample.trace.emissions,"omitted_signals":sample.trace.omitted,"output":sample.trace.output,"hit_step":sample.hit});
                    serde_json::to_writer(&mut writer, &row)?;
                    writeln!(writer)?;
                    if extension.is_some() {
                        if observations.len() >= 4096 {
                            return Err(invalid(
                                "Use a shorter trace for extension analysis (4096 samples)",
                            ));
                        }
                        let emitted = sample.trace.output;
                        observations.push(Observation {
                            tick: sample.tick,
                            event: sample.trace.entry.as_deref().unwrap_or("tick").to_owned(),
                            watched: sample.watches.clone(),
                            drive: emitted.drive,
                            pose: emitted.pose,
                            tilt: emitted.tilt,
                        });
                    }
                    report.samples += 1;
                }
            }
            if let Some(hit) = monitor.hit.as_ref().filter(|hit| hit.actor == id) {
                report.stopped_at = projection.nodes.get(hit.key).map(|n| n.span.line);
                break;
            }
            if session.runtime.app.paused() && n < options.ticks {
                return Err(invalid("Unexpected pause while recording the actor trace"));
            }
        }
        writer.flush()?;
    }
    if report.samples == 0 {
        return Err(invalid("No actor observations in this interval"));
    }
    if let Some(plugin) = extension {
        report.notes = plugin.analyze(&ActorSamples {
            version: VERSION,
            scene: report.scene.clone(),
            actor: id,
            fields: options.watches.to_vec(),
            samples: observations,
        })?;
    }
    pending.as_file().sync_all()?;
    pending.persist_noclobber(output).map_err(|e| e.error)?;
    Ok(report)
}
