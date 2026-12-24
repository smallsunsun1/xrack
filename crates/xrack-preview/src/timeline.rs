//! Paused gameplay history stays in the preview process. Only cursor metadata
//! crosses the webview boundary, never the game's private save tokens.
use std::{collections::VecDeque, rc::Rc};

use serde::Serialize;
use xrack_interpreter::Instance;
use xrack_runtime::Value;

use crate::{
    Host, Preview, PreviewError, Reply, Windows, failure,
    game_file::{self, GameFile},
};

const MAX_STATES: usize = 256;
const MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone)]
struct Entry {
    steps: u64,
    tokens: Rc<[String]>,
    bytes: usize,
}

#[derive(Clone, Default)]
pub(super) struct Timeline {
    available: bool,
    recording: bool,
    entries: VecDeque<Entry>,
    cursor: usize,
    bytes: usize,
    evicted: bool,
    revision: u32,
    notice: Option<String>,
}

#[derive(Debug, Serialize)]
pub(super) struct Status {
    recording: bool,
    index: usize,
    count: usize,
    revision: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    notice: Option<String>,
}

impl Timeline {
    pub(super) fn new(instance: &Instance) -> Self {
        Self {
            available: game_file::capabilities(instance, GameFile::Save)
                .is_some_and(|caps| caps.load && caps.save),
            ..Self::default()
        }
    }

    pub(super) fn is_recording(&self) -> bool {
        self.recording
    }

    pub(super) fn status(&self, windows: &Windows) -> Option<Status> {
        (self.available && windows.timeline_available()).then(|| Status {
            recording: self.recording,
            index: self.cursor,
            count: self.entries.len(),
            revision: self.revision,
            notice: self.notice.clone().or_else(|| {
                self.evicted
                    .then(|| "History is full. Older states have been removed.".into())
            }),
        })
    }

    pub(super) fn clear(&mut self) {
        if self.recording || self.notice.is_some() {
            *self = Self {
                available: self.available,
                revision: self.revision.wrapping_add(1),
                ..Self::default()
            };
        }
    }

    pub(super) fn observe(&mut self, instance: &Instance, windows: &Windows) {
        if !self.recording {
            return;
        }
        match game_file::checkpoint(instance) {
            Ok(Some(tokens)) => self.record(windows.manual_steps(), tokens),
            Ok(None) if self.entries.is_empty() => {
                self.notice = Some("Waiting for the first game save.".into());
            }
            Ok(None) => {
                self.clear();
                self.notice = Some("Recording stopped. The game returned an empty save.".into());
            }
            Err(error) => {
                self.clear();
                self.notice = Some(format!("Recording stopped. {}", error.message));
            }
        }
    }

    fn record(&mut self, steps: u64, tokens: Vec<String>) {
        if self
            .entries
            .get(self.cursor)
            .is_some_and(|entry| entry.tokens.as_ref() == tokens)
        {
            return;
        }
        self.notice = None;
        self.revision = self.revision.wrapping_add(1);
        // Replaying the same step can follow the recorded future. An input
        // producing a different state branches only after a real change.
        if self
            .entries
            .get(self.cursor + 1)
            .is_some_and(|entry| entry.steps == steps && entry.tokens.as_ref() == tokens)
        {
            self.cursor += 1;
            return;
        }
        for old in self
            .entries
            .drain((self.cursor + 1).min(self.entries.len())..)
        {
            self.bytes -= old.bytes;
        }
        let bytes = std::mem::size_of::<Entry>()
            + tokens
                .iter()
                .map(|s| std::mem::size_of::<String>() + s.capacity())
                .sum::<usize>();
        if bytes > MAX_BYTES {
            self.clear();
            self.notice = Some("Recording stopped. The save exceeds the history limit.".into());
            return;
        }
        while self.entries.len() >= MAX_STATES || self.bytes + bytes > MAX_BYTES {
            let Some(first) = self.entries.pop_front() else {
                break;
            };
            self.bytes -= first.bytes;
            self.evicted = true;
        }
        self.cursor = self.entries.len();
        self.entries.push_back(Entry {
            steps,
            tokens: tokens.into(),
            bytes,
        });
        self.bytes += bytes;
    }
}

