use pulse_rover_ui::PulseRover;
use std::{rc::Rc, time::Instant};
use xrack_interpreter::{Instance, Program};
use xrack_layout::{
    Interaction, LayoutNode, Point, PointerSequence, Size, prepare_scene_with_input,
};
use xrack_runtime::{Component, Length, Node, Point2D, PointerEvent, PointerEventKind, Value};
use xrack_testing::FixedText;

type Failure = Box<dyn std::error::Error>;
type TestResult = Result<(), Failure>;

struct TouchDriver<C> {
    ui: C,
    input: Interaction,
}

impl<C: Component> TouchDriver<C> {
    fn frame(&self) -> (Rc<Node>, LayoutNode) {
        prepare_scene_with_input(
            &self.ui,
            self.ui.render_shared(),
            Size::new(568.0, 480.0),
            &mut FixedText,
            &self.input,
        )
    }

    fn down(&mut self, id: i64, point: Point) -> Result<PointerSequence, Failure> {
        let (scene, layout) = self.frame();
        let (sequence, event) = self
            .input
            .begin_pointer_sequence(
                &scene,
                &layout,
                point,
                PointerEvent {
                    is_touch: true,
                    touch_finger_id: id,
                    ..Default::default()
                },
                Instant::now(),
            )
            .ok_or("touch did not reach a game control")?;
        assert!(event.apply(&mut self.ui, &scene));
        Ok(sequence)
    }

    fn sample(
        &mut self,
        sequence: &mut PointerSequence,
        point: Point,
        kind: PointerEventKind,
    ) -> TestResult {
        let (scene, layout) = self.frame();
        let event = sequence
            .sample(
                &self.input,
                &scene,
                &layout,
                point,
                kind,
                Default::default(),
            )
            .ok_or("owned contact no longer has a pointer target")?;
        assert!(event.apply(&mut self.ui, &scene));
        Ok(())
    }

    fn cancel(&mut self, sequence: PointerSequence, disabled: bool) {
        let (scene, layout) = self.frame();
        if disabled {
            assert!(!sequence.is_live(&self.input, &scene, &layout));
        }
        assert!(
            sequence
                .cancel(Default::default())
                .apply(&mut self.ui, &scene)
        );
    }
}

struct Pair {
    aot: TouchDriver<PulseRover>,
    interpreter: TouchDriver<Instance>,
}

impl Pair {
    fn new() -> Result<Self, Failure> {
        const SOURCE: &str = "examples/beacon-relay/pulse-rover.xr";
        let preview = xrack_compiler::prepare_preview(
            include_str!("pulse-rover.xr"),
            SOURCE,
            Default::default(),
        )?;
        let (program, _) = Program::from_module_with_file_resources(&preview.module, SOURCE, None)?;
        let interpreted = program.create("PulseRover")?;
        interpreted.set("realtime", Value::Bool(false))?;
        let mut aot = PulseRover::new();
        aot.set_realtime(false);
        Ok(Self {
            aot: TouchDriver {
                ui: aot,
                input: Interaction::default(),
            },
            interpreter: TouchDriver {
                ui: interpreted,
                input: Interaction::default(),
            },
        })
    }

    fn parity(&self) -> TestResult {
        let aot = &self.aot.ui;
        let interpreted = &self.interpreter.ui;
        for (name, value) in [
            ("position", aot.get_position().into()),
            ("stick-active", aot.get_stick_active().into()),
            ("stick-origin", aot.get_stick_origin().into()),
            ("stick-x", aot.get_stick_x().into()),
            ("stick-y", aot.get_stick_y().into()),
            ("stick-strength", aot.get_stick_strength().into()),
            ("stick-cancellations", aot.get_stick_cancellations().into()),
            ("boost-held", aot.get_boost_held().into()),
            ("boost-presses", aot.get_boost_presses().into()),
            ("boost-releases", aot.get_boost_releases().into()),
        ] {
            assert_eq!(interpreted.get(name)?, value, "{name}");
        }
        assert_eq!(interpreted.take_error(), None);
        Ok(())
    }

    fn down(
        &mut self,
        id: i64,
        point: Point,
    ) -> Result<(PointerSequence, PointerSequence), Failure> {
        let native = self.aot.down(id, point)?;
        let interpreted = self.interpreter.down(id, point)?;
        self.parity()?;
        Ok((native, interpreted))
    }

    fn sample(
        &mut self,
        contacts: &mut (PointerSequence, PointerSequence),
        point: Point,
        kind: PointerEventKind,
    ) -> TestResult {
        self.aot.sample(&mut contacts.0, point, kind)?;
        self.interpreter.sample(&mut contacts.1, point, kind)?;
        self.parity()
    }

    fn cancel(
        &mut self,
        contacts: (PointerSequence, PointerSequence),
        disabled: bool,
    ) -> TestResult {
        self.aot.cancel(contacts.0, disabled);
        self.interpreter.cancel(contacts.1, disabled);
        self.parity()
    }

