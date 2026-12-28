//! Interactive audition uses the production signal processors. Temporary
//! inputs stay out of the asset and an export never replaces another file.
use super::{Rc, RefCell, SceneScope, State, io};
use mixer_ui::{MixerDesk, Strip};
use std::{path::Path, sync::Arc};
use xrack_ecs::Reflect;
use xrack_game::{
    audio::{
        AudioMix, SAMPLE_RATE, SoundBus, SoundSource, StereoWaveWriter,
        mix::{BusMeter, SceneMixer, SceneVoice},
    },
    content::mix::{Mixer, Voice},
};

struct Clip {
    name: String,
    sound: xrack_game_editor::assets::Sound,
}
impl Clip {
    fn open(path: &Path) -> Result<Self, String> {
        Self::open_checked(path, || Ok(()))
    }
    fn open_checked(path: &Path, check: impl FnMut() -> io::Result<()>) -> Result<Self, String> {
        let sound = xrack_game_editor::assets::Sound::open_checked(path, check)
            .map_err(|e| e.to_string())?;
        Ok(Self {
            name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            sound,
        })
    }
}

#[derive(Default)]
struct Track {
    clip: Option<Rc<Clip>>,
    pan: i64,
    distance: i64,
    occlusion: i64,
    spatial: bool,
}
enum Pending {
    Input {
        slot: usize,
        _owner: SceneScope,
        pool: xrack_assets::AssetPool<u8, Clip>,
    },
    Output {
        path: std::path::PathBuf,
        _owner: SceneScope,
        finished: std::sync::mpsc::Receiver<io::Result<tempfile::NamedTempFile>>,
    },
}
#[derive(Default)]
pub(super) struct Inputs {
    tracks: [Track; 4],
    pending: Option<Pending>,
    solo: Option<usize>,
    repeating: bool,
    player: RefCell<Option<xrack_media::StereoPreview>>,
}
impl Inputs {
    fn count(&self) -> usize {
        self.tracks.iter().filter(|t| t.clip.is_some()).count()
    }
    fn stage(&mut self, slot: usize, path: &Path) -> io::Result<()> {
        if self.pending.is_some() || slot >= 4 {
            return Err(io::Error::other("Finish the current import first"));
        }
        let scope = SceneScope::new();
        let mut pool = xrack_assets::AssetPool::new(8 << 20, 1);
        let file = path.to_path_buf();
        pool.preload(0, 8 << 20, scope.token(), move |token| {
            Clip::open_checked(&file, || {
                if token.is_alive() {
                    Ok(())
                } else {
                    Err(io::Error::other("Import cancelled"))
                }
            })
        })
        .map_err(io::Error::other)?;
        self.pending = Some(Pending::Input {
            slot,
            pool,
            _owner: scope,
        });
        Ok(())
    }
    fn poll(&mut self) -> io::Result<bool> {
        let Some(mut job) = self.pending.take() else {
            return Ok(false);
        };
        match &mut job {
            Pending::Input { slot, pool, .. } => {
                if let Some((_, error)) = pool.poll().into_iter().next() {
                    return Err(io::Error::other(error));
                }
                if let Some(clip) = pool.get(&0) {
                    self.tracks[*slot].clip = Some(clip);
                    return Ok(true);
                }
            }
            Pending::Output { path, finished, .. } => match finished.try_recv() {
                Ok(file) => {
                    file?.persist_noclobber(path).map_err(|e| e.error)?;
                    return Ok(false);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    return Err(io::Error::other("Audio export stopped"));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            },
        }
        self.pending = Some(job);
        Ok(false)
    }
    fn display(&self, ui: &mut MixerDesk, slot: usize, preview: Preview) -> io::Result<()> {
        let input = &self.tracks[slot];
        ui.set_track(
            input
                .clip
                .as_ref()
                .map_or_else(String::new, |c| c.name.clone()),
        );
        ui.set_active_inputs(self.count() as i64);
        ui.set_repeat_audio(self.repeating);
        ui.set_solo(self.solo == Some(slot));
        ui.set_duration_ms(preview.frames.div_ceil(48) as i64);
        ui.set_spatial(input.spatial && input.clip.is_some());
        ui.set_pan(input.pan as f64);
        ui.set_distance(input.distance.max(1) as f64);
        ui.set_blocked(input.occlusion as f64);
        ui.set_trace(preview.trace());
        if self.player.borrow().is_some() {
            if preview.stream.is_some() {
                let next = preview.listen(self.repeating)?;
                self.player.replace(Some(next));
            } else if let Some(player) = self.player.borrow().as_ref() {
                player
                    .replace(preview.samples, 0.35, self.repeating, true)
                    .map_err(io::Error::other)?;
            }
        }
        ui.set_listening(self.player.borrow().is_some());
        Ok(())
    }
    fn poll_playback(&mut self, ui: &mut MixerDesk) -> io::Result<()> {
        let player = self.player.get_mut();
        if let Some(p) = player {
            match p.frame_index() {
                Ok(Some(cursor)) => ui.set_cursor_ms((cursor / 48) as i64),
                result => {
                    *player = None;
                    ui.set_listening(false);
                    ui.set_cursor_ms(0);
                    result.map_err(io::Error::other)?;
                }
            }
        }
        Ok(())
    }
}

fn monitor(s: &mut State, ui: &mut MixerDesk, op: &str, n: i64, path: &str) -> io::Result<bool> {
    let slot = s.preview;
    if slot >= 4 {
        return Err(io::Error::other("Select an audio bus"));
    }
    let track = &mut s.audio.tracks[slot];
    match op {
        "source" => {
            s.audio.stage(slot, Path::new(path))?;
            return Ok(false);
        }
        "poll" => {
            s.audio.poll_playback(ui)?;
            return s.audio.poll();
        }
        "clear" if s.audio.pending.is_none() => {
            *track = Default::default();
            if s.audio.solo == Some(slot) {
                s.audio.solo = None;
            }
        }
        "solo" => {
            s.audio.solo = if s.audio.solo == Some(slot) {
                None
            } else {
                Some(slot)
            }
        }
        "loop" => s.audio.repeating = !s.audio.repeating,
        "spatial" if track.clip.is_some() => track.spatial = !track.spatial,
        "pan" if (-100..=100).contains(&n) => track.pan = n,
        "distance" if (1..=40).contains(&n) => track.distance = n,
        "blocked" if (0..=100).contains(&n) => track.occlusion = n,
        "listen" if s.audio.pending.is_none() => {
            if s.audio.player.get_mut().take().is_none() {
                let preview = Preview::render(s, ui.get_playing(), 0)?;
                *s.audio.player.get_mut() = Some(preview.listen(s.audio.repeating)?);
            }
            ui.set_listening(s.audio.player.get_mut().is_some());
            ui.set_cursor_ms(0);
            return Ok(false);
        }
        _ => return Err(io::Error::other("Unknown audio control or invalid value")),
    }
    Ok(true)
}

fn settings(state: &State, processed: bool) -> io::Result<AudioMix> {
    let mut preset = AudioMix::from_fields(state.doc.fields()).map_err(io::Error::other)?;
    if !processed {
        for b in &mut preset.buses {
            b.ratio = 1;
            b.cutoff = 0;
            b.send = 0;
        }
    }
    Ok(preset)
}

const BUSES: [SoundBus; 4] = [
    SoundBus::Music,
    SoundBus::Dialogue,
    SoundBus::Effects,
    SoundBus::Ambience,
];

/// Own only immutable clip handles and processor state. The same renderer
/// drives the audition worker, the CLI and the editor's streaming export.
struct MixStream {
    mixer: SceneMixer,
    preset: AudioMix,
    tracks: Vec<(SoundSource, xrack_game_editor::assets::Sound, [f32; 3])>,
    frames: u64,
}
impl MixStream {
    fn new(state: &State, processed: bool) -> io::Result<Self> {
        let preset = settings(state, processed)?;
        let mut frames = 0;
        let mut tracks = Vec::new();
        for (i, input) in state.audio.tracks.iter().enumerate() {
            let Some(clip) = &input.clip else { continue };
            frames = frames.max(clip.sound.frames());
            if state.audio.solo.is_some_and(|bus| bus != i) {
                continue;
            }
            let distance = input.distance.max(1) as f32;
            let pan = input.pan as f32 / 100.;
            let position = [
                pan * distance,
                0.,
                (1. - pan * pan).max(0.).sqrt() * distance,
            ];
            let source = SoundSource {
                bus: BUSES[i],
                spatial: input.spatial,
                obstruction: input.occlusion as u8,
                radius_cm: 4000,
                ..Default::default()
            };
            tracks.push((source, clip.sound.clone(), position));
        }
        Ok(Self {
            mixer: SceneMixer::new(&preset, 4)?,
            preset,
            tracks,
            frames,
        })
    }

