use std::{path::Path, time::Instant};
use xrack_layout::{Size, TextMeasurer, WindowEffects, layout};
use xrack_runtime::{Component, MediaCommand, MediaQueue, MediaSession, MediaState, MediaStatus};

const SOURCE: &str = "examples/sound_effect/sound_effect.xr";

struct Text;

impl TextMeasurer for Text {
    fn measure(&mut self, text: &str, _: f32, width: f32) -> Size {
        Size::new((text.chars().count() as f32 * 7.0).min(width), 16.0)
    }
}

fn tick(ui: &impl Component) {
    let scene = ui.render_shared();
    assert!(scene.find("confirmation").is_none());
    let layout = layout(&scene, Size::new(400.0, 310.0), &mut Text);
    let effects = WindowEffects::collect(&scene, &layout);
    assert_eq!(effects.media().count(), 1);
    let mut queue = MediaQueue::default();
    queue.sync(effects.media());
    queue.advance(Instant::now());
}

#[test]
fn sound_effect_is_nonvisual_and_uses_declaration_directory() {
    struct Loaded;

    impl MediaSession for Loaded {
        fn command(&mut self, _: MediaCommand) {}
        fn set_volume(&mut self, _: f64) {}
        fn sample(&mut self, _: Instant) -> MediaState {
            MediaState {
                ready: true,
                status: MediaStatus::Ready,
                ..MediaState::default()
            }
        }
        fn active(&self) -> bool {
            false
        }
    }

    xrack_runtime::register_sound_backend(|path, volume| {
        assert!(
            path.ends_with(Path::new("examples/sound_effect/click.wav")),
            "{path:?}"
        );
        assert_eq!(volume, 0.35);
        Ok(Box::new(Loaded))
    });

    let aot = sound_ui::SoundDemo::new();
    tick(&aot);
    assert!(aot.get_sound_ready());
    assert_eq!(aot.get_sound_status(), "ready");

    let document = xrack_compiler::parse(&std::fs::read_to_string(SOURCE).unwrap()).unwrap();
    let module = xrack_compiler::lower(&document, SOURCE).unwrap();
    let interpreted = xrack_interpreter::load_mlir(&module.to_mlir())
        .unwrap()
        .create("SoundDemo")
        .unwrap();
    tick(&interpreted);
    assert_eq!(
        interpreted.get("sound-status").unwrap(),
        xrack_runtime::Value::String("ready".into())
    );
}

#[test]
fn sound_effect_rejects_visual_bindings_and_video_commands() {
    let source = std::fs::read_to_string(SOURCE).unwrap();
    for (from, to, expected) in [
        ("volume <- 0.35;", "width <- 10px;", "width"),
        ("volume <- 0.35;", "ready <- true;", "read-only"),
        ("confirmation.play();", "confirmation.pause();", "pause"),
        (
            "confirmation.play();",
            "confirmation.play(1);",
            "takes no arguments",
        ),
    ] {
        assert!(source.contains(from), "missing fixture statement: {from}");
        let document = xrack_compiler::parse(&source.replacen(from, to, 1)).unwrap();
        let error = xrack_compiler::lower(&document, SOURCE).unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }

    let output = Path::new(SOURCE).with_extension("mlir");
    let text = xrack_compiler::export_mlir_to(
        &xrack_compiler::parse(&source).unwrap(),
        SOURCE,
        None,
        &output,
    )
    .unwrap();
    assert!(
        text.contains("xr.media_source_file = \"sound_effect.xr\""),
        "{text}"
    );
    let invalid = text.replacen("method = \"play\"", "method = \"pause\"", 1);
    let error = xrack_compiler::mlir::process(&invalid).unwrap_err();
    assert!(
        error.contains("requires a media owner supporting this command"),
        "{error}"
    );
}

