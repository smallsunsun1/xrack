use std::time::{Duration, Instant};

use step_deck_ui::StepDeck;
use xrack_interpreter::{Instance, Program};
use xrack_layout::Point;
use xrack_renderer_wgpu::{
    RenderDevice, Renderer,
    preview::{PointerContact, PreviewScene},
};
use xrack_runtime::{PointerButton, PointerEvent, Value};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Deck {
    app: StepDeck,
    live: Instance,
    views: [(PreviewScene, Renderer); 2],
    now: Instant,
}

impl Deck {
    fn mount(
        program: &Program,
        device: &RenderDevice,
        save: Option<&[String]>,
    ) -> TestResult<Self> {
        let mut app = StepDeck::new();
        let live = program.create("StepDeck")?;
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
        if self.app.get_moving() {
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
        for (name, value) in [
            ("ticks", Value::Int(self.app.get_ticks())),
            ("level", Value::Int(self.app.get_level())),
            ("guides", Value::Bool(self.app.get_guides())),
            ("assisted", Value::Bool(self.app.get_assisted())),
            ("locked", Value::Bool(self.app.get_locked())),
            ("solved", Value::Bool(self.app.get_solved())),
            ("error-2d", Value::Float(self.app.get_error_2d())),
            ("error-3d", Value::Float(self.app.get_error_3d())),
            ("boot-a", Value::MeshNode3D(self.app.get_boot_a())),
            ("boot-b", Value::MeshNode3D(self.app.get_boot_b())),
            ("ankle-a", Value::Transform2D(self.app.get_ankle_a())),
            ("ankle-b", Value::Transform2D(self.app.get_ankle_b())),
        ] {
            assert_eq!(self.live.get(name)?, value, "{name}");
        }
        self.check_contacts();
        assert_eq!(self.live.take_error(), None);
        Ok(pixels)
    }

    fn check_contacts(&self) {
        let app = &self.app;
        assert_eq!(app.get_locked(), !app.get_airborne());
        assert_eq!(app.get_solved(), app.get_locked() && app.get_assisted());
        if !app.get_solved() {
            return;
        }
        for (actual, target) in [
            (app.get_foot_a(), app.get_planar_target_a()),
            (app.get_foot_b(), app.get_planar_target_b()),
        ] {
            assert!((actual.x.0 - target.x.0).hypot(actual.y.0 - target.y.0) < 1e-5);
        }
        for (boot, target, normal) in [
            (app.get_boot_a(), app.get_target_a(), app.get_normal_a()),
            (app.get_boot_b(), app.get_target_b(), app.get_normal_b()),
        ] {
            assert!(boot.valid());
            let p = boot.origin;
            assert!(
                (p.x - target.x).hypot(p.y - target.y).hypot(p.z - target.z) < 1e-5,
                "{p:?} vs {target:?}"
            );
            let up = boot.axis_y;
            assert!(
                (up.x - normal.x)
                    .hypot(up.y - normal.y)
                    .hypot(up.z - normal.z)
                    < 1e-5
            );
        }
        // Both metrics include the sole offset in each rig, in millimetres.
        assert!(app.get_error_2d() < 0.001 && app.get_error_3d() < 0.001);
    }

    fn focus_toolbar(&mut self) {
        let before = self.app.get_assisted();
        self.tap(712., 510., false);
        self.tap(712., 510., false);
        assert_eq!(before, self.app.get_assisted());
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
fn both_skeletons_follow_the_plate_normals_and_resume_during_motion() -> TestResult {
    let path = "examples/beacon-relay/step-deck.xr";
    let source =
        xrack_compiler::prepare_preview(include_str!("step-deck.xr"), path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&source.module, path, None)?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut deck = Deck::mount(&program, &device, None)?;
    let start = deck.capture()?;
    deck.tap(337., 102., false);
    assert!(deck.app.get_guides() && deck.capture()? != start);
    deck.tap(90., 510., true);
    deck.advance(12)?;
    let raised = deck.capture()?;
    deck.tap(720., 510., false);
    assert!(!deck.app.get_assisted());
    assert!(deck.app.get_error_2d() > 100. && deck.app.get_error_3d() > 100.);
    assert!(deck.capture()? != raised);
    deck.tap(720., 510., false);
    deck.tap(555., 510., true);
    deck.advance(18)?;
    assert!(deck.app.get_airborne());
    deck.capture()?;
    deck.advance(18)?;
    assert_eq!(deck.app.get_level(), 1);
    deck.capture()?;
    for x in [90., 235.] {
        deck.tap(x, 510., false);
        deck.advance(12)?;
        deck.capture()?;
    }
    deck.tap(401., 510., false);
    deck.advance(6)?;
    deck.focus_toolbar();
    let middle = deck.capture()?;
    let snapshot = deck.save()?;
    let mut restored = Deck::mount(&program, &device, Some(&snapshot))?;
    restored.focus_toolbar();
    assert!(restored.capture()? == middle, "restored incline");
    for _ in 0..6 {
        restored.advance(1)?;
        deck.advance(1)?;
        restored.check_contacts();
        deck.check_contacts();
    }
    assert!(deck.capture()? == restored.capture()?);
    assert_eq!(restored.save()?, deck.save()?);
    for (x, n) in [(555., 36), (90., 12), (555., 36)] {
        restored.tap(x, 510., true);
        for _ in 0..n {
            restored.advance(1)?;
            restored.check_contacts();
        }
        restored.capture()?;
    }
    assert!(restored.app.get_won());
    let clear = restored.save()?;
    let mut bad = clear.clone();
    bad[4] = "15".into();
    assert!(!restored.app.invoke_import_save(bad.clone()));
    assert_eq!(
        restored
            .live
            .invoke("import-save", &[Value::StringList(bad)])?,
        Some(false.into())
    );
    assert_eq!(restored.save()?, clear);
    Ok(())
}
