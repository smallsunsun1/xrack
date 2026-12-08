use acoustic_lab_ui::AcousticLab;
use beacon_rooms_ui::BeaconRooms;
use planar_acoustics_ui::PlanarAcoustics;
use std::{cell::RefCell, time::Instant};
use xrack_interpreter::Program;
use xrack_layout::{Size, WindowEffects, layout};
use xrack_runtime::{
    Component, MediaCommand, MediaOptions, MediaQueue, MediaSession, MediaState, MediaStatus, Value,
};
use xrack_testing::FixedText;

#[derive(Debug, PartialEq)]
enum Output {
    Open,
    Configure(i64),
    Spatial([f32; 2]),
    LowPass(f64),
    Volume(f64),
    Command(MediaCommand),
}

thread_local! {
    static OUTPUT: RefCell<Vec<Output>> = const { RefCell::new(Vec::new()) };
}

struct Sound {
    playing: bool,
    track_volume: bool,
}

impl MediaSession for Sound {
    fn command(&mut self, command: MediaCommand) {
        self.playing = command == MediaCommand::Play;
        OUTPUT.with_borrow_mut(|events| events.push(Output::Command(command)));
    }

    fn set_volume(&mut self, volume: f64) {
        if self.track_volume {
            OUTPUT.with_borrow_mut(|events| events.push(Output::Volume(volume)));
        }
    }

    fn configure(&mut self, options: &MediaOptions) {
        OUTPUT.with_borrow_mut(|events| events.push(Output::Configure(options.loops)));
    }

    fn set_sound_spatial(&mut self, gains: Option<[f32; 2]>) {
        if let Some(gains) = gains {
            OUTPUT.with_borrow_mut(|events| events.push(Output::Spatial(gains)));
        }
    }

    fn set_sound_low_pass(&mut self, cutoff_hz: f64) {
        OUTPUT.with_borrow_mut(|events| events.push(Output::LowPass(cutoff_hz)));
    }

    fn sample(&mut self, _: Instant) -> MediaState {
        MediaState {
            ready: true,
            playing: self.playing,
            loops_remaining: if self.playing { -1 } else { 0 },
            status: if self.playing {
                MediaStatus::Playing
            } else {
                MediaStatus::Ready
            },
            ..MediaState::default()
        }
    }

    fn active(&self) -> bool {
        self.playing
    }
}

fn update(ui: &impl Component, queue: &mut MediaQueue) -> Vec<Output> {
    let scene = ui.render_shared();
    let frame = layout(&scene, Size::new(704.0, 468.0), &mut FixedText);
    let effects = WindowEffects::collect(&scene, &frame);
    assert_eq!(effects.media().count(), 1);
    queue.sync(effects.media());
    queue.advance(Instant::now());
    OUTPUT.take()
}

fn register_demo_backend() {
    xrack_runtime::register_sound_backend(|path, volume| {
        assert!(
            path.ends_with("examples/sound_effect/beacon.wav"),
            "{path:?}"
        );
        assert_eq!(volume, 0.52);
        OUTPUT.with_borrow_mut(|events| events.push(Output::Open));
        Ok(Box::new(Sound {
            playing: false,
            track_volume: false,
        }))
    });
}

#[test]
fn wall_and_source_motion_update_the_same_playing_voice_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    register_demo_backend();

    const SOURCE: &str = "examples/sound_effect/sound-occlusion.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("sound-occlusion.xr"),
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let interpreted = program.create("AcousticLab")?;
    let mut aot = AcousticLab::new();
    let (mut aot_queue, mut interpreted_queue) = (MediaQueue::default(), MediaQueue::default());

    let opened = update(&aot, &mut aot_queue);
    assert_eq!(opened, update(&interpreted, &mut interpreted_queue));
    let [Output::Open, Output::Configure(-1), Output::Spatial(clear)] = opened.as_slice() else {
        return Err(format!("unexpected preload events: {opened:?}").into());
    };
    assert!(clear[0] > clear[1]);
    aot.invoke_start_audio();
    interpreted.invoke("start-audio", &[])?;
    assert_eq!(
        update(&aot, &mut aot_queue),
        [Output::Command(MediaCommand::Play)]
    );
    assert_eq!(
        update(&interpreted, &mut interpreted_queue),
        [Output::Command(MediaCommand::Play)]
    );

    aot.invoke_set_wall(true);
    interpreted.invoke("set-wall", &[Value::Bool(true)])?;
    let obstructed = update(&aot, &mut aot_queue);
    assert_eq!(obstructed, update(&interpreted, &mut interpreted_queue));
    let [Output::Spatial(muffled), Output::LowPass(850.0)] = obstructed.as_slice() else {
        return Err(format!("unexpected obstruction events: {obstructed:?}").into());
    };
    assert!((muffled[0] - 0.35 * clear[0]).abs() < 1e-6);
    assert!(aot.get_occluded() && aot.get_playing());
    assert_eq!(interpreted.get("occluded")?, Value::Bool(true));
    assert_eq!(interpreted.get("cutoff")?, Value::Float(850.0));

    aot.set_source_right(true);
    interpreted.set("source-right", Value::Bool(true))?;
    let right = update(&aot, &mut aot_queue);
    assert_eq!(right, update(&interpreted, &mut interpreted_queue));
    let [Output::Spatial(right)] = right.as_slice() else {
        return Err(format!("unexpected pan events: {right:?}").into());
    };
    assert!((right[1] - muffled[0]).abs() < 1e-6 && right[1] > right[0]);

    aot.set_source_far(true);
    interpreted.set("source-far", Value::Bool(true))?;
    let distant = update(&aot, &mut aot_queue);
    assert_eq!(distant, update(&interpreted, &mut interpreted_queue));
    let [Output::Spatial(distant)] = distant.as_slice() else {
        return Err(format!("unexpected distance events: {distant:?}").into());
    };
    assert!(distant[1] < right[1]);

    aot.invoke_set_wall(false);
    interpreted.invoke("set-wall", &[Value::Bool(false)])?;
    let restored = update(&aot, &mut aot_queue);
    assert_eq!(restored, update(&interpreted, &mut interpreted_queue));
    assert!(
        matches!(restored.as_slice(), [Output::Spatial(clear), Output::LowPass(0.0)]
        if clear[1] > distant[1])
    );
    assert!(aot.get_playing() && !aot.get_occluded());
    assert_eq!(interpreted.get("playing")?, Value::Bool(true));
    assert_eq!(interpreted.get("occluded")?, Value::Bool(false));
    assert_eq!(interpreted.take_error(), None);
    Ok(())
}