#[test]
fn spatial_scene_bindings_route_the_same_voice_in_aot_and_interpreter() {
    use std::cell::RefCell;
    use xrack_runtime::{MediaOptions, Value};

    #[derive(Debug, PartialEq)]
    enum Output {
        Open,
        Configure(i64),
        Spatial(Option<[f32; 2]>),
        Command(MediaCommand),
    }

    thread_local! {
        static OUTPUT: RefCell<Vec<Output>> = const { RefCell::new(Vec::new()) };
    }

    struct Session {
        playing: bool,
    }

    impl MediaSession for Session {
        fn command(&mut self, command: MediaCommand) {
            self.playing = command == MediaCommand::Play;
            OUTPUT.with_borrow_mut(|values| values.push(Output::Command(command)));
        }

        fn set_volume(&mut self, _: f64) {}

        fn configure(&mut self, options: &MediaOptions) {
            OUTPUT.with_borrow_mut(|values| values.push(Output::Configure(options.loops)));
        }

        fn set_sound_spatial(&mut self, gains: Option<[f32; 2]>) {
            OUTPUT.with_borrow_mut(|values| values.push(Output::Spatial(gains)));
        }

        fn sample(&mut self, _: Instant) -> MediaState {
            MediaState {
                ready: true,
                playing: self.playing,
                loops_remaining: i64::from(self.playing),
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

    fn update(queue: &mut MediaQueue, component: &impl Component) {
        let scene = component.render_shared();
        assert!(scene.find("emitter-audio").is_none());
        let frame = layout(&scene, Size::new(480.0, 310.0), &mut Text);
        let effects = WindowEffects::collect(&scene, &frame);
        assert_eq!(effects.media().count(), 1);
        queue.sync(effects.media());
        queue.advance(Instant::now());
    }

    xrack_runtime::register_sound_backend(|path, volume| {
        assert!(
            path.ends_with("examples/sound_effect/click.wav"),
            "{path:?}"
        );
        assert_eq!(volume, 0.65);
        OUTPUT.with_borrow_mut(|values| values.push(Output::Open));
        Ok(Box::new(Session { playing: false }))
    });

    let mut aot = sound_ui::SpatialSoundDemo::new();
    let mut queue = MediaQueue::default();
    update(&mut queue, &aot);
    aot.invoke_start();
    update(&mut queue, &aot);
    aot.set_emitter_x(2.0);
    update(&mut queue, &aot);
    aot.set_attenuation("logarithmic".into());
    update(&mut queue, &aot);
    aot.set_listener_reversed(true);
    update(&mut queue, &aot);
    aot.set_spatial_enabled(false);
    update(&mut queue, &aot);
    assert!(aot.get_sound_playing());
    assert_eq!(aot.get_loops_remaining(), 1);
    aot.invoke_stop_sound();
    update(&mut queue, &aot);
    let aot_output = OUTPUT.take();
    let expected = [
        Output::Open,
        Output::Configure(2),
        Output::Spatial(Some([0.875, 0.0])),
        Output::Command(MediaCommand::Play),
        Output::Spatial(Some([0.0, 0.875])),
        Output::Spatial(Some([0.0, 0.4375])),
        Output::Spatial(Some([0.4375, 0.0])),
        Output::Spatial(None),
        Output::Command(MediaCommand::Stop),
    ];
    assert_eq!(aot_output.len(), expected.len(), "{aot_output:?}");
    for (actual, expected) in aot_output.iter().zip(&expected) {
        match (actual, expected) {
            (Output::Spatial(Some(actual)), Output::Spatial(Some(expected))) => {
                for (actual, expected) in actual.iter().zip(expected) {
                    assert!((actual - expected).abs() < 1e-6, "{actual} vs {expected}");
                }
            }
            _ => assert_eq!(actual, expected),
        }
    }

    let source = std::fs::read_to_string(SOURCE).unwrap();
    let preview = xrack_compiler::prepare_preview(&source, SOURCE, Default::default()).unwrap();
    let (program, _) =
        xrack_interpreter::Program::from_module_with_file_resources(&preview.module, SOURCE, None)
            .unwrap();
    let interpreted = program.create("SpatialSoundDemo").unwrap();
    let mut queue = MediaQueue::default();
    update(&mut queue, &interpreted);
    interpreted.invoke("start", &[]).unwrap();
    update(&mut queue, &interpreted);
    interpreted.set("emitter-x", Value::Float(2.0)).unwrap();
    update(&mut queue, &interpreted);
    interpreted
        .set("attenuation", Value::String("logarithmic".into()))
        .unwrap();
    update(&mut queue, &interpreted);
    interpreted
        .set("listener-reversed", Value::Bool(true))
        .unwrap();
    update(&mut queue, &interpreted);
    interpreted
        .set("spatial-enabled", Value::Bool(false))
        .unwrap();
    update(&mut queue, &interpreted);
    assert_eq!(interpreted.get("sound-playing").unwrap(), Value::Bool(true));
    assert_eq!(interpreted.get("loops-remaining").unwrap(), Value::Int(1));
    interpreted.invoke("stop-sound", &[]).unwrap();
    update(&mut queue, &interpreted);
    assert_eq!(OUTPUT.take(), aot_output);
}
