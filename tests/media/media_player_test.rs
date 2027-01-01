#![cfg(test)]

use std::{path::Path, time::Instant};
use xrack_layout::{Interaction, Point, Size, TextMeasurer, layout};
use xrack_runtime::ItemKind;
use xrack_runtime::{
    Component, ComponentExt, MediaCommand, MediaOptions, MediaQueue, MediaSession, MediaState,
    Value,
};

struct Playback(MediaState);

impl MediaSession for Playback {
    fn command(&mut self, command: MediaCommand) {
        match command {
            MediaCommand::Play => {
                self.0.playing = true;
                self.0.status = xrack_runtime::MediaStatus::Playing;
            }
            MediaCommand::Pause => self.0.playing = false,
            MediaCommand::Stop => {
                self.0.playing = false;
                self.0.position = 0.0;
                self.0.status = xrack_runtime::MediaStatus::Stopped;
            }
            MediaCommand::Seek(seconds) => {
                self.0.position = seconds.clamp(self.0.seek_start, self.0.seek_end);
                self.0.at_live_edge = false;
            }
            MediaCommand::GoLive => {
                if self.0.live {
                    self.0.position = self.0.seek_end - 2.0;
                    self.0.playing = true;
                    self.0.at_live_edge = true;
                }
            }
        }
    }

    fn set_volume(&mut self, volume: f64) {
        self.0.error = format!("volume={volume}");
    }

    fn configure(&mut self, options: &MediaOptions) {
        self.0.bitrate = options.network_bandwidth as i64;
    }

    fn sample(&mut self, _: Instant) -> MediaState {
        self.0.clone()
    }
    fn active(&self) -> bool {
        self.0.playing
    }
}

fn open(path: &Path, autoplay: bool, _: f64) -> Result<Box<dyn MediaSession>, String> {
    if path == Path::new("http://example.invalid/live.m3u8") {
        return Ok(Box::new(Playback(MediaState {
            playing: autoplay,
            ready: true,
            seekable: true,
            live: true,
            position: 18.0,
            seek_start: 10.0,
            seek_end: 20.0,
            at_live_edge: true,
            ..Default::default()
        })));
    }
    assert!(
        path.ends_with("crates/xrack-media/tests/sync.mp4"),
        "{path:?}"
    );
    Ok(Box::new(Playback(MediaState {
        playing: autoplay,
        ready: true,
        seekable: true,
        duration: 3.0,
        seek_end: 3.0,
        ..Default::default()
    })))
}

fn tick(queue: &mut MediaQueue, component: &impl Component) {
    let scene = component.render_shared();
    let player = scene.find("player").unwrap();
    let registrations = player.window_registrations();
    queue.sync(
        registrations
            .as_deref()
            .and_then(|source| source.media.as_ref()),
    );
    queue.advance(Instant::now());
}

struct Text;
impl TextMeasurer for Text {
    fn measure(&mut self, text: &str, _: f32, width: f32) -> Size {
        Size::new((text.chars().count() as f32 * 7.0).min(width), 16.0)
    }
}

fn drag_progress(component: &mut impl Component) {
    let scene = component.render_shared();
    let frame = layout(&scene, Size::new(720.0, 480.0), &mut Text);
    let progress = scene.find("progress").unwrap();
    let bounds = frame.at_path(&[0, 1]).unwrap().bounds;
    let geometry = xrack_layout::SliderGeometry::for_node(bounds, progress);
    let mut input = Interaction::default();
    assert!(input.range_pointer_press(&scene, &frame, geometry.position(0.0)));
    assert!(input.slider_press(&scene, &frame).is_none());
    let Point { x, y } = geometry.position(0.6);
    input.pointer_move(&scene, &frame, Point { x, y });
    assert!(input.slider_drag(&scene, &frame).is_none());
    let release = input.slider_release(&scene, &frame).unwrap();
    assert!(component.adjust_range_at(&scene, &release.path, release.action));
}

