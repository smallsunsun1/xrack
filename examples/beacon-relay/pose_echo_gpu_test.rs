use std::time::{Duration, Instant};

use pose_echo_ui::PoseEcho;
use xrack_interpreter::{Instance, Program};
use xrack_layout::Point;
use xrack_renderer_wgpu::{
    RenderDevice, Renderer,
    preview::{PointerContact, PreviewScene},
};
use xrack_runtime::{PointerButton, PointerEvent, Value};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Echo {
    app: PoseEcho,
    live: Instance,
    views: [(PreviewScene, Renderer); 2],
    now: Instant,
}

impl Echo {
    fn mount(
        program: &Program,
        device: &RenderDevice,
        save: Option<&[String]>,
    ) -> TestResult<Self> {
        let mut app = PoseEcho::new();
        let live = program.create("PoseEcho")?;
        if let Some(tokens) = save {
            assert!(app.invoke_import_save(tokens.to_vec()));
            assert_eq!(
                live.invoke("import-save", &[Value::StringList(tokens.to_vec())])?,
                Some(true.into())
            );
        } else {
            app.invoke_reset();
            live.invoke("reset", &[])?;
        }
        let handle = app.as_weak().upgrade().ok_or("missing game")?;
        let mut views = [
            (
                PreviewScene::new(Box::new(app)),
                Renderer::with_device(device.clone())?,
            ),
            (
                PreviewScene::new(Box::new(live.clone())),
                Renderer::with_device(device.clone())?,
            ),
        ];
        let now = Instant::now();
        for (view, renderer) in &mut views {
            view.set_simulation_paused(true);
            view.advance_at(renderer, now);
        }
        Ok(Self {
            app: handle,
            live,
            views,
            now,
        })
    }

    fn capture(&mut self) -> TestResult<Vec<u8>> {
        let [(aot, ra), (preview, rb)] = &mut self.views;
        if self.app.get_running() {
            for scene in [&*aot, &*preview] {
                let (tick, rate, _) = scene.game_clocks().next().ok_or("missing clock")?;
                assert_eq!((tick, rate), (self.app.get_ticks(), 30));
            }
        }
        let pixels = aot.draw_prepared(ra)?.to_vec();
        let dynamic = preview.draw_prepared(rb)?;
        assert!(
            pixels == dynamic,
            "different pixels at tick {}",
            self.app.get_ticks()
        );
        for (name, value) in [
            ("ticks", Value::Int(self.app.get_ticks())),
            ("mode", Value::String(self.app.get_mode())),
            ("strength", Value::Int(self.app.get_strength())),
            ("mapped", Value::Int(self.app.get_mapped())),
            ("native-clips", Value::Int(self.app.get_native_clips())),
            (
                "source-elbow",
                Value::MeshNode3D(self.app.get_source_elbow()),
            ),
            (
                "target-elbow",
                Value::MeshNode3D(self.app.get_target_elbow()),
            ),
            ("source-foot", Value::MeshNode3D(self.app.get_source_foot())),
            ("target-foot", Value::MeshNode3D(self.app.get_target_foot())),
            ("target-hip", Value::MeshNode3D(self.app.get_target_hip())),
            ("target-knee", Value::MeshNode3D(self.app.get_target_knee())),
        ] {
            assert_eq!(self.live.get(name)?, value, "{name}");
        }
        self.check_rig();
        assert_eq!(self.live.take_error(), None);
        Ok(pixels)
    }

    fn check_rig(&self) {
        let ui = &self.app;
        assert!(ui.get_ready());
        assert_eq!((ui.get_mapped(), ui.get_native_clips()), (15, 0));
        let full = ui.get_mode() == "Explore" && ui.get_strength() == 100;
        for (from, to, a, b, src_len, dst_len) in [
            (
                ui.get_source_shoulder(),
                ui.get_source_elbow(),
                ui.get_target_shoulder(),
                ui.get_target_elbow(),
                0.128,
                0.192,
            ),
            (
                ui.get_source_knee(),
                ui.get_source_foot(),
                ui.get_target_knee(),
                ui.get_target_foot(),
                0.152,
                0.209,
            ),
        ] {
            assert!(from.valid() && to.valid() && a.valid() && b.valid());
            let src = [
                to.origin.x - from.origin.x,
                to.origin.y - from.origin.y,
                to.origin.z - from.origin.z,
            ];
            let dst = [
                b.origin.x - a.origin.x,
                b.origin.y - a.origin.y,
                b.origin.z - a.origin.z,
            ];
            assert!((src[0].hypot(src[1]).hypot(src[2]) - src_len).abs() < 1e-5);
            assert!((dst[0].hypot(dst[1]).hypot(dst[2]) - dst_len).abs() < 1e-5);
            if full {
                for (left, right) in src.into_iter().zip(dst) {
                    assert!(
                        (left / src_len - right / dst_len).abs() < 1e-5,
                        "bone directions at tick {}: {src:?} {dst:?}",
                        ui.get_ticks()
                    );
                }
            }
        }
        let pelvis = ui.get_target_hip().origin;
        // Walk/run root translation is stripped while bob transfers by ratio.
        assert!((pelvis.x - 1.39).abs() < 1e-5 && pelvis.z.abs() < 1e-5);
        if full && ui.get_motion() != 3 {
            let delta = ui.get_source_hip().origin.y - 0.01 - 0.404;
            assert!((pelvis.y - 0.01 - 0.565 - delta * 1.4).abs() < 1e-5);
        }
    }