#[test]
fn planar_occlusion_and_listener_orientation_update_the_playing_voice_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    register_demo_backend();
    const SOURCE: &str = "examples/sound_effect/planar-acoustics.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("planar-acoustics.xr"),
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let live = program.create("PlanarAcoustics")?;
    let mut aot = PlanarAcoustics::new();
    let (mut aot_queue, mut live_queue) = (MediaQueue::default(), MediaQueue::default());
    let mut sample = |native: &PlanarAcoustics| {
        let changes = update(native, &mut aot_queue);
        assert_eq!(changes, update(&live, &mut live_queue));
        changes
    };
    let opened = sample(&aot);
    let [Output::Open, Output::Configure(-1), Output::Spatial(left)] = opened.as_slice() else {
        return Err(format!("unexpected preload events: {opened:?}").into());
    };
    assert!(left[0] > left[1]);

    aot.invoke_start_audio();
    live.invoke("start-audio", &[])?;
    assert_eq!(sample(&aot), [Output::Command(MediaCommand::Play)]);

    aot.set_source_right(true);
    live.set("source-right", true.into())?;
    assert_eq!(sample(&aot), [Output::Spatial([left[1], left[0]])]);

    aot.set_listener_turned(true);
    live.set("listener-turned", true.into())?;
    assert_eq!(sample(&aot), [Output::Spatial(*left)]);

    aot.invoke_set_wall(true);
    live.invoke("set-wall", &[true.into()])?;
    let blocked = sample(&aot);
    let [Output::Spatial(muffled), Output::LowPass(850.0)] = blocked.as_slice() else {
        return Err(format!("unexpected obstruction events: {blocked:?}").into());
    };
    assert!((muffled[0] - 0.35 * left[0]).abs() < 1e-6);
    assert!(aot.get_occluded() && aot.get_playing());

    aot.set_source_far(true);
    live.set("source-far", true.into())?;
    let moved = sample(&aot);
    let [Output::Spatial(far)] = moved.as_slice() else {
        return Err(format!("unexpected distance events: {moved:?}").into());
    };
    let energy = |gains: &[f32; 2]| gains[0].powi(2) + gains[1].powi(2);
    assert!(energy(far) < energy(muffled));
    assert!(far[0] > far[1]);

    aot.invoke_set_wall(false);
    live.invoke("set-wall", &[false.into()])?;
    let cleared = sample(&aot);
    assert!(
        matches!(cleared.as_slice(), [Output::Spatial(gains), Output::LowPass(0.0)]
            if energy(gains) > energy(far))
    );
    assert!(aot.get_playing() && !aot.get_occluded());
    assert_eq!(live.get("playing")?, true.into());
    assert_eq!(live.get("occluded")?, false.into());
    assert_eq!(live.take_error(), None);
    Ok(())
}

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn audio_rooms() -> TestResult<(BeaconRooms, xrack_interpreter::Instance)> {
    let file = "examples/sound_effect/beacon-rooms.xr";
    let preview =
        xrack_compiler::prepare_preview(include_str!("beacon-rooms.xr"), file, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, file, None)?;
    let live = program.create("BeaconRooms")?;
    live.set("automatic", false.into())?;
    let mut native = BeaconRooms::new();
    native.set_automatic(false);
    Ok((native, live))
}