    fn render(&mut self, at: u64, out: &mut [[f32; 2]]) -> io::Result<()> {
        for (source, _, _) in &mut self.tracks {
            source.cursor = at;
        }
        let voices = self
            .tracks
            .iter()
            .map(|(settings, sound, position)| SceneVoice {
                id: settings.bus.index() as u64,
                settings,
                clip: sound,
                position: *position,
            });
        self.mixer
            .render(&self.preset, voices, [0.; 3], [1., 0., 0.], out)
    }

    // The playhead spans the whole timeline. A one-second audition prefix
    // must not be stretched to fill the display of a multi-hour track.
    fn overview(&self) -> [[f32; 2]; 176] {
        let mut out = [[0f32; 2]; 176];
        for (_, sound, _) in &self.tracks {
            let peaks = sound.envelope();
            let visible = (u128::from(sound.frames()) * out.len() as u128)
                .div_ceil(u128::from(self.frames)) as usize;
            let frames = peaks.as_chunks::<2>().0;
            for (i, dest) in out[..visible].iter_mut().enumerate() {
                let page = &frames[i * frames.len() / visible..(i + 1) * frames.len() / visible];
                let peak = page
                    .as_flattened()
                    .iter()
                    .fold(dest[0], |peak, x| peak.max(x.abs()));
                *dest = [peak; 2];
            }
        }
        out
    }