    fn focus_toolbar(&mut self) {
        let before = self.app.get_strength();
        for _ in 0..3 {
            self.tap(863., 425., false);
        }
        assert_eq!(before, self.app.get_strength());
    }

    fn tap(&mut self, x: f32, y: f32, touch: bool) {
        let point = Point { x, y };
        let contact = PointerContact {
            id: 1,
            primary: true,
            event: PointerEvent {
                button: PointerButton::Primary,
                is_touch: touch,
                ..Default::default()
            },
        };
        for (view, renderer) in &mut self.views {
            view.press_contact(contact, point, false);
            view.finish_contact(contact, point, true, false);
            view.advance_at(renderer, self.now);
        }
    }

    fn advance(&mut self, steps: usize) -> TestResult {
        for _ in 0..steps {
            self.now += Duration::from_millis(34);
            for (view, renderer) in &mut self.views {
                view.step_simulation(view.next_game_step().ok_or("missing game tick")?);
                view.advance_at(renderer, self.now);
            }
        }
        Ok(())
    }

    fn save(&mut self) -> TestResult<Vec<String>> {
        let tokens = self.app.invoke_export_save();
        assert!(!tokens.is_empty());
        assert_eq!(
            self.live.invoke("export-save", &[])?,
            Some(Value::StringList(tokens.clone()))
        );
        Ok(tokens)
    }
}

#[test]
fn skinned_fox_playback_tracks_the_courier_across_different_bind_axes() -> TestResult {
    let path = "examples/beacon-relay/pose-echo.xr";
    let source =
        xrack_compiler::prepare_preview(include_str!("pose-echo.xr"), path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&source.module, path, None)?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut game = Echo::mount(&program, &device, None)?;
    let original = game.capture()?;
    let foot = game.app.get_target_foot().origin;
    game.tap(864., 425., false);
    let half = game.capture()?;
    let halfway = game.app.get_target_foot().origin;
    game.tap(864., 425., false);
    let off = game.capture()?;
    let rest = game.app.get_target_foot().origin;
    assert!(original != half && off != half);
    assert_ne!(foot, halfway);
    assert_ne!(halfway, rest);
    assert!((rest.y - 0.087).abs() < 1e-5);
    game.tap(864., 425., false);
    assert_eq!(game.app.get_target_foot().origin, foot);
    for x in [77., 214., 366., 498.] {
        game.tap(x, 496., true);
        for _ in 0..4 {
            game.advance(6)?;
            game.capture()?;
        }
    }
    game.tap(78., 496., true);
    game.advance(8)?;
    game.focus_toolbar();
    let before = game.capture()?;
    let saved = game.save()?;
    let mut restored = Echo::mount(&program, &device, Some(&saved))?;
    restored.focus_toolbar();
    assert!(before == restored.capture()?);
    for frames in [5, 11] {
        game.advance(frames)?;
        restored.advance(frames)?;
        assert!(game.capture()? == restored.capture()?);
        assert_eq!(game.save()?, restored.save()?);
    }
    game.tap(708., 496., true);
    game.advance(48)?;
    game.capture()?;
    assert_eq!(game.app.get_mode(), "Copy");
    game.tap(78., 496., true);
    game.advance(11)?;
    game.capture()?;
    let mid = game.save()?;
    let mut wrong = mid.clone();
    wrong[3] = "5".into();
    assert!(!game.app.invoke_import_save(wrong.clone()));
    assert_eq!(
        game.live
            .invoke("import-save", &[Value::StringList(wrong)])?,
        Some(false.into())
    );
    assert_eq!(game.save()?, mid);
    Ok(())
}
