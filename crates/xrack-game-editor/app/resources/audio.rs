//! Interactive audition uses the production signal processors. Temporary
//! inputs stay out of the asset and an export never replaces another file.
use super::{Rc, RefCell, SceneScope, State, io};
use mixer_ui::{MixerDesk, Strip};
use std::{io::Write, path::Path, sync::Arc};
use xrack_ecs::Reflect;
use xrack_game::{
    audio::AudioMix,
    content::mix::{Mixer, Voice},
};

struct Clip {
    name: String,
    stereo: Arc<[f32]>,
    mono: Arc<[f32]>,
}
impl Clip {
    fn open(path: &Path) -> Result<Self, String> {
        let clip = xrack_game::audio::SoundClip::from_stereo(xrack_media::decode_effect(path)?)
            .map_err(|e| e.to_string())?;
        let stereo = clip.stereo();
        let mono = clip.mono();
        Ok(Self {
            name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            stereo,
            mono,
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
struct Pending {
    slot: usize,
    _owner: SceneScope,
    pool: xrack_assets::AssetPool<u8, Clip>,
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
        pool.preload(0, 8 << 20, scope.token(), move |_| Clip::open(&file))
            .map_err(io::Error::other)?;
        self.pending = Some(Pending {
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
        if let Some((_, error)) = job.pool.poll().into_iter().next() {
            return Err(io::Error::other(error));
        }
        if let Some(clip) = job.pool.get(&0) {
            self.tracks[job.slot].clip = Some(clip);
            Ok(true)
        } else {
            self.pending = Some(job);
            Ok(false)
        }
    }
    fn enqueue(&self, mix: &mut Mixer) -> io::Result<usize> {
        let mut length = 0;
        for (bus, track) in self.tracks.iter().enumerate() {
            let Some(clip) = &track.clip else {
                continue;
            };
            length = length.max(clip.mono.len());
            if self.solo.is_some_and(|s| s != bus) {
                continue;
            }
            if track.spatial {
                let d = track.distance.max(1) as f32;
                let pan = track.pan as f32 / 100.;
                mix.enqueue(
                    bus as u64,
                    0,
                    Voice {
                        mono: clip.mono.clone(),
                        position: [pan * d, 0., (1. - pan * pan).max(0.).sqrt() * d],
                        gain: 1.,
                        radius: 40.,
                        obstruction: track.occlusion as f32 / 100.,
                        bus,
                        repeat: false,
                    },
                )?;
            } else {
                mix.enqueue_stereo(
                    bus as u64,
                    0,
                    xrack_game::content::mix::StereoTrack {
                        samples: clip.stereo.clone(),
                        gain: 1.,
                        bus,
                        repeat: false,
                    },
                )?;
            }
        }
        Ok(length)
    }
    fn display(&self, ui: &mut MixerDesk, slot: usize, signal: Vec<[f32; 2]>) -> io::Result<()> {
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
        ui.set_duration_ms(signal.len().div_ceil(48) as i64);
        ui.set_spatial(input.spatial && input.clip.is_some());
        ui.set_pan(input.pan as f64);
        ui.set_distance(input.distance.max(1) as f64);
        ui.set_blocked(input.occlusion as f64);
        let trace = xrack_game_editor::resources::waveform(&signal, 176);
        ui.set_trace(trace);
        if let Some(player) = self.player.borrow().as_ref() {
            player
                .replace(signal, 0.35, self.repeating, true)
                .map_err(io::Error::other)?;
        }
        ui.set_listening(self.player.borrow().is_some());
        Ok(())
    }
    fn poll_playback(&mut self, ui: &mut MixerDesk) -> io::Result<()> {
        let player = self.player.get_mut();
        if let Some(p) = player {
            match p.frame() {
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
                let (_, signal) = reference(s, ui.get_playing())?;
                *s.audio.player.get_mut() = Some(
                    xrack_media::StereoPreview::start(signal, 0.35, s.audio.repeating)
                        .map_err(io::Error::other)?,
                );
            }
            ui.set_listening(s.audio.player.get_mut().is_some());
            ui.set_cursor_ms(0);
            return Ok(false);
        }
        _ => return Err(io::Error::other("Unknown audio control or invalid value")),
    }
    Ok(true)
}

fn reference(state: &State, processed: bool) -> io::Result<(Mixer, Vec<[f32; 2]>)> {
    let mut preset = AudioMix::from_fields(state.doc.fields()).map_err(io::Error::other)?;
    if !processed {
        for b in &mut preset.buses {
            b.ratio = 1;
            b.cutoff = 0;
            b.send = 0;
        }
    }
    let mut mix = preset.mixer(48000, 4)?;
    if state.audio.count() != 0 {
        let frames = state.audio.enqueue(&mut mix)?;
        let mut output = vec![[0.; 2]; frames];
        mix.render([0.; 3], [1., 0., 0.], &mut output)?;
        return Ok((mix, output));
    }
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
    let (mix, signal) = reference(s, ui.get_playing())?;
    s.audio.display(ui, s.preview, signal)?;
    let preset = AudioMix::from_fields(s.doc.fields()).map_err(io::Error::other)?;
    ui.set_selected(s.preview as i64);
    let strips = preset
        .buses
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let meter = mix.meter(i).unwrap_or_default();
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
fn bounce(state: &State, processed: bool, path: &Path) -> io::Result<()> {
    let (mix, output) = reference(state, processed)?;
    write_wave(path, &mix, &output)
}
fn write_wave(path: &Path, mix: &Mixer, output: &[[f32; 2]]) -> io::Result<()> {
    if path
        .extension()
        .is_none_or(|s| !s.eq_ignore_ascii_case("wav"))
    {
        return Err(io::Error::other("Choose a WAV output file"));
    }
    let mut out = tempfile::NamedTempFile::new_in(
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?;
    out.write_all(&mix.wave(output)?)?;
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
                let result = bounce(&state.borrow(), ui.get_playing(), Path::new(path));
                ui.set_failure(result.err().map_or_else(String::new, |e| e.to_string()));
            }),
    );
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
    next: u32,
    end: u32,
    frames: usize,
    peak: f32,
}

impl TrackFile {
    pub(crate) fn new(path: &Path, first: u32, end: u32) -> io::Result<Self> {
        use xrack_game::audio::{SAMPLE_RATE, StereoWaveWriter, sound_frames};
        if first == 0
            || first > end
            || end > 36000
            || path
                .extension()
                .is_none_or(|s| !s.eq_ignore_ascii_case("wav"))
        {
            return Err(io::Error::other("Choose a WAV file and a valid step range"));
        }
        let frames = (first..=end).try_fold(0usize, |n, tick| {
            sound_frames(u64::from(tick), xrack_game_editor::play::STEP)
                .map(|count| n + count as usize)
        })?;
        let dir = path
            .parent()
            .filter(|s| !s.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let file = tempfile::NamedTempFile::new_in(dir)?;
        let writer = StereoWaveWriter::new(file, SAMPLE_RATE, frames)?;
        Ok(Self {
            writer,
            path: path.to_owned(),
            next: first,
            end,
            frames,
            peak: 0.,
        })
    }

    pub(crate) fn append(&mut self, tick: u32, samples: &[[f32; 2]]) -> io::Result<()> {
        let frames =
            xrack_game::audio::sound_frames(u64::from(tick), xrack_game_editor::play::STEP)?;
        if tick != self.next || tick > self.end || samples.len() != frames as usize {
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
    pub(crate) fn finish(self) -> io::Result<(usize, f32)> {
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
    #[arg(long, default_value_t=0,value_parser=clap::value_parser!(u32).range(0..36000))]
    start_tick: u32,
    /// Capture up to 7200 steps. Defaults to the rest of the replay or 150 steps.
    #[arg(long,value_parser=clap::value_parser!(u32).range(1..=7200))]
    ticks: Option<u32>,
    #[arg(long)]
    output: std::path::PathBuf,
}
impl Soundtrack {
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
        let end = self.start_tick + ticks;
        if !(1..=7200).contains(&ticks)
            || end > 36000
            || tape.as_ref().is_some_and(|t| end > t.ticks())
        {
            return Err(io::Error::other(
                "Choose 1 to 7200 audio steps within the recording and first 36000 ticks",
            ));
        }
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