    fn write(&mut self, output: &mut impl io::Write, alive: impl Fn() -> bool) -> io::Result<()> {
        let mut writer = StereoWaveWriter::with_frame_count(output, SAMPLE_RATE, self.frames)?;
        let mut block = vec![[0.; 2]; 8192];
        let mut at = 0;
        while at < self.frames {
            if !alive() {
                return Err(io::Error::other("Audio export cancelled"));
            }
            let n = (self.frames - at).min(block.len() as u64) as usize;
            self.render(at, &mut block[..n])?;
            writer.append(&block[..n])?;
            at += n as u64;
        }
        writer.finish()?;
        Ok(())
    }
}

struct Preview {
    samples: Vec<[f32; 2]>,
    frames: u64,
    start: u64,
    stream: Option<MixStream>,
    meters: [BusMeter; 4],
}

impl Preview {
    fn trace(&self) -> String {
        use xrack_game_editor::resources::waveform;
        match &self.stream {
            Some(stream) => waveform(&stream.overview(), 176),
            None => waveform(&self.samples, 176),
        }
    }
    fn render(state: &State, processed: bool, offset: u64) -> io::Result<Self> {
        if state.audio.count() == 0 {
            let (mix, samples) = reference(state, processed)?;
            return Ok(Self {
                frames: samples.len() as u64,
                samples,
                start: 0,
                stream: None,
                meters: std::array::from_fn(|i| mix.meter(i).unwrap_or_default()),
            });
        }
        let mut stream = MixStream::new(state, processed)?;
        let frames = stream.frames;
        let paged = frames > u64::from(SAMPLE_RATE);
        let start = if paged && offset < frames { offset } else { 0 };
        let count = (frames - start).min(u64::from(SAMPLE_RATE)) as usize;
        let mut samples = vec![[0.; 2]; count];
        stream.render(start, &mut samples)?;
        let meters = BUSES.map(|bus| stream.mixer.meter(bus).unwrap_or_default());
        Ok(Self {
            samples,
            frames,
            start,
            stream: paged.then_some(stream),
            meters,
        })
    }
    fn listen(self, repeat: bool) -> io::Result<xrack_media::StereoPreview> {
        let Some(mut stream) = self.stream else {
            return xrack_media::StereoPreview::start(self.samples, 0.35, repeat)
                .map_err(io::Error::other);
        };
        xrack_media::StereoPreview::start_stream_at(
            self.samples.into_flattened().into(),
            self.frames,
            self.start,
            0.35,
            repeat,
            move |at, pcm| {
                if at == 0 {
                    stream.mixer = SceneMixer::new(&stream.preset, 4).map_err(|e| e.to_string())?;
                }
                stream
                    .render(at, pcm.as_chunks_mut::<2>().0)
                    .map_err(|e| e.to_string())
            },
        )
        .map_err(io::Error::other)
    }
}

fn reference(state: &State, processed: bool) -> io::Result<(Mixer, Vec<[f32; 2]>)> {
    let mut mix = settings(state, processed)?.mixer(SAMPLE_RATE, 4)?;
    for (i, hz) in [220., 440., 880., 110.].into_iter().enumerate() {
        if state.audio.solo.is_some_and(|k| k != i) {
            continue;
        }
        let sample_count = match i {
            1 => 21000,
            2 => 5200,
            _ => 48000,
        };
        let mono = (0..sample_count)
            .map(|t| {
                let phase = t as f32 * hz * std::f32::consts::TAU / 48000.;
                let ramp = (t.min(sample_count - t - 1) as f32 / 300.).min(1.);
                phase.sin() * ramp * if i == 1 { 0.65 } else { 0.18 }
            })
            .collect::<Vec<_>>();
        mix.enqueue(
            i as u64,
            [0, 12000, 35000, 0][i],
            Voice {
                mono: Arc::from(mono),
                gain: 1.,
                bus: i,
                repeat: false,
                radius: 1.,
                position: [0.; 3],
                obstruction: 0.,
            },
        )?;
    }
    let mut output = vec![[0.; 2]; 48000];
    mix.render([0.; 3], [1., 0., 0.], &mut output)?;
    Ok((mix, output))
}
pub(super) fn publish(ui: &mut MixerDesk, s: &State) -> io::Result<()> {
    let offset = s
        .audio
        .player
        .borrow()
        .as_ref()
        .map(xrack_media::StereoPreview::frame_index)
        .transpose()
        .map_err(io::Error::other)?
        .flatten()
        .unwrap_or_default();
    let preview = Preview::render(s, ui.get_playing(), offset)?;
    let meters = preview.meters;
    s.audio.display(ui, s.preview, preview)?;
    let preset = AudioMix::from_fields(s.doc.fields()).map_err(io::Error::other)?;
    ui.set_selected(s.preview as i64);
    let strips = preset
        .buses
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let meter = meters[i];
            Strip {
                slot: i as i64,
                gain: i64::from(b.gain),
                muted: b.muted,
                peak: meter.peak[0].max(meter.peak[1]).into(),
                rms: meter.rms[0].max(meter.rms[1]).into(),
                reduction: meter.reduction.into(),
            }
        })
        .collect();
    ui.set_strips(strips);
    Ok(())
}
fn stage_bounce(state: &mut State, processed: bool, path: &Path) -> io::Result<()> {
    if state.audio.pending.is_some() {
        return Err(io::Error::other("Finish the current audio job first"));
    }
    if !state
        .audio
        .tracks
        .iter()
        .filter_map(|t| t.clip.as_ref())
        .any(|c| c.sound.frames() > u64::from(SAMPLE_RATE))
    {
        return bounce(state, processed, path);
    }
    // Snapshot the settings and immutable clips. Closing the mixer cancels
    // the worker and drops the staging file before publication.
    let mut stream = MixStream::new(state, processed)?;
    let mut file = wave_output(path)?;
    let owner = SceneScope::new();
    let token = owner.token();
    let (sender, finished) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("xrack-mix-export".into())
        .spawn(move || {
            let result = stream
                .write(&mut file, || token.is_alive())
                .and_then(|_| file.as_file().sync_all());
            let _ = sender.send(result.map(|()| file));
        })?;
    state.audio.pending = Some(Pending::Output {
        path: path.to_owned(),
        _owner: owner,
        finished,
    });
    Ok(())
}

