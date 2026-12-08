use cargo_grip_ui::CargoGrip;
use physics_grab_ui::{PhysicsGrab3D, PhysicsGrabResult};
use xrack_interpreter::{Instance, Program};
use xrack_runtime::{PhysicsWorld3D, Point3D, Value, Vector3D};
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(source: &str, file: &str, component: &str) -> TestResult<Instance> {
    let preview = xrack_compiler::prepare_preview(source, file, Default::default())?;
    Ok(Program::from_module(&preview.module)?.create(component)?)
}

struct Both {
    native: UiDriver<CargoGrip>,
    live: UiDriver<Instance>,
}

impl Both {
    fn open() -> TestResult<Self> {
        let live = interpret(
            include_str!("cargo-grip.xr"),
            "examples/beacon-relay/cargo-grip.xr",
            "CargoGrip",
        )?;
        live.set("automatic", false.into())?;
        let mut native = CargoGrip::new();
        native.set_automatic(false);
        let size = Size::new(792.0, 442.0);
        Ok(Self {
            native: UiDriver::headless(native, size),
            live: UiDriver::headless(live, size),
        })
    }

    fn check(&self) -> TestResult {
        let native = self.native.component();
        let live = self.live.component();
        for (name, expected) in [
            ("flat-body", native.get_flat_body().into()),
            ("spatial-body", native.get_spatial_body().into()),
            ("gripping", native.get_gripping().into()),
            ("flat-ticket", native.get_flat_ticket().into()),
            ("space-ticket", native.get_space_ticket().into()),
            ("result", native.get_result().into()),
        ] {
            assert_eq!(live.get(name)?, expected, "{name}");
        }
        for (name, expected) in [
            ("flat-x", native.get_flat_x()),
            ("flat-z", native.get_flat_z()),
            ("space-x", native.get_space_x()),
            ("space-z", native.get_space_z()),
            ("flat-angle", native.get_flat_angle()),
            ("space-angle", native.get_space_angle()),
        ] {
            let Value::Float(got) = live.get(name)? else {
                return Err(format!("missing numeric value {name}").into());
            };
            assert!((got - expected).abs() < 1e-6, "{name}: {got} / {expected}");
        }
        assert_eq!(live.take_error(), None);
        Ok(())
    }

    fn run(
        &mut self,
        name: &str,
        args: &[Value],
        action: impl FnOnce(&mut CargoGrip) -> Option<Value>,
    ) -> TestResult<Option<Value>> {
        let mut native = None;
        let mut live = None;
        self.native.update(|ui| native = action(ui));
        self.live.update(|ui| live = Some(ui.invoke(name, args)));
        assert_eq!(
            native,
            live.ok_or("missing interpreted command")??,
            "{name}"
        );
        self.check()?;
        Ok(native)
    }

    fn click(&mut self, id: &str) -> TestResult {
        self.native.try_click(id)?;
        self.live.try_click(id)?;
        self.check()
    }

    fn steps(&mut self, count: usize) -> TestResult {
        self.native.update(|ui| {
            for _ in 0..count {
                ui.invoke_tick();
            }
        });
        let mut result = Ok(());
        self.live.update(|ui| {
            result = (0..count).try_for_each(|_| ui.invoke("tick", &[]).map(|_| ()));
        });
        result?;
        self.check()
    }
}

#[test]
fn the_shared_cargo_demo_respects_colliders_in_both_dimensions() -> TestResult {
    let mut both = Both::open()?;
    both.click("prepare-button")?;
    both.click("grip-button")?;
    assert!(both.native.component().get_gripping());
    both.click("dock-button")?;
    both.steps(100)?;
    for x in [
        both.native.component().get_flat_x(),
        both.native.component().get_space_x(),
    ] {
        assert!((-0.78..-0.54).contains(&x), "box stopped at obstacle: {x}");
    }
    both.click("bypass-button")?;
    both.steps(100)?;
    assert!(both.native.component().get_flat_z() < -1.40);
    assert!(both.native.component().get_space_z() < -1.40);
    both.click("cross-button")?;
    both.steps(120)?;
    both.click("dock-button")?;
    both.steps(90)?;
    let ui = both.native.component();
    for (x, z) in [
        (ui.get_flat_x(), ui.get_flat_z()),
        (ui.get_space_x(), ui.get_space_z()),
    ] {
        assert!(
            (x - 2.1).abs() < 0.04 && z.abs() < 0.04,
            "dock pose: {x}, {z}"
        );
    }
    both.click("release-button")?;
    assert!(!both.native.component().get_gripping());
    Ok(())
}