    fn advance(&mut self, seconds: f64) -> TestResult {
        self.aot.ui.invoke_advance(seconds);
        self.interpreter.ui.invoke("advance", &[seconds.into()])?;
        self.parity()
    }
}

#[test]
fn two_contacts_steer_and_boost_independently_with_a_radial_dead_zone() -> TestResult {
    let mut pair = Pair::new()?;
    let mut stick = pair.down(41, Point { x: 96.0, y: 390.0 })?;
    assert!(pair.aot.ui.get_stick_active());
    pair.sample(
        &mut stick,
        Point { x: 99.0, y: 390.0 },
        PointerEventKind::Move,
    )?;
    assert_eq!(pair.aot.ui.get_stick_strength(), 0.0);

    let mut extra = pair.down(43, Point { x: 70.0, y: 385.0 })?;
    pair.sample(
        &mut extra,
        Point { x: 46.0, y: 385.0 },
        PointerEventKind::Move,
    )?;
    assert_eq!(pair.aot.ui.get_stick_strength(), 0.0);
    pair.sample(
        &mut extra,
        Point { x: 46.0, y: 385.0 },
        PointerEventKind::Up,
    )?;
    assert!(pair.aot.ui.get_stick_active());

    pair.sample(
        &mut stick,
        Point { x: 176.0, y: 470.0 },
        PointerEventKind::Move,
    )?;
    assert_eq!(pair.aot.ui.get_stick_strength(), 1.0);
    assert!((pair.aot.ui.get_stick_x() - 2.0_f64.sqrt().recip()).abs() < 1e-6);
    assert_eq!(pair.aot.ui.get_stick_x(), pair.aot.ui.get_stick_y());
    pair.sample(
        &mut stick,
        Point { x: 236.0, y: 390.0 },
        PointerEventKind::Move,
    )?;
    assert_eq!(
        (pair.aot.ui.get_stick_x(), pair.aot.ui.get_stick_y()),
        (1.0, 0.0)
    );

    let boost = pair.down(42, Point { x: 466.0, y: 377.0 })?;
    assert!(pair.aot.ui.get_boost_held() && pair.aot.ui.get_stick_active());
    assert_eq!(pair.aot.ui.get_boost_presses(), 1);
    pair.advance(0.1)?;
    assert!((pair.aot.ui.get_position().x.0 - 85.0).abs() < 1e-6);
    pair.cancel(boost, false)?;
    assert!(!pair.aot.ui.get_boost_held() && pair.aot.ui.get_stick_active());
    assert_eq!(pair.aot.ui.get_boost_releases(), 1);
    pair.advance(0.1)?;
    assert!((pair.aot.ui.get_position().x.0 - 95.8).abs() < 1e-6);
    pair.sample(
        &mut stick,
        Point { x: 236.0, y: 390.0 },
        PointerEventKind::Up,
    )?;
    assert!(!pair.aot.ui.get_stick_active());
    assert_eq!(pair.aot.ui.get_stick_strength(), 0.0);
    Ok(())
}

#[test]
fn a_floating_stick_anchors_on_press_and_clears_input_on_disable() -> TestResult {
    let mut pair = Pair::new()?;
    pair.aot.ui.set_floating_stick(true);
    pair.interpreter
        .ui
        .set("floating-stick", Value::Bool(true))?;
    let mut stick = pair.down(61, Point { x: 70.0, y: 358.0 })?;
    assert_eq!(
        pair.aot.ui.get_stick_origin(),
        Point2D::new(Length(38.0), Length(32.0))
    );
    assert_eq!(pair.aot.ui.get_stick_strength(), 0.0);
    pair.sample(
        &mut stick,
        Point { x: 90.0, y: 358.0 },
        PointerEventKind::Move,
    )?;
    assert!((0.37..0.40).contains(&pair.aot.ui.get_stick_strength()));

    pair.aot.ui.set_controls_enabled(false);
    pair.interpreter
        .ui
        .set("controls-enabled", Value::Bool(false))?;
    pair.parity()?;
    assert!(!pair.aot.ui.get_stick_active());
    assert_eq!(pair.aot.ui.get_stick_x(), 0.0);
    pair.cancel(stick, true)?;
    assert_eq!(pair.aot.ui.get_stick_cancellations(), 1);

    pair.aot.ui.set_controls_enabled(true);
    pair.interpreter
        .ui
        .set("controls-enabled", Value::Bool(true))?;
    let stick = pair.down(62, Point { x: 86.0, y: 370.0 })?;
    assert!(pair.aot.ui.get_stick_active());
    pair.cancel(stick, false)?;
    assert_eq!(pair.aot.ui.get_stick_cancellations(), 2);
    Ok(())
}