fn wave_output(path: &Path) -> io::Result<tempfile::NamedTempFile> {
    if path
        .extension()
        .is_none_or(|s| !s.eq_ignore_ascii_case("wav"))
    {
        return Err(io::Error::other("Choose a WAV output file"));
    }
    if path.try_exists()? {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Choose a new WAV output file",
        ));
    }
    tempfile::NamedTempFile::new_in(
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )
}
fn bounce(state: &State, processed: bool, path: &Path) -> io::Result<()> {
    let mut out = wave_output(path)?;
    if state.audio.count() > 0 {
        MixStream::new(state, processed)?.write(&mut out, || true)?;
    } else {
        let (_, samples) = reference(state, processed)?;
        let mut writer = StereoWaveWriter::new(&mut out, SAMPLE_RATE, samples.len())?;
        writer.append(&samples)?;
        writer.finish()?;
    }
    out.as_file().sync_all()?;
    out.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}
pub(super) fn connect(
    ui: &MixerDesk,
    state: Rc<RefCell<State>>,
    scope: &mut SceneScope,
    draw: fn(&mut MixerDesk, &State) -> io::Result<()>,
) {
    let desk = state.clone();
    scope.keep(
        ui.monitor()
            .connect_component(ui.as_weak(), move |ui, (op, n, path)| {
                let mut state = desk.borrow_mut();
                let result = monitor(&mut state, ui, op, *n, path)
                    .and_then(|needed| if needed { draw(ui, &state) } else { Ok(()) });
                ui.set_busy(state.audio.pending.is_some());
                if op != "poll" || result.is_err() {
                    ui.set_failure(result.err().map_or_else(String::new, |e| e.to_string()));
                }
            }),
    );
    let stored = state.clone();
    scope.keep(
        ui.choose()
            .connect_component(ui.as_weak(), move |ui, slot| {
                if !(0..4).contains(slot) {
                    return;
                }
                let mut s = stored.borrow_mut();
                s.preview = *slot as usize;
                let result = draw(ui, &s);
                ui.set_failure(result.err().map_or_else(String::new, |e| e.to_string()));
            }),
    );
    scope.keep(
        ui.bounce()
            .connect_component(ui.as_weak(), move |ui, path| {
                let mut state = state.borrow_mut();
                let result = stage_bounce(&mut state, ui.get_playing(), Path::new(path));
                ui.set_busy(state.audio.pending.is_some());
                ui.set_failure(result.err().map_or_else(String::new, |e| e.to_string()));
            }),
    );
}

