use std::time::{Duration, Instant};

use twin_run_ui::TwinRun;
use xrack_interpreter::{Instance, Program};
use xrack_layout::Point;
use xrack_renderer_wgpu::{
    RenderDevice, Renderer,
    preview::{PointerContact, PreviewScene},
};
use xrack_runtime::{PointerButton, PointerEvent, Value};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Race {
    app: TwinRun,
    live: Instance,
    views: [(PreviewScene, Renderer); 2],
    now: Instant,
}

impl Race {
    fn mount(
        program: &Program,
        device: &RenderDevice,
        save: Option<&[String]>,
    ) -> TestResult<Self> {
        let mut app = TwinRun::new();
        let live = program.create("TwinRun")?;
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
                assert_eq!((tick, rate), (self.app.get_ticks(), 60));
            }
        }
        let pixels = aot.draw_prepared(ra)?.to_vec();
        let dynamic = preview.draw_prepared(rb)?;
        assert!(
            pixels == dynamic,
            "different pixels at tick {}",
            self.app.get_ticks()
        );
        // The authored root advances every lap, but the skin must stay
        // attached to the collision-resolved capsule, including after load.
        let root = self.app.get_visual_root();
        let boot = self.app.get_boot();
        assert!(root.valid() && boot.valid());
        assert!((root.origin.x - self.app.get_depth_x()).abs() < 1e-5);
        assert!((root.origin.x - boot.origin.x).abs() < 0.65);
        for (name, value) in [
            ("visual-root", Value::MeshNode3D(root)),
            ("boot", Value::MeshNode3D(boot)),
            ("pose", Value::String(self.app.get_pose())),
            ("waving", Value::Bool(self.app.get_waving())),
            ("wave-phase", Value::Float(self.app.get_wave_phase())),
            ("wave-weight", Value::Float(self.app.get_wave_weight())),
            ("beacons", Value::Int(self.app.get_beacons())),
            ("cues", Value::Int(self.app.get_cues())),
            ("flat-hand", Value::Point2D(self.app.get_flat_hand())),
            ("flat-foot", Value::Point2D(self.app.get_flat_foot())),
            ("elbow", Value::MeshNode3D(self.app.get_elbow())),
            ("pose-blend", Value::Float(self.app.get_pose_blend())),
            ("stride-phase", Value::Float(self.app.get_stride_phase())),
            ("stride-mix", Value::Float(self.app.get_stride_mix())),
            ("pose-layers", Value::Int(self.app.get_pose_layers())),
            ("follow", Value::Bool(self.app.get_follow())),
            ("ticks", Value::Int(self.app.get_ticks())),
            ("flat-x", Value::Float(self.app.get_flat_x())),
            ("depth-x", Value::Float(self.app.get_depth_x())),
            ("flat-height", Value::Float(self.app.get_flat_height())),
            ("depth-height", Value::Float(self.app.get_depth_height())),
            ("flat-steps", Value::Int(self.app.get_flat_steps())),
            ("depth-steps", Value::Int(self.app.get_depth_steps())),
            ("flat-landings", Value::Int(self.app.get_flat_landings())),
            ("depth-landings", Value::Int(self.app.get_depth_landings())),
            ("flat-jumps", Value::Int(self.app.get_flat_jumps())),
            ("depth-jumps", Value::Int(self.app.get_depth_jumps())),
            ("complete", Value::Bool(self.app.get_complete())),
            ("blocked", Value::Bool(self.app.get_blocked())),
        ] {
            assert_eq!(self.live.get(name)?, value, "{name}");
        }
        assert!(self.app.get_ready());
        assert_eq!(self.live.take_error(), None);
        Ok(pixels)
    }

    // Focus is owned by the window. Toggle sprint twice on both windows
    // between fixed steps to give them identical pointer and keyboard focus.
    fn focus_toolbar(&mut self) {
        let before = self.app.get_sprint();
        self.tap(395., 510., false);
        self.tap(395., 510., false);
        assert_eq!(before, self.app.get_sprint());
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
            self.now += Duration::from_millis(17);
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
fn two_independent_runners_resume_the_same_jump_in_both_backends() -> TestResult {
    let path = "examples/beacon-relay/twin-run.xr";
    let source =
        xrack_compiler::prepare_preview(include_str!("twin-run.xr"), path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&source.module, path, None)?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut race = Race::mount(&program, &device, None)?;
    race.focus_toolbar();
    let start = race.capture()?;
    let initial_boot = race.app.get_boot().origin.y;
    race.tap(540., 510., true);
    assert!(race.app.get_follow());
    race.tap(90., 510., false);
    race.advance(1)?;
    assert_eq!(race.app.get_pose_layers(), 2);
    assert!(race.capture()? != start);
    race.advance(71)?;
    assert!(race.app.get_blocked());
    let steps = (race.app.get_flat_steps(), race.app.get_depth_steps());
    assert!(steps.0 > 0 && steps.1 > 0);
    let frozen = race.app.get_stride_phase();
    race.advance(8)?;
    assert_eq!(frozen, race.app.get_stride_phase());
    assert_eq!(race.app.get_pose(), "Brace");
    assert_eq!(
        steps,
        (race.app.get_flat_steps(), race.app.get_depth_steps())
    );
    let blocked = race.capture()?;
    assert!(blocked != start);
    // Compare with the same jump without an action. Wave has keys on the
    // leg too, so losing the subtree mask would visibly move this boot.
    let mut plain = Race::mount(&program, &device, Some(&race.save()?))?;
    plain.tap(232., 510., true);
    plain.advance(14)?;
    plain.capture()?;
    race.tap(706., 510., true);
    race.tap(232., 510., true);
    race.focus_toolbar();
    race.advance(14)?;
    assert!(race.app.get_depth_height() > 0.7 && race.app.get_flat_height() > 0.7);
    let mid = race.capture()?;
    assert_eq!(race.app.get_pose(), "Rise");
    assert!(race.app.get_waving());
    assert_eq!(race.app.get_pose_layers(), 2);
    assert_eq!(race.app.get_cues(), 0);
    assert_eq!(race.app.get_flat_x(), plain.app.get_flat_x());
    assert_eq!(race.app.get_visual_root(), plain.app.get_visual_root());
    assert_eq!(race.app.get_flat_foot(), plain.app.get_flat_foot());
    assert_eq!(race.app.get_boot(), plain.app.get_boot());
    assert!(race.app.get_elbow().valid());
    assert_ne!(race.app.get_elbow(), plain.app.get_elbow());
    assert_ne!(race.app.get_flat_hand(), plain.app.get_flat_hand());
    assert_eq!(race.app.get_stride_phase(), frozen);
    let local_boot = race.app.get_boot().origin.y - race.app.get_visual_root().origin.y;
    assert!((local_boot - initial_boot).abs() > 0.04);
    assert!(mid != blocked);
    let checkpoint = race.save()?;
    let mut bad = checkpoint.clone();
    bad[3] = "24".into();
    assert!(!race.app.invoke_import_save(bad.clone()));
    assert_eq!(
        race.live.invoke("import-save", &[Value::StringList(bad)])?,
        Some(false.into())
    );
    assert_eq!(checkpoint, race.save()?);
    let mut restored = Race::mount(&program, &device, Some(&checkpoint))?;
    assert!(restored.app.get_follow());
    restored.focus_toolbar();
    assert!(mid == restored.capture()?, "cold restore at tick 94");
    for count in [3, 1, 8, 22, 44] {
        race.advance(count)?;
        restored.advance(count)?;
        assert!(race.capture()? == restored.capture()?);
        assert_eq!(race.save()?, restored.save()?);
        let lit = i64::from(race.app.get_ticks() >= 98);
        assert_eq!((race.app.get_cues(), race.app.get_beacons()), (lit, lit));
    }
    assert_eq!(
        (race.app.get_flat_landings(), race.app.get_depth_landings()),
        (1, 1)
    );
    assert!(race.app.get_blocked());
    race.tap(382., 510., false);
    race.tap(706., 510., true);
    race.tap(232., 510., true);
    for _ in 0..90 {
        if race.app.get_complete() {
            break;
        }
        race.advance(1)?;
    }
    assert!(race.app.get_complete());
    assert_eq!(race.app.get_pose(), "Run");
    assert_eq!((race.app.get_beacons(), race.app.get_cues()), (2, 2));
    race.capture()?;
    let clear = race.save()?;
    let before_reject = restored.save()?;
    let mut trailing = clear.clone();
    trailing.push("2".into());
    trailing[2] = (trailing.len() - 3).to_string();
    assert!(!restored.app.invoke_import_save(trailing.clone()));
    assert_eq!(
        restored
            .live
            .invoke("import-save", &[Value::StringList(trailing)])?,
        Some(false.into())
    );
    assert!(restored.app.get_blocked());
    assert_eq!(restored.save()?, before_reject);
    race.tap(891., 510., true);
    race.focus_toolbar();
    assert!(race.capture()? == start);
    Ok(())
}