#[test]
fn media_scene_and_commands_agree_in_aot_and_interpreter() {
    xrack_runtime::register_media_backend(open);
    let source = include_str!("../../examples/video/video.xr");
    let document = xrack_compiler::parse(source).unwrap();
    let module = xrack_compiler::lower(&document, "examples/video/video.xr").unwrap();
    let interpreted = xrack_interpreter::load_mlir(&module.to_mlir())
        .unwrap()
        .create("VideoDemo")
        .unwrap();
    let mut compiled = video_ui::VideoDemo::new();
    let mut aot_queue = MediaQueue::default();
    let mut interpreter_queue = MediaQueue::default();
    tick(&mut aot_queue, &compiled);
    tick(&mut interpreter_queue, &interpreted);
    assert!(compiled.get_ready());
    assert_eq!(interpreted.get("ready").unwrap(), Value::Bool(true));
    compiled.invoke_play();
    interpreted.invoke("play", &[]).unwrap();
    drag_progress(&mut compiled);
    let mut interpreted = interpreted;
    drag_progress(&mut interpreted);
    tick(&mut aot_queue, &compiled);
    tick(&mut interpreter_queue, &interpreted);
    assert!(compiled.get_playing());
    assert_eq!(interpreted.get("playing").unwrap(), Value::Bool(true));
    assert!(
        (compiled.get_position() - 1.8).abs() < 0.06,
        "{}",
        compiled.get_position()
    );
    assert_eq!(
        interpreted.get("position").unwrap(),
        Value::Float(compiled.get_position())
    );
    compiled.invoke_pause();
    interpreted.invoke("pause", &[]).unwrap();
    compiled.set_sound_level(0.35);
    interpreted.set("sound-level", Value::Float(0.35)).unwrap();
    tick(&mut aot_queue, &compiled);
    tick(&mut interpreter_queue, &interpreted);
    assert!(!compiled.get_playing());
    assert_eq!(interpreted.get("playing").unwrap(), Value::Bool(false));
    assert_eq!(compiled.get_error(), "volume=0.35");
    assert_eq!(
        interpreted.get("error").unwrap(),
        Value::String(compiled.get_error())
    );
    compiled.invoke_stop();
    interpreted.invoke("stop", &[]).unwrap();
    tick(&mut aot_queue, &compiled);
    tick(&mut interpreter_queue, &interpreted);
    assert_eq!(compiled.get_status(), "stopped");
    assert_eq!(
        interpreted.get("status").unwrap(),
        Value::String("stopped".into())
    );

    let live = "http://example.invalid/live.m3u8";
    compiled.set_video_source(live.into());
    interpreted
        .set("video-source", Value::String(live.into()))
        .unwrap();
    tick(&mut aot_queue, &compiled);
    tick(&mut interpreter_queue, &interpreted);
    assert!(compiled.get_is_live() && compiled.get_at_live_edge());
    assert_eq!(compiled.get_seek_start(), 10.0);
    assert_eq!(compiled.get_seek_end(), 20.0);
    assert_eq!(interpreted.get("is-live").unwrap(), Value::Bool(true));
    assert_eq!(interpreted.get("seek-start").unwrap(), Value::Float(10.0));
    assert_eq!(interpreted.get("seek-end").unwrap(), Value::Float(20.0));
    drag_progress(&mut compiled);
    drag_progress(&mut interpreted);
    tick(&mut aot_queue, &compiled);
    tick(&mut interpreter_queue, &interpreted);
    assert!((compiled.get_position() - 16.0).abs() < 0.06);
    assert!(!compiled.get_at_live_edge());
    assert_eq!(
        interpreted.get("position").unwrap(),
        Value::Float(compiled.get_position())
    );
    assert_eq!(interpreted.get("at-live-edge").unwrap(), Value::Bool(false));
    compiled.invoke_go_live();
    interpreted.invoke("go-live", &[]).unwrap();
    tick(&mut aot_queue, &compiled);
    tick(&mut interpreter_queue, &interpreted);
    assert!(compiled.get_playing() && compiled.get_at_live_edge());
    assert_eq!(compiled.get_position(), 18.0);
    assert_eq!(interpreted.get("position").unwrap(), Value::Float(18.0));
    assert_eq!(interpreted.get("at-live-edge").unwrap(), Value::Bool(true));

    compiled.set_network_controls(true);
    interpreted
        .set("network-controls", Value::Bool(true))
        .unwrap();
    for (id, bandwidth) in [
        ("weak-network-button", 180_000),
        ("restore-network-button", 0),
    ] {
        assert!(compiled.dispatch(id, "clicked"));
        assert!(interpreted.dispatch(id, "clicked"));
        tick(&mut aot_queue, &compiled);
        tick(&mut interpreter_queue, &interpreted);
        assert_eq!(compiled.get_bitrate(), bandwidth);
        assert_eq!(interpreted.get("bitrate").unwrap(), Value::Int(bandwidth));
        assert!(compiled.get_playing());
        assert_eq!(compiled.get_position(), 18.0);
    }
}

