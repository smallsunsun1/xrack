use std::time::{Duration, Instant};

use prism_link_ui::PrismLink;
use xrack_interpreter::{Instance, Program};
use xrack_layout::Point;
use xrack_renderer_wgpu::{
    RenderDevice, Renderer,
    preview::{PointerContact, PreviewScene},
};
use xrack_runtime::{PointerButton, PointerEvent, Value};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Boards {
    app: PrismLink,
    live: Instance,
    views: [(PreviewScene, Renderer); 2],
    now: Instant,
}

impl Boards {
    fn mount(
        program: &Program,
        device: &RenderDevice,
        save: Option<&[String]>,
    ) -> TestResult<Self> {
        let mut app = PrismLink::new();
        let live = program.create("PrismLink")?;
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
        let pixels = aot.draw_prepared(ra)?.to_vec();
        let dynamic = preview.draw_prepared(rb)?;
        assert!(
            pixels == dynamic,
            "different pixels at tick {}",
            self.app.get_ticks()
        );
        for (name, value) in [
            ("badge-loads", self.app.get_badge_loads()),
            ("focus-loads", self.app.get_focus_loads()),
            ("badge-unloads", self.app.get_badge_unloads()),
            ("focus-unloads", self.app.get_focus_unloads()),
            ("pieces", self.app.get_pieces()),
            ("last-taps", self.app.get_last_taps()),
            ("queued", self.app.get_queued()),
            ("ticks", self.app.get_ticks()),
            ("active-count", self.app.get_active_count()),
            ("spawned-count", self.app.get_spawned_count()),
            ("collected", self.app.get_collected()),
        ] {
            assert_eq!(self.live.get(name)?, value.into(), "{name}");
        }
        assert_eq!(self.live.take_error(), None);
        Ok(pixels)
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
fn links_survive_cold_restore_and_both_views_track_the_recycled_slots() -> TestResult {
    let source = xrack_compiler::prepare_preview(
        include_str!("prism-link.xr"),
        "examples/beacon-relay/prism-link.xr",
        Default::default(),
    )?;
    let program = Program::from_module(&source.module)?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut boards = Boards::mount(&program, &device, None)?;
    let initial = boards.capture()?;
    // A pointer held across an entire replacement must not activate the new
    // occupant of the same tile, even though the coordinates still match.
    let point = Point { x: 708., y: 169. };
    let held = PointerContact {
        id: 9,
        primary: true,
        event: PointerEvent {
            button: PointerButton::Primary,
            is_touch: true,
            ..Default::default()
        },
    };
    for (view, renderer) in &mut boards.views {
        view.press_contact(held, point, false);
        view.advance_at(renderer, boards.now);
    }
    boards.app.invoke_reset();
    boards.live.invoke("reset", &[])?;
    for (view, renderer) in &mut boards.views {
        view.advance_at(renderer, boards.now);
        view.finish_contact(held, point, true, false);
        view.advance_at(renderer, boards.now);
    }
    assert_eq!(boards.app.get_last_taps(), 0);
    assert_eq!(boards.app.get_queued(), 0);
    assert!(boards.capture()? == initial);
    assert_eq!(boards.save()?[4], "spawn-pool-1");
    boards.tap(175., 202., false);
    assert_eq!(boards.app.get_chosen(), "arc");
    let selected = boards.capture()?;
    assert!(initial != selected);
    boards.tap(876., 247., true);
    boards.advance(5)?;
    let mid = boards.capture()?;
    assert!(mid != selected);
    let checkpoint = boards.save()?;
    assert_eq!(checkpoint[4], "spawn-pool-2");
    let end = checkpoint.len();
    assert_eq!(checkpoint[end - 3..], ["2", "0", "5"]);
    for (index, value) in [
        (end - 1, "0"),
        (end - 1, "1"),
        (end - 1, "6"),
        (end - 2, "-1"),
        (end - 3, "9223372036854775807"),
        (4, "spawn-pool-1"),
        (6, "108"),
    ] {
        let mut bad = checkpoint.clone();
        bad[index] = value.to_owned();
        assert!(!boards.app.invoke_import_save(bad.clone()));
        assert_eq!(
            boards
                .live
                .invoke("import-save", &[Value::StringList(bad)])?,
            Some(false.into())
        );
        assert_eq!(boards.save()?, checkpoint);
    }
    let mut resumed = Boards::mount(&program, &device, Some(&checkpoint))?;
    assert!(resumed.capture()? == mid);
    for app in [&boards.app, &resumed.app] {
        assert_eq!((app.get_badge_loads(), app.get_focus_loads()), (1, 1));
        assert_eq!((app.get_badge_unloads(), app.get_focus_unloads()), (0, 0));
    }
    for step in [6, 1] {
        boards.advance(step)?;
        resumed.advance(step)?;
        assert!(boards.capture()? == resumed.capture()?);
        assert_eq!(boards.save()?, resumed.save()?);
    }
    for app in [&boards.app, &resumed.app] {
        assert_eq!((app.get_badge_loads(), app.get_focus_loads()), (1, 1));
        assert_eq!((app.get_badge_unloads(), app.get_focus_unloads()), (1, 1));
    }
    assert_eq!(resumed.app.get_collected(), 2);
    for x in [792., 876.] {
        resumed.tap(x, 169., true);
        resumed.tap(x - 84., 247., true);
        resumed.advance(12)?;
    }
    assert_eq!(resumed.app.get_stage(), 2);
    assert_eq!(resumed.app.get_spawned_count(), 12);
    assert_eq!(resumed.app.get_active_count(), 6);
    assert!(resumed.capture()? != initial);
    resumed.tap(175., 202., false);
    assert_eq!(resumed.app.get_chosen(), "nova");
    resumed.tap(876., 169., true);
    resumed.advance(12)?;
    assert_eq!(resumed.app.get_active_count(), 4);
    resumed.capture()?;
    Ok(())
}