#[test]
fn streamed_mixer_exports_the_full_track_and_can_monitor_near_the_end() -> io::Result<()> {
    use super::{AssetDocument, GameProfile};
    let folder = tempfile::tempdir()?;
    let input = folder.path().join("音乐 素材.wav");
    let mut samples = vec![[0.25, -0.125]; SAMPLE_RATE as usize * 12 + 19];
    samples.last_mut().unwrap()[1] = 0.75;
    let mut out =
        StereoWaveWriter::new(std::fs::File::create(&input)?, SAMPLE_RATE, samples.len())?;
    out.append(&samples)?;
    out.finish()?;
    let mut state = State {
        doc: AssetDocument::open(&folder.path().join("clip.xrmix"), true)?,
        profile: GameProfile::new()?,
        preview: 0,
        graph: Default::default(),
        timeline: Default::default(),
        audio: Default::default(),
        model: None,
    };
    state.audio.tracks[0].clip = Some(Rc::new(Clip::open(&input).map_err(io::Error::other)?));
    let decoded = xrack_media::decode_effect(&input).map_err(io::Error::other)?;
    let mut mix = settings(&state, true)?.mixer(SAMPLE_RATE, 4)?;
    mix.enqueue_stereo(
        0,
        0,
        xrack_game::content::mix::StereoTrack {
            samples: decoded,
            gain: 1.,
            bus: 0,
            repeat: false,
        },
    )?;
    mix.render([0.; 3], [1., 0., 0.], &mut samples)?;
    let preview = Preview::render(&state, true, 0)?;
    assert!(preview.stream.is_some());
    assert_eq!(preview.frames, samples.len() as u64);
    assert_eq!(&preview.samples, &samples[..SAMPLE_RATE as usize]);
    let pos = preview.frames - 19;
    let last = Preview::render(&state, true, pos)?;
    assert_eq!(last.start, pos);
    assert_eq!(last.samples.len(), 19);
    // The end spike belongs at the far right regardless of the audition window.
    assert_eq!(last.trace(), preview.trace());
    let chart = preview.stream.as_ref().unwrap().overview();
    assert!(chart[0][0] < 0.3 && chart[175][0] > 0.7);
    let path = folder.path().join("out.wav");
    let wait = |state: &mut State| -> io::Result<()> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while state.audio.pending.is_some() {
            state.audio.poll()?;
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        Ok(())
    };
    stage_bounce(&mut state, true, &path)?;
    assert!(state.audio.pending.is_some() && !path.exists());
    assert!(stage_bounce(&mut state, true, &path).is_err());
    wait(&mut state)?;
    assert_eq!(std::fs::read(path)?, mix.wave(&samples)?);
    let race = folder.path().join("reserved.wav");
    stage_bounce(&mut state, true, &race)?;
    std::fs::write(&race, b"new")?;
    assert!(wait(&mut state).is_err());
    assert_eq!(std::fs::read(race)?, b"new");
    let mut sink = Vec::new();
    assert!(
        MixStream::new(&state, true)?
            .write(&mut sink, || false)
            .is_err()
    );
    assert!(sink.len() <= 80);
    Ok(())
}

#[test]
fn export_renders_stereo_pcm_without_replacing_an_existing_file() -> io::Result<()> {
    use super::{AssetDocument, GameProfile, graph, timeline};
    let d = tempfile::tempdir()?;
    let mut state = State {
        doc: AssetDocument::open(&d.path().join("mix.xrmix"), true)?,
        profile: GameProfile::new()?,
        preview: 0,
        graph: graph::Cursor::default(),
        timeline: timeline::Cursor::default(),
        audio: Default::default(),
        model: None,
    };
    state.command("mix-duck")?;
    let (wet, signal) = reference(&state, true)?;
    let (_, dry) = reference(&state, false)?;
    assert!(wet.meter(0).unwrap().reduction > 0.5);
    assert_ne!(signal, dry);
    let path = d.path().join("stage.wav");
    bounce(&state, true, &path)?;
    assert!(bounce(&state, false, &path).is_err());
    let bytes = std::fs::read(path)?;
    assert_eq!(bytes.len(), 44 + 48000 * 4);
    assert_eq!(bytes, wet.wave(&signal)?);
    Ok(())
}