#[test]
fn standalone_mlir_resolves_media_sources_and_subtitles_without_locations() {
    use std::{fs, path::PathBuf};
    use xrack_runtime::MediaOptions;

    struct CaptureSource(PathBuf, MediaOptions);

    impl MediaSession for CaptureSource {
        fn command(&mut self, _: MediaCommand) {}
        fn set_volume(&mut self, _: f64) {}
        fn configure(&mut self, options: &MediaOptions) {
            self.1 = options.clone();
        }
        fn sample(&mut self, _: Instant) -> MediaState {
            MediaState {
                title: self.0.to_string_lossy().into_owned(),
                subtitle: self
                    .1
                    .subtitle_file
                    .as_ref()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                ..MediaState::default()
            }
        }
        fn active(&self) -> bool {
            false
        }
    }

    xrack_runtime::register_media_backend(|path, _, _| {
        Ok(Box::new(CaptureSource(
            path.to_owned(),
            MediaOptions::default(),
        )))
    });
    let source = r#"export component App inherits Window {
        in property <string> source: "assets/clip.mp4";
        out property <string> opened-source <- player.media-title;
        out property <string> opened-subtitle <- player.subtitle;
        player := MediaPlayer {
            source <- root.source;
            subtitle-file <- "assets/captions.vtt";
        }
    }"#;
    let directory = std::env::var_os("TEST_TMPDIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join(format!("xrack-media-locations-{}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    let file = directory.join("view.mlir");
    let declaration = directory.join("original/view.xr");
    let document = xrack_compiler::parse(source).unwrap();
    let module = xrack_compiler::lower(&document, declaration.to_str().unwrap()).unwrap();
    let with_locations = module.to_mlir();
    let without_locations = with_locations
        .lines()
        .filter(|line| !line.starts_with("#loc"))
        .map(|line| line.split_once(" loc(").map_or(line, |(op, _)| op))
        .collect::<Vec<_>>()
        .join("\n");
    assert_ne!(with_locations, without_locations);
    for (text, entry) in [(&with_locations, &declaration), (&without_locations, &file)] {
        fs::write(&file, text).unwrap();
        let module = xrack_compiler::mlir::process(text).unwrap();
        let rust = xrack_compiler::generate_rust(&module, file.to_str().unwrap(), None)
            .unwrap()
            .to_string();
        let expected = format!("{:?}", entry.to_str().unwrap());
        let population = rust.split(". populate").nth(1).unwrap_or_default();
        let arguments = population.split(')').next().unwrap_or_default();
        assert!(
            arguments.contains(&expected),
            "expected {expected} in MediaSlot::populate{arguments}"
        );

        let ui = xrack_interpreter::load_mlir_file(&file)
            .unwrap()
            .create("App")
            .unwrap();
        let mut queue = MediaQueue::default();
        let assert_opened = |property, path: &Path| {
            assert_eq!(
                ui.get(property).unwrap(),
                Value::String(path.to_string_lossy().into_owned())
            );
        };
        let base = entry.parent().unwrap();
        tick(&mut queue, &ui);
        assert_opened("opened-source", &base.join("assets/clip.mp4"));
        assert_opened("opened-subtitle", &base.join("assets/captions.vtt"));

        let absolute = directory.join("absolute.mp4");
        for uri in [
            "https://example.invalid/clip.mp4",
            absolute.to_str().unwrap(),
        ] {
            ui.set("source", uri.to_owned().into()).unwrap();
            tick(&mut queue, &ui);
            assert_opened("opened-source", Path::new(uri));
            assert_opened("opened-subtitle", &base.join("assets/captions.vtt"));
        }
        assert_eq!(ui.take_error(), None);
    }

    let original = directory.join("before");
    let library = original.join("src/players/player.xr");
    let assets = library.parent().unwrap().join("assets");
    fs::create_dir_all(&assets).unwrap();
    fs::create_dir_all(original.join("build")).unwrap();
    fs::write(
        &library,
        source.replace("component App", "component Player")
            + r#"export component Clip inherits MediaPlayer { source <- "assets/clip.mp4"; }"#,
    )
    .unwrap();
    for asset in ["clip.mp4", "captions.vtt"] {
        fs::write(assets.join(asset), []).unwrap();
    }
    let app = r#"
        import { Player, Clip } from "players/player.xr";
        export component App inherits Player {}
        export component InheritedClip inherits Clip {}
    "#;
    let filename = original.join("src/app.xr");
    let filename = filename.to_str().unwrap();
    let document = xrack_compiler::parse_document(app, filename, None).unwrap();
    let exports = [
        ("build/app.mlir", "../src/players/player.xr"),
        ("src/app.mlir", "players/player.xr"),
    ];
    for (file, _) in exports {
        let path = original.join(file);
        let text = xrack_compiler::export_mlir_to(&document, filename, None, &path).unwrap();
        assert!(text.contains("player.xr"));
        fs::write(path, text).unwrap();
    }
    let moved = directory.join("after");
    fs::rename(&original, &moved).unwrap();
    for (file, declaration) in exports {
        let file = moved.join(file);
        let text = fs::read_to_string(&file).unwrap();
        let module = xrack_compiler::mlir::process(&text).unwrap();
        for (component, id) in [("App", "player"), ("InheritedClip", "root")] {
            let root = module
                .operations()
                .find(|op| op.attribute("sym_name") == Some(component))
                .and_then(|op| op.children().find(|child| child.name() == "xr.element"))
                .unwrap();
            let player = std::iter::once(root)
                .chain(root.children())
                .find(|op| op.attribute("id") == Some(id))
                .unwrap();
            assert_eq!(player.item_kind(), Some(ItemKind::MediaPlayer));
            assert_eq!(
                player.exported_runtime_asset_source_file(),
                Some(declaration)
            );
            assert!(Path::new(player.source_file().unwrap()).ends_with("src/players/player.xr"));
        }
        let rust = xrack_compiler::generate_rust(&module, file.to_str().unwrap(), None)
            .unwrap()
            .to_string();
        let expected_file = std::path::absolute(file.parent().unwrap().join(declaration)).unwrap();
        assert!(rust.contains(&format!("{:?}", expected_file.to_str().unwrap())));
        let ui = xrack_interpreter::load_mlir_file(&file)
            .unwrap()
            .create("App")
            .unwrap();
        let mut queue = MediaQueue::default();
        tick(&mut queue, &ui);
        for (property, asset) in [
            ("opened-source", "clip.mp4"),
            ("opened-subtitle", "captions.vtt"),
        ] {
            let Value::String(path) = ui.get(property).unwrap() else {
                panic!("expected the path for {property}");
            };
            let expected = moved.join("src/players/assets").join(asset);
            assert_eq!(
                fs::canonicalize(&path)
                    .unwrap_or_else(|error| panic!("cannot resolve {path:?} ({error})")),
                fs::canonicalize(expected).unwrap()
            );
        }
        assert_eq!(ui.take_error(), None);
    }
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn state_metrics_are_read_only() {
    let document =
        xrack_compiler::parse("component App inherits Window { MediaPlayer { duration <- 2; } }")
            .unwrap();
    let failure = xrack_compiler::lower(&document, "invalid-video.xr").unwrap_err();
    assert!(failure.to_string().contains("read-only"));
}

#[test]
fn repeated_media_requires_a_component_for_both_source_and_text_mlir() {
    let source = r#"
        export component App inherits Window {
            for index in 2: VerticalLayout { Rectangle {} }
        }
    "#;
    let file = "repeated-media.xr";
    let expected = "MediaPlayer in a repetition requires a component delegate";
    let repeated = source.replace("Rectangle", "MediaPlayer");
    let document = xrack_compiler::parse(&repeated).unwrap();
    let error = xrack_compiler::lower(&document, file).unwrap_err();
    assert!(error.to_string().contains(expected), "{error}");

    let document = xrack_compiler::parse(source).unwrap();
    let raw = xrack_compiler::mlir::lower(&document, file).unwrap();
    let malformed = raw.replace(
        "kind = #xr.item_kind<Rectangle>",
        "kind = #xr.item_kind<MediaPlayer>",
    );
    assert_ne!(raw, malformed);
    let error = xrack_compiler::mlir::Module::parse(&malformed).unwrap_err();
    assert!(error.contains(expected), "{error}");
    assert_eq!(
        xrack_interpreter::load_mlir(&malformed).err(),
        Some(xrack_interpreter::Error::Invalid(error))
    );

    let delegated = r#"
        component Clip inherits MediaPlayer {}
        export component App inherits Window {
            ListView {
                row-height <- 30px;
                for index in 2: Clip {}
            }
        }
    "#;
    let document = xrack_compiler::parse(delegated).unwrap();
    let module = xrack_compiler::lower(&document, file).unwrap();
    assert!(xrack_compiler::codegen::generate(&module).is_ok());
    let program = xrack_interpreter::load_mlir(&module.to_mlir()).unwrap();
    let app = program.create("App").unwrap();
    let rows = app.list_rows(&[0], 0..2);
    assert_eq!(rows.len(), 2);
    let first = rows[0].window_registrations().unwrap();
    let second = rows[1].window_registrations().unwrap();
    let first = first.media.as_ref().unwrap();
    let second = second.media.as_ref().unwrap();
    assert_ne!(first, second);
}

#[cfg(feature = "media_backend")]
#[test]
fn generated_and_interpreted_live_example_rewind_real_hls() {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        thread,
        time::Duration,
    };

    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let shutdown = stop.clone();
    let server = thread::spawn(move || {
        let playlist = include_str!("../../crates/xrack-media/tests/hls/vod.m3u8")
            .replace("#EXT-X-PLAYLIST-TYPE:VOD", "#EXT-X-PLAYLIST-TYPE:EVENT")
            .replace("#EXT-X-ENDLIST\n", "");
        while !shutdown.load(Ordering::Relaxed) {
            let Ok((mut connection, _)) = listener.accept() else {
                thread::sleep(Duration::from_millis(2));
                continue;
            };
            // Winsock inherits the listener's nonblocking mode on accept.
            connection.set_nonblocking(false).unwrap();
            connection
                .set_read_timeout(Some(Duration::from_secs(1)))
                .unwrap();
            // Drain the request headers before closing the socket.
            let mut headers = BufReader::new(&connection).lines();
            let Some(Ok(request)) = headers.next() else {
                continue;
            };
            if !matches!(
                headers.find(|line| line.as_ref().map_or(true, String::is_empty)),
                Some(Ok(_))
            ) {
                continue;
            }
            let (mime, body): (&str, &[u8]) = match request.split_whitespace().nth(1) {
                Some("/test.m3u8") => ("application/vnd.apple.mpegurl", playlist.as_bytes()),
                Some("/segment0.ts") => (
                    "video/mp2t",
                    include_bytes!("../../crates/xrack-media/tests/hls/segment0.ts"),
                ),
                Some("/segment1.ts") => (
                    "video/mp2t",
                    include_bytes!("../../crates/xrack-media/tests/hls/segment1.ts"),
                ),
                Some("/segment2.ts") => (
                    "video/mp2t",
                    include_bytes!("../../crates/xrack-media/tests/hls/segment2.ts"),
                ),
                _ => {
                    let _ = connection.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    continue;
                }
            };
            let _ = write!(
                connection,
                "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .and_then(|_| connection.write_all(body));
        }
    });

    fn wait(queue: &mut MediaQueue, component: &impl Component, test: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            tick(queue, component);
            if test() {
                return;
            }
            assert!(Instant::now() < deadline, "media predicate timed out");
            thread::sleep(Duration::from_millis(10));
        }
    }

    let result = std::panic::catch_unwind(|| {
        xrack_media::install();
        let filename = "examples/video/live.xr";
        let source = std::fs::read_to_string(filename).unwrap();
        let preview =
            xrack_compiler::prepare_preview(&source, filename, Default::default()).unwrap();
        let mut interpreted = xrack_interpreter::load_mlir(&preview.module.to_mlir())
            .unwrap()
            .create("LocalLiveDemo")
            .unwrap();
        let mut compiled = live_ui::LocalLiveDemo::new();
        for (name, compiled_default) in [
            ("start-playing", compiled.get_start_playing()),
            ("muted", compiled.get_muted()),
            ("network-controls", compiled.get_network_controls()),
        ] {
            assert!(compiled_default, "{name}");
            assert_eq!(interpreted.get(name), Ok(compiled_default.into()), "{name}");
        }
        // Hold both players at their first frame for a deterministic seek and return to live.
        compiled.set_start_playing(false);
        interpreted.set("start-playing", false.into()).unwrap();
        let url = format!("http://{address}/test.m3u8");
        compiled.set_video_source(url.clone());
        interpreted.set("video-source", Value::String(url)).unwrap();
        let mut aot_queue = MediaQueue::default();
        let mut interpreter_queue = MediaQueue::default();

        wait(&mut aot_queue, &compiled, || compiled.get_ready());
        wait(&mut interpreter_queue, &interpreted, || {
            interpreted.get("ready").unwrap() == Value::Bool(true)
        });
        assert!(compiled.get_is_live() && compiled.get_seekable());
        assert!((compiled.get_seek_end() - compiled.get_seek_start() - 3.0).abs() < 0.1);
        assert_eq!(interpreted.get("is-live").unwrap(), Value::Bool(true));
        drag_progress(&mut compiled);
        drag_progress(&mut interpreted);
        wait(&mut aot_queue, &compiled, || {
            compiled.get_ready() && compiled.get_position() > 1.65
        });
        wait(&mut interpreter_queue, &interpreted, || {
            interpreted.get("ready").unwrap() == Value::Bool(true)
                && matches!(interpreted.get("position").unwrap(), Value::Float(position) if position > 1.65)
        });
        assert!((compiled.get_position() - 1.8).abs() < 0.1);
        assert!(
            compiled
                .render_shared()
                .find("player")
                .unwrap()
                .media_view()
                .frame
                .is_some()
        );
        assert!(
            interpreted
                .render_shared()
                .find("player")
                .unwrap()
                .media_view()
                .frame
                .is_some()
        );

        compiled.invoke_go_live();
        interpreted.invoke("go-live", &[]).unwrap();
        wait(&mut aot_queue, &compiled, || {
            compiled.get_playing() && compiled.get_at_live_edge() && compiled.get_position() < 0.6
        });
        wait(&mut interpreter_queue, &interpreted, || {
            interpreted.get("at-live-edge").unwrap() == Value::Bool(true)
                && interpreted.get("playing").unwrap() == Value::Bool(true)
                && matches!(interpreted.get("position").unwrap(), Value::Float(position) if position < 0.6)
        });
    });
    stop.store(true, Ordering::Relaxed);
    server.join().unwrap();
    if let Err(error) = result {
        std::panic::resume_unwind(error);
    }
}