#[test]
fn replacing_a_world_cannot_move_its_reused_numeric_body_handle() -> TestResult {
    let mut both = Both::open()?;
    both.click("prepare-button")?;
    both.click("grip-button")?;
    let prior_body = both.native.component().get_spatial_body();
    both.click("dock-button")?;
    both.steps(12)?;
    both.run("replace-spatial-world", &[], |ui| {
        ui.invoke_replace_spatial_world();
        None
    })?;
    assert_eq!(both.native.component().get_spatial_body(), prior_body);
    both.steps(2)?;
    assert!(!both.native.component().get_gripping());
    assert_eq!(
        both.native.component().get_result(),
        "Cargo no longer in this world"
    );
    assert!((both.native.component().get_space_x() + 2.1).abs() < 1e-6);
    Ok(())
}

#[test]
fn bounded_impulses_are_applied_once_per_step_and_release_keeps_momentum() -> TestResult {
    let live = interpret(
        include_str!("../../crates/xrack/ui/physics_grab.xr"),
        "crates/xrack/ui/physics_grab.xr",
        "PhysicsGrab3D",
    )?;
    let seconds = 1.0 / 60.0;
    let world = PhysicsWorld3D::new(Vector3D::default(), seconds);
    let live_world = PhysicsWorld3D::new(Vector3D::default(), seconds);
    let mut native = PhysicsGrab3D::new();
    native.set_world(world.clone());
    live.set("world", live_world.clone().into())?;
    let center = Point3D::new(0.0, 0.0, 0.0);
    let size = Vector3D::new(0.8, 0.8, 0.8);
    let fixed = world.add_box(Point3D::new(0.0, 3.0, 0.0), size, 0.0, 0.3, 0.0);
    let live_fixed = live_world.add_box(Point3D::new(0.0, 3.0, 0.0), size, 0.0, 0.3, 0.0);
    assert_eq!(native.invoke_grab(fixed, Point3D::new(0.0, 3.0, 0.0)), 0);
    assert_eq!(
        live.invoke(
            "grab",
            &[live_fixed.into(), Point3D::new(0.0, 3.0, 0.0).into()]
        )?,
        Some(0_i64.into())
    );
    let body = world.add_box(center, size, 2.0, 0.3, 0.0);
    let live_body = live_world.add_box(center, size, 2.0, 0.3, 0.0);
    let surface = Point3D::new(0.0, 0.36, 0.0);
    let ticket = native.invoke_grab(body, surface);
    assert!(ticket > 0);
    assert_eq!(
        live.invoke("grab", &[live_body.into(), surface.into()])?,
        Some(ticket.into())
    );
    let target = Point3D::new(2.0, 0.36, 0.0);
    let args = [ticket.into(), target.into(), seconds.into()];
    assert!(matches!(
        native.invoke_advance(ticket, target, seconds),
        PhysicsGrabResult::Driven
    ));
    live.invoke("advance", &args)?;
    let velocity = world.velocity(body);
    assert_eq!(velocity, live_world.velocity(live_body));
    assert!(velocity.x > 0.0 && velocity.x <= 80.0 * seconds / 2.0 + 1e-6);
    assert!(world.angular_velocity(body).z.abs() > 0.1);
    assert_eq!(
        world.angular_velocity(body),
        live_world.angular_velocity(live_body)
    );
    assert!(matches!(
        native.invoke_advance(ticket, target, seconds),
        PhysicsGrabResult::AlreadyDriven
    ));
    live.invoke("advance", &args)?;
    assert_eq!(world.velocity(body), velocity);
    assert_eq!(live_world.velocity(live_body), velocity);
    assert!(native.invoke_release(ticket));
    assert_eq!(live.invoke("release", &[ticket.into()])?, Some(true.into()));
    assert_eq!(world.velocity(body), velocity);
    assert_eq!(live_world.velocity(live_body), velocity);
    assert!(world.step() && live_world.step());
    assert!(world.position(body).x > 0.0);
    assert_eq!(world.position(body), live_world.position(live_body));

    let next = native.invoke_grab(body, world.position(body));
    assert!(next > ticket);
    assert_eq!(
        live.invoke(
            "grab",
            &[live_body.into(), live_world.position(live_body).into()]
        )?,
        Some(next.into())
    );
    assert!(!native.invoke_release(ticket));
    assert_eq!(
        live.invoke("release", &[ticket.into()])?,
        Some(false.into())
    );
    let far = Point3D::new(50.0, 0.0, 0.0);
    assert!(matches!(
        native.invoke_advance(next, far, seconds),
        PhysicsGrabResult::OutOfReach
    ));
    live.invoke("advance", &[next.into(), far.into(), seconds.into()])?;
    assert!(!native.get_active());
    assert_eq!(live.get("active")?, false.into());
    assert_eq!(live.take_error(), None);
    Ok(())
}