#[test]
fn bus_selection_meter_and_preview_follow_reflected_edits() -> Result<(), Box<dyn std::error::Error>>
{
    use super::{AssetDocument, GameProfile, graph, mount_mixer, timeline};
    use xrack_renderer_wgpu::{Renderer, preview::PreviewScene};
    let d = tempfile::tempdir()?;
    let path = d.path().join("Dialogues.xrmix");
    let state = State {
        doc: AssetDocument::open(&path, true)?,
        profile: GameProfile::new()?,
        preview: 0,
        graph: graph::Cursor::default(),
        timeline: timeline::Cursor::default(),
        audio: Default::default(),
        model: None,
    };
    let (mut ui, _scope) = mount_mixer(state)?;
    assert_eq!(ui.get_strips().len(), 4);
    ui.emit_choose(1);
    assert!(ui.get_rows().iter().any(|r| r.key == "buses[1].gain"));
    ui.emit_edit("buses[1].gain".into(), "0".into());
    assert_eq!(ui.get_strips()[1].peak, 0.);
    ui.emit_command("undo".into());
    assert!(ui.get_strips()[1].peak > 0.);
    ui.emit_command("mix-duck".into());
    assert!(ui.get_strips()[0].reduction > 0.5, "{}", ui.get_failure());
    ui.emit_command("save".into());
    let wave = d.path().join("Dialogues.wav");
    ui.emit_bounce(wave.to_string_lossy().into_owned());
    assert_eq!(ui.get_failure(), "");
    assert_eq!(wave.metadata()?.len(), 192044);
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut scene = PreviewScene::new(Box::new(ui));
    let frame = scene.render_scaled(&mut renderer, 2.)?;
    assert!(frame.len() > 12000);
    if let Some(output) = std::env::var_os("XRACK_MIX_CAPTURE") {
        let out = Path::new(&output);
        std::fs::write(out.join("mixer.png"), frame)?;
        std::fs::copy(path, out.join("Dialogues.xrmix"))?;
        std::fs::copy(wave, out.join("Dialogues.wav"))?;
    }
    Ok(())
}
/// Reproduce an editor audition in a build without an audio device.
#[derive(clap::Args)]
pub(crate) struct Render {
    /// A saved .xrmix preset.
    #[arg(long)]
    preset: std::path::PathBuf,
    /// New stereo WAV file, sampled at 48 kHz.
    #[arg(long)]
    output: std::path::PathBuf,
    #[arg(long)]
    music: Option<std::path::PathBuf>,
    #[arg(long)]
    dialogue: Option<std::path::PathBuf>,
    #[arg(long)]
    effects: Option<std::path::PathBuf>,
    #[arg(long)]
    ambience: Option<std::path::PathBuf>,
    /// Position one input as a mono emitter. Other inputs retain stereo.
    #[arg(long,value_parser=["music","dialogue","effects","ambience"])]
    spatial: Option<String>,
    #[arg(long,requires="spatial",allow_negative_numbers=true,value_parser=clap::value_parser!(i64).range(-100..=100))]
    pan: Option<i64>,
    #[arg(long,requires="spatial",value_parser=clap::value_parser!(i64).range(1..=40))]
    distance: Option<i64>,
    #[arg(long,requires="spatial",value_parser=clap::value_parser!(i64).range(0..=100))]
    occlusion: Option<i64>,
    /// Bypass bus compressors, sends and low-pass filters.
    #[arg(long)]
    dry: bool,
}

/// Track exactly one mixed PCM block per committed simulation step. The
/// temporary file stays private until all samples and checks succeed.
pub(crate) struct TrackFile {
    writer: xrack_game::audio::StereoWaveWriter<tempfile::NamedTempFile>,
    path: std::path::PathBuf,
    next: u64,
    end: u64,
    frames: u64,
    peak: f32,
}

impl TrackFile {
    pub(crate) fn new(path: &Path, first: u32, end: u32) -> io::Result<Self> {
        use xrack_game::audio::{SAMPLE_RATE, StereoWaveWriter, sound_frame_count};
        if first == 0
            || first > end
            || path
                .extension()
                .is_none_or(|s| !s.eq_ignore_ascii_case("wav"))
        {
            return Err(io::Error::other("Choose a WAV file and a valid step range"));
        }
        let end = u64::from(end);
        let frames = sound_frame_count(u64::from(first - 1), end, xrack_game_editor::play::STEP)?;
        let dir = path
            .parent()
            .filter(|s| !s.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let file = tempfile::NamedTempFile::new_in(dir)?;
        let writer = StereoWaveWriter::with_frame_count(file, SAMPLE_RATE, frames)?;
        Ok(Self {
            writer,
            path: path.to_owned(),
            next: u64::from(first),
            end,
            frames,
            peak: 0.,
        })
    }

    pub(crate) fn append(&mut self, tick: u32, samples: &[[f32; 2]]) -> io::Result<()> {
        let frames =
            xrack_game::audio::sound_frames(u64::from(tick), xrack_game_editor::play::STEP)?;
        if u64::from(tick) != self.next
            || u64::from(tick) > self.end
            || samples.len() != frames as usize
        {
            return Err(io::Error::other(format!("Incomplete audio at step {tick}")));
        }
        self.writer.append(samples)?;
        self.peak = samples
            .as_flattened()
            .iter()
            .fold(self.peak, |v, x| v.max(x.abs()));
        self.next += 1;
        Ok(())
    }
    pub(crate) fn finish(self) -> io::Result<(u64, f32)> {
        if self.next != self.end + 1 {
            return Err(io::Error::other("Incomplete audio track"));
        }
        let file = self.writer.finish()?;
        file.as_file().sync_all()?;
        file.persist_noclobber(self.path).map_err(|e| e.error)?;
        Ok((self.frames, self.peak))
    }
}

#[derive(clap::Args)]
pub(crate) struct Soundtrack {
    /// Project with a saved asset manifest and embedded scene logic.
    #[arg(long)]
    project: std::path::PathBuf,
    /// Zero-based scene. Defaults to the recording's scene or project entry.
    #[arg(long)]
    scene: Option<u16>,
    /// Replay the same controls and per-tick checks as snapshot.
    #[arg(long)]
    replay: Option<std::path::PathBuf>,
    /// Advance the simulation and mixer before collecting samples.
    #[arg(long, default_value_t = 0)]
    start_tick: u32,
    /// Number of steps. Defaults to the rest of the replay or 150 steps.
    #[arg(long,value_parser=clap::value_parser!(u32).range(1..))]
    ticks: Option<u32>,
    #[arg(long)]
    output: std::path::PathBuf,
}
impl Soundtrack {
    fn end_tick(&self, ticks: u32, recorded: Option<u32>) -> io::Result<u32> {
        self.start_tick
            .checked_add(ticks)
            .filter(|end| ticks != 0 && recorded.is_none_or(|last| *end <= last))
            .ok_or_else(|| {
                io::Error::other(
                    "Choose a nonempty audio range within the recording and simulation clock",
                )
            })
    }