#[cfg(feature = "media_backend")]
#[test]
fn sound_effect_preloads_and_plays_from_button_and_shortcut_in_both_backends() {
    use std::{thread, time::Duration};
    use xrack_layout::{ShortcutOutcome, WindowEffects};

    fn exercise<C: Component>(
        ui: &mut C,
        state: impl Fn(&C) -> (bool, bool, String, i64),
        set_source: impl Fn(&mut C, &str),
        set_loop_count: impl Fn(&mut C, i64),
    ) {
        let mut queue = MediaQueue::default();
        let mut input = Interaction::default();
        let size = Size::new(400.0, 310.0);
        let wait = |queue: &mut MediaQueue, ui: &C, expected_playing, expected_error| {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let scene = ui.render_shared();
                let laid_out = layout(&scene, size, &mut Text);
                assert!(
                    scene.find("confirmation").is_none(),
                    "sound occupies a scene slot"
                );
                let effects = WindowEffects::collect(&scene, &laid_out);
                assert_eq!(effects.media().count(), 1);
                queue.sync(effects.media());
                let now = Instant::now();
                queue.advance(now);
                let (ready, playing, error, remaining) = state(ui);
                if expected_error {
                    if !error.is_empty() {
                        assert!(error.contains("requires a local WAV file"), "{error}");
                        assert!(!ready && !playing);
                        assert_eq!(remaining, 0);
                        return 0;
                    }
                } else if ready && playing == expected_playing {
                    assert_eq!(playing, remaining != 0);
                    return remaining;
                } else {
                    assert!(error.is_empty(), "{error}");
                }
                assert!(now < deadline, "timed out waiting for SoundEffect");
                thread::sleep(Duration::from_millis(5));
            }
        };
        let shortcut = |input: &mut Interaction, ui: &mut C, key: &str| {
            let scene = ui.render_shared();
            let laid_out = layout(&scene, size, &mut Text);
            let ShortcutOutcome::Activate(event) = input.shortcut_press(
                &scene,
                &laid_out,
                key.parse().unwrap(),
                false,
                Instant::now(),
            ) else {
                panic!("{key} shortcut was not routed");
            };
            assert!(ui.control_at(&scene, &event.path, event.action));
        };

        // Stop cancels a play queued before the host publishes its first sample.
        let scene = ui.render_shared();
        let laid_out = layout(&scene, size, &mut Text);
        queue.sync(WindowEffects::collect(&scene, &laid_out).media());
        assert_eq!(state(ui), (false, false, String::new(), 0));
        assert!(ui.dispatch("confirm", "clicked"));
        assert!(ui.dispatch("cancel", "clicked"));
        assert_eq!(wait(&mut queue, ui, false, false), 0);

        let scene = ui.render_shared();
        let laid_out = layout(&scene, size, &mut Text);
        let layout_index = scene
            .children
            .iter()
            .position(|node| node.kind == ItemKind::VerticalLayout)
            .unwrap();
        let bounds = laid_out.at_path(&[layout_index, 0]).unwrap().bounds;
        input.pointer_move(
            &scene,
            &laid_out,
            Point {
                x: bounds.x + bounds.width / 2.0,
                y: bounds.y + bounds.height / 2.0,
            },
        );
        input.pointer_press_in_scene(&scene, &laid_out);
        let click = input.pointer_release_target().unwrap();
        assert_eq!(
            scene.at_path(&click.path).unwrap().element_id(),
            Some("confirm")
        );
        assert!(ui.dispatch_at(&scene, &click.path, "clicked"));
        wait(&mut queue, ui, true, false);
        wait(&mut queue, ui, false, false);

        set_loop_count(ui, -1);
        shortcut(&mut input, ui, "F2");
        assert_eq!(wait(&mut queue, ui, true, false), -1);
        set_loop_count(ui, 3);
        assert_eq!(wait(&mut queue, ui, true, false), 3);
        shortcut(&mut input, ui, "F3");
        assert_eq!(wait(&mut queue, ui, false, false), 0);

        // Exercise the same queued Play, Stop and source replacement on
        // a streamed clip. Its WAV exceeds both original import limits.
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("长音效 120秒.wav");
        let bytes = 120u32 * 48_000 * 4;
        let mut wave = Vec::from(*b"RIFF");
        wave.extend((bytes + 36).to_le_bytes());
        wave.extend(*b"WAVEfmt ");
        wave.extend(16u32.to_le_bytes());
        wave.extend(1u16.to_le_bytes());
        wave.extend(2u16.to_le_bytes());
        wave.extend(48_000u32.to_le_bytes());
        wave.extend(192_000u32.to_le_bytes());
        wave.extend(4u16.to_le_bytes());
        wave.extend(16u16.to_le_bytes());
        wave.extend(*b"data");
        wave.extend(bytes.to_le_bytes());
        std::fs::write(&file, wave).unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .open(&file)
            .unwrap()
            .set_len(44 + u64::from(bytes))
            .unwrap();
        set_source(ui, file.to_str().unwrap());
        set_loop_count(ui, 2);
        assert!(ui.dispatch("confirm", "clicked"));
        assert_eq!(wait(&mut queue, ui, true, false), 2);
        shortcut(&mut input, ui, "F3");
        assert_eq!(wait(&mut queue, ui, false, false), 0);
        shortcut(&mut input, ui, "F2");
        assert_eq!(wait(&mut queue, ui, true, false), 2);
        set_source(ui, "sound_effect.xr");
        wait(&mut queue, ui, false, true);
        wait(&mut queue, ui, false, true);
        set_loop_count(ui, 1);
        set_source(ui, "click.wav");
        assert!(ui.dispatch("confirm", "clicked"));
        wait(&mut queue, ui, true, false);
        wait(&mut queue, ui, false, false);

        queue.sync([]);
        assert_eq!(state(ui), (false, false, String::new(), 0));
    }

    xrack_media::install();
    let mut compiled = sound_ui::SoundDemo::new();
    exercise(
        &mut compiled,
        |ui| {
            (
                ui.get_sound_ready(),
                ui.get_sound_playing(),
                ui.get_sound_error(),
                ui.get_loops_remaining(),
            )
        },
        |ui, path| ui.set_sound_source(path.into()),
        |ui, count| ui.set_loop_count(count),
    );

    let source = include_str!("../../examples/sound_effect/sound_effect.xr");
    let document = xrack_compiler::parse(source).unwrap();
    let module = xrack_compiler::lower(&document, "examples/sound_effect/sound_effect.xr").unwrap();
    let program = xrack_interpreter::load_mlir(&module.to_mlir()).unwrap();
    let mut interpreted = program.create("SoundDemo").unwrap();
    exercise(
        &mut interpreted,
        |ui| {
            let Value::String(error) = ui.get("sound-error").unwrap() else {
                panic!("sound-error was not a string");
            };
            let Value::Int(remaining) = ui.get("loops-remaining").unwrap() else {
                panic!("loops-remaining was not an int");
            };
            (
                ui.get("sound-ready") == Ok(Value::Bool(true)),
                ui.get("sound-playing") == Ok(Value::Bool(true)),
                error,
                remaining,
            )
        },
        |ui, path| ui.set("sound-source", Value::String(path.into())).unwrap(),
        |ui, count| ui.set("loop-count", Value::Int(count)).unwrap(),
    );
}

