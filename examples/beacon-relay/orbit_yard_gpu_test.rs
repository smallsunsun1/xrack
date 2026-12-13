use std::time::{Duration, Instant};

use orbit_yard_ui::OrbitYard;
use xrack_interpreter::{Instance, Program};
use xrack_layout::Point;
use xrack_renderer_wgpu::{
    RenderDevice, Renderer,
    preview::{PointerContact, PreviewScene},
};
use xrack_runtime::{PointerButton, PointerEvent, Value};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Yard {
    app: OrbitYard,
    live: Instance,
    views: [(PreviewScene, Renderer); 2],
    now: Instant,
}

impl Yard {
    fn mount(
        program: &Program,
        device: &RenderDevice,
        save: Option<&[String]>,
    ) -> TestResult<Self> {
        let mut app = OrbitYard::new();
        let live = program.create("OrbitYard")?;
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
            ("links", Value::Int(self.app.get_links())),
            ("physics-ready", Value::Bool(self.app.get_physics_ready())),
            ("controlled", Value::Bool(self.app.get_controlled())),
            ("falling", Value::Bool(self.app.get_falling())),
            ("height-m", Value::Float(self.app.get_height_m())),
            ("speed-y", Value::Float(self.app.get_speed_y())),
            ("pad-contact", Value::Bool(self.app.get_pad_contact())),
            ("map-contact", Value::Bool(self.app.get_map_contact())),
            ("ticks", Value::Int(self.app.get_ticks())),
            ("delivered", Value::Int(self.app.get_delivered())),
            ("carrying", Value::Bool(self.app.get_carrying())),
            ("aligned", Value::Bool(self.app.get_aligned())),
            ("moving", Value::Bool(self.app.get_moving())),
        ] {
            assert_eq!(self.live.get(name)?, value, "{name}");
        }
        let Value::RecordList(slots) = self.live.get("entities")? else {
            return Err("missing dock entities".into());
        };
        let Value::PhysicsWorld3D(space) = self.live.get("space")? else {
            return Err("no physics world".into());
        };
        let Value::PhysicsWorld3D(map) = self.live.get("map-world")? else {
            return Err("no map world".into());
        };
        assert!(self.app.get_physics_ready());
        for index in 0..4 {
            let row = self
                .app
                .model_entities()
                .row(index)
                .ok_or("missing AOT row")?;
            let live = slots.model().row(index).ok_or("missing interpreted row")?;
            assert_eq!(live.field("position"), Some(&Value::Point3D(row.position)));
            assert_eq!(live.field("center"), Some(&Value::Point2D(row.center)));
            assert_eq!(
                live.field("orientation"),
                Some(&Value::Quaternion3D(row.orientation))
            );
            let name = format!("{}:{}", row.slot, row.ticket);
            for (native, live_world, group) in [
                (self.app.get_space(), &space, "dock"),
                (self.app.get_map_world(), &map, "map"),
            ] {
                let body = native.body_by_id_in_group(&name, group);
                let counterpart = live_world.body_by_id_in_group(&name, group);
                assert!(body > 0 && counterpart > 0);
                let pos = native.position(body);
                assert_eq!(live_world.position(counterpart), pos);
                assert_eq!(
                    live_world.orientation(counterpart),
                    native.orientation(body)
                );
                assert_eq!(live_world.velocity(counterpart), native.velocity(body));
                assert_eq!(
                    native.is_kinematic(body),
                    index != 3 || !self.app.get_falling()
                );
                assert_eq!(
                    native.is_kinematic(body),
                    live_world.is_kinematic(counterpart)
                );
                if group == "dock" {
                    assert!(
                        (pos.x - row.position.x).abs() < 1e-5
                            && (pos.y - row.position.y).abs() < 1e-5
                            && (pos.z - row.position.z).abs() < 1e-5
                    );
                    let q = native.orientation(body);
                    let r = row.orientation;
                    let dot = q.x() * r.x() + q.y() * r.y() + q.z() * r.z() + q.w() * r.w();
                    assert!((dot.abs() - 1.).abs() < 1e-5);
                } else {
                    assert!(
                        (pos.x * 32. - row.center.x.0).abs() < 1e-5
                            && (pos.y * 32. - row.center.y.0).abs() < 1e-5
                    );
                    assert_eq!(pos.z, 0.);
                }
            }
            // The map is authored at 32 logical pixels per metre in XZ.
            assert!((row.position.x * 32. - row.center.x.0).abs() < 1e-8);
            assert!((row.position.z * 32. - row.center.y.0).abs() < 1e-8);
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
fn the_two_control_surfaces_share_a_live_rig_and_a_cold_restore() -> TestResult {
    let source = xrack_compiler::prepare_preview(
        include_str!("orbit-yard.xr"),
        "examples/beacon-relay/orbit-yard.xr",
        Default::default(),
    )?;
    let program = Program::from_module(&source.module)?;
    let device = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut yard = Yard::mount(&program, &device, None)?;
    let initial = yard.capture()?;
    // The same game snapshot can also display the live Rapier colliders.
    yard.app.set_show_physics(true);
    yard.live.set("show-physics", true.into())?;
    for (view, renderer) in &mut yard.views {
        view.advance_at(renderer, yard.now);
    }
    let debug = yard.capture()?;
    assert_ne!(debug.len(), 0);
    assert!(debug != initial);
    yard.app.set_show_physics(false);
    yard.live.set("show-physics", false.into())?;
    for (view, renderer) in &mut yard.views {
        view.advance_at(renderer, yard.now);
    }
    assert!(initial == yard.capture()?);
    let retained_body = yard.app.get_cargo_body();
    let retained_map = yard.app.get_map_body();
    yard.tap(870., 239., true); // elbow on the map
    yard.advance(12)?;
    assert!(yard.app.get_aligned());
    assert!(yard.capture()? != initial);
    yard.tap(433., 186., false); // gripper in 3D
    yard.advance(5)?;
    assert!(yard.app.get_carrying());
    assert_eq!(yard.app.get_links(), 3);
    let lifted = yard.capture()?;
    let lift_save = yard.save()?;
    let mut cold = Yard::mount(&program, &device, Some(&lift_save))?;
    assert!(cold.capture()? == lifted);
    assert_eq!(cold.save()?, lift_save);
    for view in [&mut yard, &mut cold] {
        view.advance(7)?;
        view.tap(342., 216., false); // pivot in 3D
        view.advance(5)?;
    }
    let swing = yard.capture()?;
    assert!(swing != lifted && cold.capture()? == swing);
    let state = yard.save()?;
    assert_eq!(state[12], "spawn-pool-3");
    assert_eq!(&state[state.len() - 4..], ["-1", "0", "1", "2"]);
    // A valid forest can still be an invalid rig. Reject it before mutation.
    for (index, value) in [
        (state.len() - 1, "0"),
        (state.len() - 2, "3"),
        (4, "0"),
        (1, "3"),
        (2, "2"),
    ] {
        let mut bad = state.clone();
        bad[index] = value.into();
        assert!(!yard.app.invoke_import_save(bad.clone()));
        assert_eq!(
            yard.live.invoke("import-save", &[Value::StringList(bad)])?,
            Some(false.into())
        );
        assert_eq!(yard.save()?, state);
    }
    cold = Yard::mount(&program, &device, Some(&state))?;
    assert!(cold.capture()? == swing);
    for view in [&mut yard, &mut cold] {
        view.advance(7)?;
        view.tap(822., 239., true); // pivot on the map
        view.advance(12)?;
        assert!(view.app.get_aligned());
        view.tap(774., 287., true); // gripper over the landing pad
        view.advance(8)?;
        assert!(view.app.get_falling() && !view.app.get_controlled());
        assert!(view.app.get_map_contact() && !view.app.get_pad_contact());
        assert_eq!(view.app.get_delivered(), 0);
        assert!(view.app.get_speed_y() < -1.8);
    }
    assert_eq!(retained_body, yard.app.get_cargo_body());
    assert_eq!(retained_map, yard.app.get_map_body());
    let falling = yard.capture()?;
    assert!(falling == cold.capture()?);
    let fall_save = yard.save()?;
    assert_eq!(fall_save[0], "yard/2");
    // A yard/1 save from tick 56 of the original scripted lowering animation.
    let legacy = [
        "yard/1",
        "0",
        "2",
        "1",
        "4",
        "xrack-game-save-1",
        "1",
        "pool",
        "55",
        "spawn-pool-3",
        "orbit-yard",
        "56",
        "-1",
        "4",
        "0",
        "pivot",
        "0",
        "0",
        "0",
        "0",
        "1.6",
        "0",
        "0",
        "1",
        "0",
        "0.00000000000000006123233995736766",
        "elbow",
        "0",
        "-48",
        "-0.000000000000005878304635907295",
        "1.5",
        "0",
        "0",
        "0",
        "0.7071067811865475",
        "0",
        "0.7071067811865476",
        "gripper",
        "0",
        "-0.000000000000008817456953860943",
        "48",
        "1.5",
        "-0.2",
        "0",
        "0",
        "0",
        "0",
        "1",
        "cargo",
        "0",
        "0",
        "0",
        "0",
        "-0.9400000000000001",
        "0",
        "0",
        "0.549508978070806",
        "0",
        "0.8354878114129366",
        "0",
        "-1",
        "0",
        "1",
        "2",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect::<Vec<_>>();
    let mut migrated = Yard::mount(&program, &device, Some(&legacy))?;
    assert_eq!(migrated.save()?, fall_save);
    assert!(migrated.capture()? == falling);

    // Neither a timer nor the flags in a save should be sufficient to win.
    // Exclude one receiver at a time from the last four physics steps.
    for planar in [false, true] {
        let mut missed = Yard::mount(&program, &device, Some(&fall_save))?;
        let (world, key, handle) = if planar {
            (
                missed.app.get_map_world(),
                "map-world",
                missed.app.get_map_body(),
            )
        } else {
            (missed.app.get_space(), "space", missed.app.get_cargo_body())
        };
        let Value::PhysicsWorld3D(dynamic) = missed.live.get(key)? else {
            return Err("missing world".into());
        };
        for physical in [world, dynamic] {
            assert!(physical.set_collision_filter(handle, 1, i64::from(u32::MAX)));
        }
        missed.advance(4)?;
        assert!(!missed.app.get_physics_ready());
        assert_eq!(missed.app.get_delivered(), 0);
        assert_eq!(missed.live.get("delivered")?, Value::Int(0));
        assert_eq!(missed.live.get("physics-ready")?, Value::Bool(false));
        missed.tap(894., 510., true);
        assert!(missed.app.get_physics_ready());
        assert_eq!(missed.app.get_delivered(), 0);
    }

    // Invalid motion must not mutate either the saved pose or the owner.
    let i = fall_save
        .iter()
        .position(|s| s == "spawn-motion-1")
        .ok_or("missing motion")?;
    for index in [i + 1, i + 4, i + 11, i + 12] {
        let mut broken = fall_save.clone();
        broken[index] = "700".into();
        assert!(!yard.app.invoke_import_save(broken.clone()));
        assert_eq!(
            yard.live
                .invoke("import-save", &[Value::StringList(broken)])?,
            Some(false.into())
        );
        assert_eq!(yard.save()?, fall_save);
        assert_eq!(retained_body, yard.app.get_cargo_body());
    }
    cold = Yard::mount(&program, &device, Some(&fall_save))?;
    assert_eq!(cold.save()?, fall_save);
    assert!(falling == cold.capture()?);
    assert!(cold.app.get_map_contact() && !cold.app.get_pad_contact());
    for view in [&mut yard, &mut cold] {
        view.advance(3)?;
        assert!(view.app.get_pad_contact() && view.app.get_map_contact());
        assert_eq!(view.app.get_delivered(), 0);
    }
    assert!(yard.capture()? == cold.capture()?);
    for view in [&mut yard, &mut cold] {
        view.advance(1)?;
        assert_eq!(view.app.get_delivered(), 1);
        assert_eq!(view.app.get_links(), 2);
        assert!(view.app.get_controlled());
    }
    assert_ne!(yard.app.get_cargo_body(), retained_body);
    assert_ne!(yard.app.get_map_body(), retained_map);
    assert!(yard.capture()? == cold.capture()?);
    assert_eq!(yard.save()?, cold.save()?);
    Ok(())
}
