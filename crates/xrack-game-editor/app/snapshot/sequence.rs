//! Stage images, PCM and per-step observations from one isolated Play world.
use super::{Options, View, advance, export_frame, renderer, require_new, studio, trace};
use crate::resources::audio::TrackFile;
use std::{
    fs,
    io::{self, BufWriter, Write},
    path::Path,
};
use xrack_renderer_wgpu::preview::PreviewScene;

struct Streams<'a> {
    source: &'a studio::StudioCapture,
    tick: u32,
    first: u32,
    track: Option<TrackFile>,
    trace: Option<BufWriter<fs::File>>,
}
impl Streams<'_> {
    fn sample(&mut self) -> io::Result<()> {
        if self.tick < self.first || self.track.is_none() && self.trace.is_none() {
            return Ok(());
        }
        self.source.with_play(|session| {
            if let Some(track) = &mut self.track {
                track.append(self.tick, session.audio_frames())?;
            }
            if let Some(writer) = &mut self.trace {
                trace::sample(writer, session)?;
            }
            Ok(())
        })
    }
    fn advance_to(&mut self, ui: &mut studio::Studio, target: u32) -> io::Result<()> {
        while self.tick < target {
            self.tick += 1;
            advance(ui, 1, self.tick)?;
            self.sample()?;
        }
        Ok(())
    }
}

impl Options {
    pub(super) fn render_frames(
        &self,
        source: &studio::StudioCapture,
        index: usize,
        ui: studio::Studio,
        count: u32,
        last: u32,
    ) -> io::Result<()> {
        let dir = self
            .output
            .parent()
            .filter(|s| !s.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let staging = tempfile::Builder::new()
            .prefix(".xrack-frames-")
            .tempdir_in(dir)?;
        let first = self.first_tick();
        let start = if self.audio {
            first - self.stride + 1
        } else {
            first
        };
        let track = self
            .audio
            .then(|| TrackFile::new(&staging.path().join("audio.wav"), start, last))
            .transpose()?;
        let trace = self
            .trace
            .then(|| fs::File::create_new(staging.path().join("trace.jsonl")).map(BufWriter::new))
            .transpose()?;
        let mut streams = Streams {
            source,
            tick: 0,
            first: start,
            track,
            trace,
        };
        let mut profile = self
            .profile
            .then(|| super::profile::Timeline::new(staging.path()))
            .transpose()?;
        let mut gpu = renderer()?;
        let weak = ui.as_weak();
        let mut preview = PreviewScene::new(Box::new(ui));
        let mut scene = weak
            .upgrade()
            .ok_or_else(|| io::Error::other("Lost Studio during capture"))?;
        streams.sample()?;
        let mut size = [0, 0];
        let mut png = Vec::new();
        for frame in 0..count {
            let tick = first + frame * self.stride;
            let started = self.profile.then(std::time::Instant::now);
            streams.advance_to(&mut scene, tick)?;
            let advanced = self.profile.then(std::time::Instant::now);
            let next = export_frame(&mut preview, &mut gpu, self.scale, &mut png)?;
            if let (Some(timeline), Some(start), Some(draw)) = (&mut profile, started, advanced) {
                timeline.push(source, &gpu, tick, draw - start, draw.elapsed())?;
            }
            if frame != 0 && size != next {
                return Err(io::Error::other("Viewport size changed during capture"));
            }
            size = next;
            fs::write(staging.path().join(format!("frame-{frame:06}.png")), &png)?;
        }
        let mut manifest = serde_json::json!({
            "version":1, "scene":source.catalog().names()[index],"locale":self.locale,
            "view":if self.view == View::Play {"play"} else {"replay"},
            "collisions":self.collisions,"width":size[0],"height":size[1],
            "first_tick":first,"last_tick":last,"stride":self.stride,
            "frames":count,"fixed_hz":1000/studio::play::STEP.as_millis()
        });
        if let Some(track) = streams.track {
            let (frames, peak) = track.finish()?;
            manifest["audio"] = serde_json::json!({"file":"audio.wav","first_tick":start,"sample_rate":xrack_game::audio::SAMPLE_RATE,
                "frames":frames,"peak":peak});
        }
        if let Some(mut writer) = streams.trace {
            writer.flush()?;
            manifest["trace"] =
                serde_json::json!({"file":"trace.jsonl","first_tick":start,"steps":last-start+1});
        }
        if let Some(timeline) = profile {
            timeline.write(staging.path())?;
            manifest["profile"] =
                serde_json::json!({"file":"profile.jsonl","viewer":"profile.html","frames":count});
        }
        fs::write(
            staging.path().join("manifest.json"),
            serde_json::to_vec_pretty(&manifest)?,
        )?;
        require_new(&self.output)?;
        fs::rename(staging.path(), &self.output)?;
        println!("{manifest}");
        Ok(())
    }
}