    pub(crate) fn run(&self, profile: super::GameProfile) -> io::Result<()> {
        use xrack_game::audio::SAMPLE_RATE;
        use xrack_game_editor::{
            play::{ActionReplay, AudioMode},
            player::PlayerProject,
        };
        let player = PlayerProject::open_streaming(&self.project, profile)?;
        let tape = self.replay.as_deref().map(ActionReplay::read).transpose()?;
        let slot = crate::snapshot::scene_index(player.catalog(), self.scene, tape.as_ref())?;
        let ticks = self.ticks.unwrap_or_else(|| {
            tape.as_ref()
                .map_or(150, |t| t.ticks().saturating_sub(self.start_tick))
        });
        let end = self.end_tick(ticks, tape.as_ref().map(|t| t.ticks()))?;
        let dir = tempfile::tempdir()?;
        let mut release = player.start(slot, dir.path())?;
        let session = &mut release.simulation.session;
        if let Some(tape) = tape {
            session.replay_actions(&player.catalog().names()[slot], Arc::new(tape))?;
        }
        session.audio_mode(AudioMode::Capture);
        let mut track = TrackFile::new(&self.output, self.start_tick + 1, end)?;
        for tick in 1..=end {
            session.step().map_err(io::Error::other)?;
            if tick > self.start_tick {
                track.append(tick, session.audio_frames())?;
            }
        }
        let (frames, peak) = track.finish()?;
        println!(
            "{}",
            serde_json::json!({
                "scene":slot,"start_tick":self.start_tick,"ticks":ticks,"sample_rate":SAMPLE_RATE,"frames":frames,"peak":peak,
            })
        );
        Ok(())
    }
}

#[test]
fn soundtrack_accepts_long_takes_and_checks_the_actual_recording() -> io::Result<()> {
    use clap::Parser;
    #[derive(clap::Parser)]
    struct Command {
        #[command(flatten)]
        export: Soundtrack,
    }

    let parse = |ticks| {
        Command::try_parse_from([
            "soundtrack",
            "--project",
            "input.xrgame",
            "--start-tick",
            "36001",
            "--ticks",
            ticks,
            "--output",
            "take.wav",
        ])
    };
    assert!(parse("0").is_err());
    let export = parse("7201").unwrap().export;
    assert_eq!(export.end_tick(export.ticks.unwrap(), Some(43202))?, 43202);
    assert!(export.end_tick(7201, Some(43201)).is_err());
    assert!(export.end_tick(0, None).is_err());
    assert!(export.end_tick(u32::MAX, None).is_err());

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("take.wav");
    {
        let long = TrackFile::new(&path, 1, 27 * 3600 * 50)?;
        assert!(long.frames > u64::from(u32::MAX));
        assert!(long.finish().is_err());
        assert!(!path.exists());
    }
    let mut last = TrackFile::new(&path, u32::MAX, u32::MAX)?;
    let frames =
        xrack_game::audio::sound_frames(u64::from(u32::MAX), xrack_game_editor::play::STEP)?;
    last.append(u32::MAX, &vec![[0.; 2]; frames as usize])?;
    assert_eq!(last.finish()?.0, u64::from(frames));
    assert_eq!(path.metadata()?.len(), 44 + 4 * u64::from(frames));
    Ok(())
}

impl Render {
    pub(crate) fn run(&self, profile: super::GameProfile) -> io::Result<()> {
        use super::{AssetDocument, Kind};
        let doc = AssetDocument::open(&self.preset, false)?;
        if doc.kind != Kind::Audio {
            return Err(io::Error::other("Select an .xrmix preset"));
        }
        let mut inputs = Inputs::default();
        for (index, (name, file)) in [
            ("music", &self.music),
            ("dialogue", &self.dialogue),
            ("effects", &self.effects),
            ("ambience", &self.ambience),
        ]
        .into_iter()
        .enumerate()
        {
            let track = &mut inputs.tracks[index];
            if let Some(path) = file {
                track.clip = Some(Rc::new(Clip::open(path).map_err(io::Error::other)?));
            }
            if self.spatial.as_deref() == Some(name) {
                if track.clip.is_none() {
                    return Err(io::Error::other("Select a WAV for the spatial bus"));
                }
                track.spatial = true;
                track.pan = self.pan.unwrap_or(0);
                track.distance = self.distance.unwrap_or(1);
                track.occlusion = self.occlusion.unwrap_or(0);
            }
        }
        if inputs.count() == 0 {
            return Err(io::Error::other("Select at least one WAV input"));
        }
        let state = State {
            doc,
            profile,
            preview: 0,
            graph: Default::default(),
            timeline: Default::default(),
            audio: inputs,
            model: None,
        };
        bounce(&state, !self.dry, &self.output)?;
        println!(
            "{}",
            serde_json::json!({"inputs":state.audio.count(),"sample_rate":48000,"output":self.output})
        );
        Ok(())
    }
}

#[test]
fn mix_loaded_wav_spatializes_exports_and_keeps_last_good_source()
-> Result<(), Box<dyn std::error::Error>> {
    use super::{AssetDocument, GameProfile, mount_mixer};
    let tmp = tempfile::tempdir()?;
    let setup = tmp.path().join("music.xrmix");
    let input = tmp.path().join("input.wav");
    let mut frames = vec![[0.; 2]; 24_000];
    for (i, frame) in frames.iter_mut().enumerate() {
        frame[0] = ((i as f32 * 0.04).sin() * 0.45) * (1. - i as f32 / 24000.);
    }
    let mix = AudioMix::default().mixer(48000, 4)?;
    std::fs::write(&input, mix.wave(&frames)?)?;
    let state = State {
        doc: AssetDocument::open(&setup, true)?,
        profile: GameProfile::new()?,
        preview: 0,
        graph: Default::default(),
        timeline: Default::default(),
        model: None,
        audio: Default::default(),
    };
    let (mut ui, _scope) = mount_mixer(state)?;
    ui.emit_command("save".into());
    let saved = std::fs::read(&setup)?;
    let load = |ui: &mut MixerDesk, path: &Path| {
        ui.emit_monitor("source".into(), 0, path.display().to_string());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while ui.get_busy() && std::time::Instant::now() < deadline {
            ui.emit_monitor("poll".into(), 0, String::new());
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(!ui.get_busy());
    };
    load(&mut ui, &input);
    assert_eq!(ui.get_failure(), "");
    assert_eq!(ui.get_active_inputs(), 1);
    assert_eq!(ui.get_duration_ms(), 500);
    let stereo = tmp.path().join("stereo.wav");
    ui.emit_bounce(stereo.display().to_string());
    let signal = xrack_media::decode_effect(&stereo)?;
    assert!(signal.as_chunks::<2>().0.iter().all(|f| f[1] == 0.));
    assert!(signal.as_chunks::<2>().0.iter().any(|f| f[0].abs() > 0.1));
    let bad = tmp.path().join("invalid.wav");
    std::fs::write(&bad, b"unsupported")?;
    load(&mut ui, &bad);
    assert!(!ui.get_failure().is_empty());
    assert_eq!(ui.get_track(), "input.wav");
    for (op, value) in [
        ("spatial", 0),
        ("pan", 100),
        ("distance", 10),
        ("blocked", 20),
    ] {
        ui.emit_monitor(op.into(), value, String::new());
        assert_eq!(ui.get_failure(), "");
    }
    let space = tmp.path().join("right.wav");
    ui.emit_bounce(space.display().to_string());
    let signal = xrack_media::decode_effect(&space)?;
    assert!(signal.as_chunks::<2>().0.iter().all(|f| f[0] == 0.));
    assert!(signal.as_chunks::<2>().0.iter().any(|f| f[1].abs() > 0.01));
    let cli = tmp.path().join("build.wav");
    let request = Render {
        preset: setup.clone(),
        output: cli.clone(),
        music: Some(input.clone()),
        dialogue: None,
        effects: None,
        ambience: None,
        spatial: Some("music".into()),
        pan: Some(100),
        distance: Some(10),
        occlusion: Some(20),
        dry: false,
    };
    request.run(GameProfile::new()?)?;
    assert_eq!(std::fs::read(&space)?, std::fs::read(cli)?);
    assert!(request.run(GameProfile::new()?).is_err());
    assert_eq!(std::fs::read(&setup)?, saved);
    if let Some(output) = std::env::var_os("XRACK_MIX_CAPTURE") {
        let out = Path::new(&output);
        for path in [&input, &space, &setup] {
            std::fs::copy(path, out.join(path.file_name().unwrap()))?;
        }
        let mut renderer = crate::snapshot::renderer()?;
        let mut scene = xrack_renderer_wgpu::preview::PreviewScene::new(Box::new(ui));
        std::fs::write(
            out.join("spatial-mix.png"),
            scene.render_scaled(&mut renderer, 1.)?,
        )?;
    }
    Ok(())
}
