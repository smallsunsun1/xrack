use audio_console_ui::AudioConsole;
use audio_mix_probe_ui::AudioMixProbe;
use std::{cell::RefCell, time::Instant};
use xrack_interpreter::Program;
use xrack_layout::{Size, WindowEffects, layout};
use xrack_runtime::{
    Component, MediaCommand, MediaOptions, MediaQueue, MediaSession, MediaState, MediaStatus,
};
use xrack_testing::FixedText;

#[derive(Debug, PartialEq)]
enum Output {
    Open(i64),
    Volume(i64, f64),
    Command(i64, MediaCommand),
}

impl Output {
    fn voice(&self) -> i64 {
        match *self {
            Self::Open(loops) | Self::Volume(loops, _) | Self::Command(loops, _) => loops,
        }
    }
}

thread_local! {
    static OUTPUT: RefCell<Vec<Output>> = const { RefCell::new(Vec::new()) };
}

struct Session {
    loops: i64,
    playing: bool,
}

impl MediaSession for Session {
    fn command(&mut self, command: MediaCommand) {
        self.playing = command == MediaCommand::Play;
        OUTPUT.with_borrow_mut(|events| events.push(Output::Command(self.loops, command)));
    }

    fn set_volume(&mut self, volume: f64) {
        OUTPUT.with_borrow_mut(|events| events.push(Output::Volume(self.loops, volume)));
    }

    fn configure(&mut self, options: &MediaOptions) {
        self.loops = options.loops;
        OUTPUT.with_borrow_mut(|events| events.push(Output::Open(self.loops)));
    }