fn compare_mix(native: &BeaconRooms, live: &xrack_interpreter::Instance) -> TestResult {
    for (name, value) in [
        ("outside", native.get_outside()),
        ("yard", native.get_yard()),
        ("booth", native.get_booth()),
        ("cutoff", native.get_cutoff()),
        ("volume", native.get_volume()),
    ] {
        assert_eq!(live.get(name)?, Value::Float(value), "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn zones_fade_the_same_playing_voice_and_keep_the_mix_across_coordinate_modes() -> TestResult {
    xrack_runtime::register_sound_backend(|path, _| {
        assert!(
            path.ends_with("examples/sound_effect/beacon.wav"),
            "{path:?}"
        );
        OUTPUT.with_borrow_mut(|events| events.push(Output::Open));
        Ok(Box::new(Sound {
            playing: false,
            track_volume: true,
        }))
    });
    let (mut native, live) = audio_rooms()?;
    native.invoke_setup();
    live.invoke("setup", &[])?;
    let (mut native_sound, mut live_sound) = (MediaQueue::default(), MediaQueue::default());
    assert_eq!(
        update(&native, &mut native_sound),
        update(&live, &mut live_sound)
    );
    native.invoke_start_audio();
    live.invoke("start-audio", &[])?;
    let first = update(&native, &mut native_sound);
    assert_eq!(first, update(&live, &mut live_sound));
    assert!(first.contains(&Output::Command(MediaCommand::Play)));

    native.invoke_move("Yard".into());
    live.invoke("move", &[Value::String("Yard".into())])?;
    native.invoke_settle();
    live.invoke("settle", &[])?;
    assert_eq!(native.get_yard(), 1.0);
    assert_eq!(native.get_cutoff(), 0.0);
    compare_mix(&native, &live)?;
    assert_eq!(
        update(&native, &mut native_sound),
        update(&live, &mut live_sound)
    );

    native.invoke_move("Door".into());
    live.invoke("move", &[Value::String("Door".into())])?;
    native.invoke_advance_sound(0.2);
    live.invoke("advance-sound", &[0.2.into()])?;
    assert_eq!(native.get_booth(), 0.5);
    assert!((native.get_yard() - 0.75_f64.sqrt()).abs() < 1e-12);
    let cutoff = 20_000_f64.powf(0.75) * 800_f64.powf(0.25);
    assert!((native.get_cutoff() - cutoff).abs() < 1e-8);
    compare_mix(&native, &live)?;
    let changed = update(&native, &mut native_sound);
    assert_eq!(changed, update(&live, &mut live_sound));
    assert!(changed.contains(&Output::LowPass(native.get_cutoff())));
    assert!(changed.contains(&Output::Volume(native.get_volume())));
    assert!(
        !changed
            .iter()
            .any(|entry| matches!(entry, Output::Open | Output::Command(_)))
    );

    native.invoke_settle();
    live.invoke("settle", &[])?;
    assert!((native.get_cutoff() - 4000.0).abs() < 1e-8);
    let blend = (
        native.get_outside(),
        native.get_yard(),
        native.get_booth(),
        native.get_cutoff(),
    );
    native.invoke_switch_space();
    live.invoke("switch-space", &[])?;
    native.invoke_settle();
    live.invoke("settle", &[])?;
    compare_mix(&native, &live)?;
    assert_eq!(
        blend,
        (
            native.get_outside(),
            native.get_yard(),
            native.get_booth(),
            native.get_cutoff()
        )
    );

    native.invoke_disable_booth();
    live.invoke("disable-booth", &[])?;
    native.invoke_advance_sound(0.2);
    live.invoke("advance-sound", &[0.2.into()])?;
    compare_mix(&native, &live)?;
    assert_eq!(native.get_booth(), 0.5);
    native.invoke_settle();
    live.invoke("settle", &[])?;
    assert_eq!(native.get_booth(), 0.0);
    assert_eq!(native.get_cutoff(), 0.0);
    compare_mix(&native, &live)?;
    let restored = update(&native, &mut native_sound);
    assert_eq!(restored, update(&live, &mut live_sound));
    assert!(
        !restored
            .iter()
            .any(|entry| matches!(entry, Output::Open | Output::Command(_)))
    );
    assert!(native.get_playing());
    Ok(())
}

#[test]
fn equal_priority_areas_share_power_without_leaving_an_unassigned_dry_signal() -> TestResult {
    let (mut native, live) = audio_rooms()?;
    native.set_equal_priority(true);
    live.set("equal-priority", true.into())?;
    native.invoke_setup();
    live.invoke("setup", &[])?;
    native.invoke_move("Door".into());
    live.invoke("move", &[Value::String("Door".into())])?;
    native.invoke_settle();
    live.invoke("settle", &[])?;
    assert_eq!(native.get_outside(), 0.0);
    assert!((native.get_booth().powi(2) - 1.0 / 3.0).abs() < 1e-12);
    assert!((native.get_yard().powi(2) - 2.0 / 3.0).abs() < 1e-12);
    compare_mix(&native, &live)
}
