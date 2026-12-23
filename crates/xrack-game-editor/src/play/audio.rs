//! Sound playback follows the fixed simulation clock. Native output and
//! offline capture are optional consumers of exactly the same PCM blocks.
use super::{
    EditError, GlobalTransform, Placement, Reflect, Registry, Session, World, WorldMap, invalid, io,
};
use crate::assets::Sounds;
use xrack_game::{
    audio::mix::{SceneMixer, SceneVoice},
    audio::{AudioMix, SAMPLE_RATE, SoundFinished, SoundListener, SoundSource, sound_frames},
};
use xrack_runtime::Vector3D;

pub(super) fn expose(reg: &mut Registry) -> Result<(), EditError> {
    reg.register_method::<SoundSource, (), ()>("SoundSource", "play-sound", &[], |source, ()| {
        source.play();
        Ok(())
    })?;
    reg.register_method::<SoundSource, (), ()>("SoundSource", "stop-sound", &[], |source, ()| {
        source.stop();
        Ok(())
    })?;
    reg.register_method::<SoundSource, (bool,), ()>(
        "SoundSource",
        "pause-sound",
        &["paused"],
        |source, (paused,)| {
            source.playing = !paused;
            Ok(())
        },
    )?;
    reg.register_query::<SoundSource, (), i64>("SoundSource", "sound-frame", &[], |source, ()| {
        Ok(source.cursor.into())
    })?;
    reg.register_event::<SoundSource, SoundFinished, ()>(
        "SoundSource",
        "sound-finished",
        &[],
        |e| Some((e.actor, ())),
    )
}