    fn sample(&mut self, _: Instant) -> MediaState {
        MediaState {
            ready: true,
            playing: self.playing,
            loops_remaining: self.loops,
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
    let frame = layout(&scene, Size::new(700.0, 420.0), &mut FixedText);
    let effects = WindowEffects::collect(&scene, &frame);
    assert_eq!(effects.media().count(), 4);
    queue.sync(effects.media());
    queue.advance(Instant::now());
    let mut events = OUTPUT.take();
    events.sort_by_key(Output::voice);
    events
}

#[test]
fn overlapping_cues_duck_and_restore_only_the_ambience_voice_in_both_backends()
-> Result<(), Box<dyn std::error::Error>> {
    xrack_runtime::register_sound_backend(|path, _| {
        assert!(
            path.ends_with("examples/sound_effect/beacon.wav")
                || path.ends_with("examples/sound_effect/click.wav")
        );
        Ok(Box::new(Session {
            loops: 0,
            playing: false,
        }))
    });
    const SOURCE: &str = "examples/sound_effect/audio-console.xr";
    let preview = xrack_compiler::prepare_preview(
        include_str!("audio-console.xr"),
        SOURCE,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
    let live = program.create("AudioConsole")?;
    let mut aot = AudioConsole::new();
    let (mut aot_queue, mut live_queue) = (MediaQueue::default(), MediaQueue::default());
    let mut sample = |native: &AudioConsole| {
        let changes = update(native, &mut aot_queue);
        assert_eq!(changes, update(&live, &mut live_queue));
        changes
    };
    assert_eq!(
        sample(&aot),
        [
            Output::Open(-1),
            Output::Open(1),
            Output::Open(2),
            Output::Open(4)
        ]
    );

    let near = |left: f64, right: f64| assert!((left - right).abs() < 1e-12, "{left} vs {right}");
    let expect_room_gain = |events: Vec<Output>, expected: f64| {
        let [Output::Volume(-1, gain)] = events.as_slice() else {
            panic!("expected only a volume update to the playing ambience: {events:?}");
        };
        near(*gain, expected);
    };

    aot.invoke_start_room();
    live.invoke("start-room", &[])?;
    assert_eq!(sample(&aot), [Output::Command(-1, MediaCommand::Play)]);
    assert!(aot.get_ambience_on());

    aot.invoke_start_radio();
    live.invoke("start-radio", &[])?;
    assert_eq!(sample(&aot), [Output::Command(4, MediaCommand::Play)]);
    aot.invoke_advance_mix(0.1);
    live.invoke("advance-mix", &[0.1_f64.into()])?;
    expect_room_gain(sample(&aot), 0.39);
    assert!(aot.get_transitioning());

    aot.invoke_start_priority();
    live.invoke("start-priority", &[])?;
    assert_eq!(sample(&aot), [Output::Command(2, MediaCommand::Play)]);
    aot.invoke_advance_mix(0.1);
    live.invoke("advance-mix", &[0.1_f64.into()])?;
    expect_room_gain(sample(&aot), 0.09);
    assert!(aot.get_ducking());

    aot.invoke_stop_priority();
    live.invoke("stop-priority", &[])?;
    assert_eq!(sample(&aot), [Output::Command(2, MediaCommand::Stop)]);
    aot.invoke_advance_mix(0.2);
    live.invoke("advance-mix", &[0.2_f64.into()])?;
    expect_room_gain(sample(&aot), 0.18);

    aot.invoke_stop_radio();
    live.invoke("stop-radio", &[])?;
    assert_eq!(sample(&aot), [Output::Command(4, MediaCommand::Stop)]);
    aot.invoke_advance_mix(0.2);
    live.invoke("advance-mix", &[0.2_f64.into()])?;
    expect_room_gain(sample(&aot), 0.39);
    aot.invoke_advance_mix(0.2);
    live.invoke("advance-mix", &[0.2_f64.into()])?;
    expect_room_gain(sample(&aot), 0.6);

    aot.invoke_advance_mix(0.2);
    live.invoke("advance-mix", &[0.2_f64.into()])?;
    assert!(sample(&aot).is_empty());
    assert!(aot.get_ambience_on());
    assert!(!aot.get_ducking() && !aot.get_transitioning());
    assert_eq!(live.get("room-gain")?, aot.get_room_gain().into());

    aot.set_muted(true);
    live.set("muted", true.into())?;
    assert_eq!(
        sample(&aot),
        [
            Output::Volume(-1, 0.0),
            Output::Volume(1, 0.0),
            Output::Volume(2, 0.0),
            Output::Volume(4, 0.0)
        ]
    );
    assert!(aot.get_ambience_on());
    assert_eq!(live.get("ambience-on")?, true.into());
    assert_eq!(live.take_error(), None);
    Ok(())
}

#[test]
fn retargeting_a_duck_releases_its_original_bus_while_the_new_bus_fades()
-> Result<(), Box<dyn std::error::Error>> {
    let mut aot = AudioMixProbe::new();
    let prepared = xrack_compiler::prepare_preview(
        include_str!("audio-mix-probe.xr"),
        "examples/sound_effect/audio-mix-probe.xr",
        Default::default(),
    )?;
    let live = Program::from_module(&prepared.module)?.create("AudioMixProbe")?;
    let advance = |aot: &mut AudioMixProbe,
                   seconds: f64,
                   left: f64,
                   right: f64|
     -> Result<(), Box<dyn std::error::Error>> {
        aot.invoke_advance(seconds);
        live.invoke("advance", &[seconds.into()])?;
        for (name, actual, expected) in [
            ("left", aot.get_left(), left),
            ("right", aot.get_right(), right),
        ] {
            assert!(
                (actual - expected).abs() < 1e-12,
                "{name}: {actual} vs {expected}"
            );
            assert_eq!(live.get(name)?, actual.into());
        }
        Ok(())
    };
    advance(&mut aot, 0.4, 0.2, 1.0)?;
    aot.set_send_to("right".into());
    live.set("send-to", "right".to_owned().into())?;
    advance(&mut aot, 0.1, 0.4, 0.6)?;
    aot.set_present(false);
    live.set("present", false.into())?;
    advance(&mut aot, 0.1, 0.6, 0.7)?;
    advance(&mut aot, -1.0, 0.6, 0.7)?;
    advance(&mut aot, 0.4, 1.0, 1.0)?;
    assert!(!aot.get_ducking() && !aot.get_transitioning());
    assert_eq!(live.get("ducking")?, false.into());
    assert_eq!(live.take_error(), None);
    Ok(())
}