#[cfg(feature = "media_backend")]
#[test]
fn native_seek_and_immediate_resume_agree_in_generated_and_interpreted_video() {
    use std::{thread, time::Duration};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("视频 预览.mp4");
    std::fs::write(
        &file,
        include_bytes!("../../crates/xrack-media/tests/sync.mp4"),
    )
    .unwrap();
    let source = file.to_str().unwrap();
    xrack_media::install();
    let mut compiled = video_ui::VideoDemo::new();
    let document = xrack_compiler::parse(include_str!("../../examples/video/video.xr")).unwrap();
    let module = xrack_compiler::lower(&document, "examples/video/video.xr").unwrap();
    let interpreted = xrack_interpreter::load_mlir(&module.to_mlir())
        .unwrap()
        .create("VideoDemo")
        .unwrap();
    compiled.set_video_source(source.into());
    interpreted
        .set("video-source", Value::String(source.into()))
        .unwrap();
    let mut left = MediaQueue::default();
    let mut right = MediaQueue::default();
    for step in 0..4 {
        match step {
            0 => (),
            1 => {
                for time in [2.2, 0.4, 1.3] {
                    compiled.invoke_seek(time);
                    interpreted.invoke("seek", &[Value::Float(time)]).unwrap();
                }
            }
            2 => {
                compiled.invoke_play();
                interpreted.invoke("play", &[]).unwrap();
            }
            _ => {
                compiled.invoke_pause();
                compiled.invoke_play();
                interpreted.invoke("pause", &[]).unwrap();
                interpreted.invoke("play", &[]).unwrap();
            }
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            tick(&mut left, &compiled);
            tick(&mut right, &interpreted);
            assert_eq!(compiled.get_error(), "");
            assert_eq!(interpreted.get("error"), Ok(Value::String(String::new())));
            let Value::Float(position) = interpreted.get("position").unwrap() else {
                panic!("invalid playback position")
            };
            let ready = compiled.get_ready() && interpreted.get("ready") == Ok(Value::Bool(true));
            let playing = step >= 2;
            let agrees = compiled.get_playing() == playing
                && interpreted.get("playing") == Ok(Value::Bool(playing));
            let expected = |at: f64| match step {
                0 => at == 0.,
                1 => (at - 1.3).abs() < 0.001,
                2 => at > 1.32,
                _ => at > 1.42,
            };
            if ready && agrees && expected(compiled.get_position()) && expected(position) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "video step {step} failed, AOT {} interpreter {position}",
                compiled.get_position()
            );
            thread::sleep(Duration::from_millis(4));
        }
    }
    left.sync([]);
    right.sync([]);
}