pub fn validate_audio(map: &WorldMap, bank: &Sounds) -> io::Result<()> {
    for set in map.scene.component_sets() {
        if let Some(fields) = set.get("SoundSource") {
            let mut src = SoundSource::default();
            for (key, value) in fields {
                if key != "$version" {
                    src.write_field(key, value).map_err(io::Error::other)?;
                }
            }
            src.validate()?;
            if let Some(key) = src.clip.key()
                && !bank.contains_key(key)
            {
                return Err(invalid(&format!("Missing sound clip {key}")));
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AudioMode {
    /// Preserve cursors, one-shot events and save data without mixing PCM.
    #[default]
    Silent,
    /// Keep the last completed tick for deterministic offline inspection.
    Capture,
    /// Submit stereo PCM on the shared output. Failure does not stop a game.
    Device,
}

#[derive(Default)]
pub(super) struct Playback {
    bank: std::sync::Arc<Sounds>,
    mode: AudioMode,
    mix: Option<SceneMixer>,
    pcm: Vec<[f32; 2]>,
    #[cfg(not(target_arch = "wasm32"))]
    device: Option<xrack_media::StereoStream>,
    error: Option<String>,
    tail: u32,
}
impl Session {
    /// Bind the assets once when using GameProfile directly. Simulation
    /// and Studio do this at installation, before the first fixed tick.
    pub fn set_sounds(&mut self, bank: &Sounds) -> io::Result<()> {
        crate::assets::validate_bank(bank)?;
        validate_audio(&self.scene, bank)?;
        self.profile.bind_sounds(bank)?;
        self.audio = Playback {
            bank: self.profile.sounds.clone(),
            mode: self.audio.mode,
            ..Default::default()
        };
        Ok(())
    }
    pub fn audio_mode(&mut self, mode: AudioMode) {
        if self.audio.mode != mode {
            self.audio = Playback {
                bank: std::mem::take(&mut self.audio.bank),
                mode,
                ..Default::default()
            };
        }
    }
    pub fn audio_frames(&self) -> &[[f32; 2]] {
        &self.audio.pcm
    }
    pub fn audio_error(&self) -> Option<&str> {
        self.audio.error.as_deref()
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn audio_stats(&self) -> Option<xrack_media::StreamStats> {
        self.audio.device.as_ref().map(|v| v.stats())
    }
    pub(super) fn pause_after_step(&mut self) {
        // A completed replay pauses at the end of its last step. The offline
        // consumer still needs that step's samples after Session::step returns.
        if self.audio.mode == AudioMode::Capture {
            self.release_inputs();
            self.runtime.app.pause(true);
        } else {
            self.pause(true);
        }
    }
    pub fn clear_audio(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(output) = self.audio.device.as_mut() {
            output.clear();
        }
        self.audio.pcm.clear();
    }
}
fn listener(world: &World) -> ([f32; 3], [f32; 3]) {
    let explicit = world
        .join::<SoundListener, Placement>()
        .filter(|(_, ears, _)| ears.enabled)
        .min_by_key(|(_, ears, place)| (std::cmp::Reverse(ears.priority), place.id))
        .map(|(e, _, _)| e);
    let target = explicit
        .or_else(|| {
            world
                .join::<xrack_game::view::CameraTarget2D, Placement>()
                .filter(|(_, cam, _)| cam.enabled)
                .min_by_key(|(_, cam, p)| (std::cmp::Reverse(cam.priority), p.id))
                .map(|(e, _, _)| e)
        })
        .or_else(|| {
            world
                .ordered::<Placement>()
                .filter(|(_, p)| p.kind == "spawn")
                .min_by_key(|(_, p)| p.id)
                .map(|(e, _)| e)
        });
    let Some(pose) = target.and_then(|e| world.get::<GlobalTransform>(e)) else {
        return ([0.; 3], [1., 0., 0.]);
    };
    let p = pose.current.origin();
    let mut right = Vector3D::new(1., 0., 0.);
    if explicit.is_some() {
        let x = pose.current.map_vector(right).normalized();
        if x.x * x.x + x.y * x.y + x.z * x.z > 0.99 {
            right = x;
        }
    }
    (
        [p.x as f32, p.y as f32, p.z as f32],
        [right.x as f32, right.y as f32, right.z as f32],
    )
}
impl Playback {
    pub(super) fn new(bank: std::sync::Arc<Sounds>) -> Self {
        Self {
            bank,
            ..Default::default()
        }
    }
    pub(super) fn step(&mut self, world: &mut World, tick: u64) -> io::Result<()> {
        if self.bank.is_empty() && self.mode != AudioMode::Capture {
            return Ok(());
        }
        let n = sound_frames(tick, super::STEP)?;
        if self.mode != AudioMode::Silent {
            self.render(world, n)?;
        }
        let mut ended = Vec::new();
        for (entity, source, place) in world.join_mut::<SoundSource, Placement>() {
            if source.playing
                && let Some(key) = source.clip.key()
                && let Some(clip) = self.bank.get(key)
                && source.advance(clip, u64::from(n))
            {
                ended.push((place.id, entity));
            }
        }
        ended.sort_unstable();
        for (_, actor) in ended {
            world.send(SoundFinished { actor });
        }
        Ok(())
    }
    fn render(&mut self, world: &World, n: u32) -> io::Result<()> {
        let active = world
            .join::<SoundSource, Placement>()
            .filter_map(|(e, s, p)| {
                if !s.playing {
                    return None;
                }
                let clip = self.bank.get(s.clip.key()?)?;
                let position = world.get::<GlobalTransform>(e).map_or([0.; 3], |t| {
                    let v = t.current.origin();
                    [v.x as f32, v.y as f32, v.z as f32]
                });
                Some(SceneVoice {
                    id: p.id.into(),
                    settings: s,
                    clip,
                    position,
                })
            });
        let mut active = active.peekable();
        if active.peek().is_some() {
            self.tail = SAMPLE_RATE * 2;
        } else if self.tail == 0 {
            self.mix = None;
            self.pcm.clear();
            if self.mode == AudioMode::Capture {
                self.pcm.resize(n as usize, [0.; 2]);
            }
            #[cfg(not(target_arch = "wasm32"))]
            if self
                .device
                .as_ref()
                .is_some_and(|s| s.stats().queued_frames == 0)
            {
                self.device = None;
            }
            return Ok(());
        } else {
            self.tail = self.tail.saturating_sub(n);
        }
        let fallback = AudioMix::default();
        let settings = world
            .join::<AudioMix, Placement>()
            .min_by_key(|(_, _, p)| p.id)
            .map_or(&fallback, |(_, b, _)| b);
        let stage = match self.mix.as_mut() {
            Some(mix) => mix,
            None => self.mix.insert(SceneMixer::new(settings, 64)?),
        };
        let (position, right) = listener(world);
        self.pcm.resize(n as usize, [0.; 2]);
        stage.render(settings, active, position, right, &mut self.pcm)?;
        #[cfg(not(target_arch = "wasm32"))]
        if self.mode == AudioMode::Device && self.error.is_none() {
            let result = match self.device.as_mut() {
                Some(stream) => stream.write(&self.pcm),
                None => xrack_media::StereoStream::open(4800, 1440)
                    .and_then(|device| self.device.insert(device).write(&self.pcm)),
            };
            if let Err(e) = result {
                self.device = None;
                self.error = Some(e);
            }
        }
        Ok(())
    }
}