impl Host {
    fn timeline_preview(&mut self, revision: u32) -> Result<&mut Preview, PreviewError> {
        if self.debugger.is_some() || self.pending.is_some() {
            return Err(failure("History requires an active live preview."));
        }
        let preview = self
            .active
            .as_mut()
            .ok_or_else(|| failure("No preview is loaded."))?;
        if !preview.timeline.available || !preview.windows.timeline_available() {
            return Err(failure(
                "Pause the main preview of a game with save and load hooks.",
            ));
        }
        if revision != preview.timeline.revision {
            return Err(failure(
                "The game history has changed. Select a current state.",
            ));
        }
        Ok(preview)
    }

    pub(super) fn record_simulation(
        &mut self,
        enabled: bool,
        revision: u32,
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        let preview = self.timeline_preview(revision)?;
        if enabled && !preview.timeline.recording {
            preview.timeline.recording = true;
            preview.timeline.revision = preview.timeline.revision.wrapping_add(1);
            preview.timeline.notice = None;
        } else if !enabled {
            preview.timeline.clear();
        }
        self.render_active(true)
    }

    pub(super) fn seek_simulation(
        &mut self,
        index: usize,
        revision: u32,
    ) -> Result<(Reply, Vec<u8>), PreviewError> {
        let preview = self.timeline_preview(revision)?;
        let entry = preview
            .timeline
            .entries
            .get(index)
            .filter(|_| preview.timeline.recording)
            .ok_or_else(|| failure("The requested state is outside the recorded history."))?;
        // Import into a fresh instance of the already compiled program. Even
        // an importer that writes before returning false cannot damage play.
        let instance = preview.program.create(&preview.component)?;
        if !game_file::load(
            &instance,
            GameFile::Save,
            Value::StringList(entry.tokens.to_vec()),
        )? {
            return Err(failure(
                "This game cannot restore the selected state. The current state is unchanged.",
            ));
        }
        instance.try_render()?;
        let mut windows = Windows::new(Box::new(instance.clone()));
        windows.restore_paused_steps(entry.steps);
        let replacement = Preview {
            schedule: preview.schedule.clone(),
            filename: preview.filename.clone(),
            component: preview.component.clone(),
            scope: preview.scope,
            program: preview.program.clone(),
            instance,
            windows,
            timeline: Timeline::default(),
        };
        let previous = std::mem::replace(preview, replacement);
        let result = self.render_active(true);
        let active = self
            .active
            .as_mut()
            .ok_or_else(|| failure("No preview is loaded."))?;
        match result {
            Ok((mut reply, png)) if active.windows.timeline_available() && !reply.window_closed => {
                active.windows.restore_root_measurement(&previous.windows);
                reply.scene_measurement = active.windows.measurement();
                active.timeline = previous.timeline;
                active.timeline.cursor = index;
                active.timeline.revision = active.timeline.revision.wrapping_add(1);
                Ok((reply, png))
            }
            other => {
                *active = previous;
                match other {
                    Err(error) => Err(error),
                    _ => Err(failure(
                        "The selected state cannot be displayed in the main game window.",
                    )),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Request;

    const GAME: &str = r#"
        export component TestGame inherits Window {
            in-out property <int> tick: 0;
            out property <int> saves: 0;
            callback export-save() -> [string] => {
                root.saves += 1;
                ["private-payload", Strings.format("{}", root.tick)]
            }
            callback import-save(tokens: [string]) -> bool => {
                root.tick = Strings.to-int(Model.at(tokens, 1, ""), -1);
                root.tick >= 0
            }
            Text { text <- "" + root.tick; }
        }
    "#;

    fn load(host: &mut Host, text: &str, keep_game: bool) -> Result<Reply, PreviewError> {
        let (reply, _) = host.request(Request::Load {
            filename: "timeline.xr".into(),
            text: text.into(),
            buffers: Default::default(),
            component: None,
            scale: None,
            startup: None,
            keep_game,
        })?;
        host.request(Request::Activate {
            scene_selection: None,
        })?;
        Ok(reply)
    }

    fn host() -> Host {
        let mut host = Host {
            check: true,
            ..Default::default()
        };
        load(&mut host, GAME, false).unwrap();
        host
    }

    fn state(host: &Host) -> &Instance {
        &host.active.as_ref().unwrap().instance
    }

    fn send(host: &mut Host, request: Request) -> Status {
        let reply = host.request(request).unwrap().0;
        assert!(
            !serde_json::to_string(&reply)
                .unwrap()
                .contains("private-payload")
        );
        reply.simulation.unwrap().timeline.unwrap()
    }

    fn start(host: &mut Host) -> Status {
        let status = send(host, Request::PauseSimulation { paused: true });
        assert!(!status.recording);
        send(
            host,
            Request::RecordSimulation {
                enabled: true,
                revision: status.revision,
            },
        )
    }

    fn advance(host: &mut Host, tick: i64) -> Status {
        state(host).set("tick", Value::Int(tick)).unwrap();
        send(host, Request::StepSimulation)
    }

    #[test]
    fn recording_is_opt_in_bounded_and_cleared_on_resume_or_import() {
        let mut h = host();
        assert!(
            h.request(Request::RecordSimulation {
                enabled: true,
                revision: 0
            })
            .is_err()
        );
        send(&mut h, Request::PauseSimulation { paused: true });
        advance(&mut h, 1);
        assert_eq!(state(&h).get("saves").unwrap(), Value::Int(0));
        let initial = start(&mut h);
        assert_eq!((initial.count, initial.index), (1, 0));
        let redraw = send(&mut h, Request::Frame);
        assert_eq!(redraw.revision, initial.revision);
        assert_eq!(state(&h).get("saves").unwrap(), Value::Int(1));
        let step = advance(&mut h, 2);
        assert_eq!(step.count, 2);
        let stop = send(
            &mut h,
            Request::RecordSimulation {
                enabled: false,
                revision: step.revision,
            },
        );
        assert_eq!(stop.count, 0);
        assert!(!stop.recording);
        start(&mut h);
        let resumed = h
            .request(Request::PauseSimulation { paused: false })
            .unwrap()
            .0;
        assert!(resumed.simulation.unwrap().timeline.is_none());
        start(&mut h);
        h.request(Request::LoadGameSave {
            tokens: vec!["private-payload".into(), "8".into()],
        })
        .unwrap();
        assert!(!send(&mut h, Request::Frame).recording);
        load(&mut h, "export component Plain inherits Window {}", false).unwrap();
        assert!(
            h.request(Request::Frame)
                .unwrap()
                .0
                .simulation
                .unwrap()
                .timeline
                .is_none()
        );
        assert!(
            h.request(Request::RecordSimulation {
                enabled: true,
                revision: 0
            })
            .is_err()
        );
    }

    #[test]
    fn seeking_restores_steps_reuses_matching_future_and_forks_at_the_first_difference() {
        let mut h = host();
        start(&mut h);
        advance(&mut h, 1);
        let last = advance(&mut h, 2);
        assert_eq!((last.index, last.count), (2, 3));
        let first = send(
            &mut h,
            Request::SeekSimulation {
                index: 0,
                revision: last.revision,
            },
        );
        assert_eq!(state(&h).get("tick").unwrap(), Value::Int(0));
        assert_eq!(h.active.as_ref().unwrap().windows.manual_steps(), 0);
        assert_eq!((first.index, first.count), (0, 3));
        assert!(
            h.request(Request::SeekSimulation {
                index: 1,
                revision: last.revision
            })
            .is_err()
        );
        assert!(
            h.request(Request::SeekSimulation {
                index: 3,
                revision: first.revision
            })
            .is_err()
        );
        let unchanged = advance(&mut h, 1);
        assert_eq!((unchanged.index, unchanged.count), (1, 3));
        let again = send(
            &mut h,
            Request::SeekSimulation {
                index: 2,
                revision: unchanged.revision,
            },
        );
        assert_eq!(state(&h).get("tick").unwrap(), Value::Int(2));
        assert_eq!(h.active.as_ref().unwrap().windows.manual_steps(), 2);
        send(
            &mut h,
            Request::SeekSimulation {
                index: 0,
                revision: again.revision,
            },
        );
        let fork = advance(&mut h, 7);
        assert_eq!((fork.index, fork.count), (1, 2));
        assert_eq!(state(&h).get("tick").unwrap(), Value::Int(7));
    }

    #[test]
    fn compatible_edits_keep_history_and_failed_import_cannot_mutate_the_active_game() {
        let mut h = host();
        start(&mut h);
        advance(&mut h, 1);
        advance(&mut h, 2);
        let edited = GAME.replace("root.tick >= 0", "root.tick == 2");
        let reply = load(&mut h, &edited, true).unwrap().simulation.unwrap();
        assert_eq!(reply.steps, 2);
        let status = reply.timeline.unwrap();
        assert_eq!((status.index, status.count), (2, 3));
        assert!(
            h.request(Request::SeekSimulation {
                index: 0,
                revision: status.revision
            })
            .is_err()
        );
        assert_eq!(state(&h).get("tick").unwrap(), Value::Int(2));
        let after = send(&mut h, Request::Frame);
        assert_eq!((after.index, after.revision), (2, status.revision));
        assert!(load(&mut h, &GAME.replace("root.tick >= 0", "false"), true).is_err());
        assert_eq!(send(&mut h, Request::Frame).count, 3);
        let reset = load(&mut h, GAME, false).unwrap().simulation.unwrap();
        assert_eq!(reset.steps, 0);
        assert!(!reset.timeline.unwrap().recording);
    }

    #[test]
    fn exports_can_start_empty_and_an_invalid_save_only_stops_recording() {
        let mut h = host();
        let text = GAME.replace(
            "[\"private-payload\", Strings.format(\"{}\", root.tick)]",
            "root.tick == 0 ? [] : [\"private-payload\", Strings.format(\"{}\", root.tick)]",
        );
        load(&mut h, &text, false).unwrap();
        let armed = start(&mut h);
        assert!(armed.recording && armed.count == 0 && armed.notice.is_some());
        assert_eq!(advance(&mut h, 1).count, 1);
        let empty = advance(&mut h, 0);
        assert!(!empty.recording && empty.count == 0 && empty.notice.is_some());
        assert_eq!(state(&h).get("tick").unwrap(), Value::Int(0));
    }

    #[test]
    fn evicts_oldest_states_by_count_and_retained_payload_size() {
        let mut t = Timeline {
            recording: true,
            ..Default::default()
        };
        for step in 0..=MAX_STATES {
            t.record(step as u64, vec![step.to_string()]);
        }
        assert_eq!((t.entries.len(), t.cursor), (MAX_STATES, MAX_STATES - 1));
        assert_eq!(t.entries[0].steps, 1);
        assert!(t.evicted);
        t.cursor = 0;
        t.record(2, vec!["fork".into()]);
        assert_eq!(t.entries.len(), 2);
        assert_eq!(
            t.bytes,
            t.entries.iter().map(|entry| entry.bytes).sum::<usize>()
        );
        for i in 0..20 {
            t.record(i, vec!["x".repeat(850_000), i.to_string()]);
        }
        assert!(t.entries.len() < 10 && t.bytes <= MAX_BYTES);
        assert_eq!(t.cursor + 1, t.entries.len());
        assert_eq!(t.entries[t.cursor].steps, 19);
    }
}
