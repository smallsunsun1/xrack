#![cfg(test)]

use gesture_probe_ui::GestureProbe;
use gestures_ui::HandGesturesDemo;
use std::time::{Duration, Instant};
use xrack_interpreter::{Instance, Program};
use xrack_layout::{Interaction, Point, ScrollGestureKind, Size, prepare_scene_with_input};
use xrack_runtime::{Component, Value};
use xrack_testing::FixedText;

#[derive(Clone, Copy)]
enum Step {
    Down,
    Move,
    Up,
    Cancel,
    Refresh,
}

struct Pair<C> {
    aot: C,
    live: Instance,
    inputs: [Interaction; 2],
    kind: ScrollGestureKind,
    now: Instant,
    size: Size,
}

impl<C: Component> Pair<C> {
    fn new(
        aot: C,
        file: &str,
        source: &str,
        name: &str,
        kind: ScrollGestureKind,
        size: Size,
    ) -> Self {
        let module = xrack_compiler::prepare_preview(
            source,
            &format!("examples/layout/{file}"),
            Default::default(),
        )
        .unwrap();
        let live = Program::from_module(&module.module)
            .unwrap()
            .create(name)
            .unwrap();
        Self {
            aot,
            live,
            inputs: Default::default(),
            kind,
            size,
            now: Instant::now(),
        }
    }

    fn step(&mut self, step: Step, x: f32, y: f32) {
        self.now += Duration::from_millis(16);
        let point = Point { x, y };
        fn drive(
            ui: &mut impl Component,
            input: &mut Interaction,
            size: Size,
            kind: ScrollGestureKind,
            now: Instant,
            point: Point,
            step: Step,
        ) {
            let (scene, layout) =
                prepare_scene_with_input(ui, ui.render_shared(), size, &mut FixedText, input);
            input.reconcile_swipe(&scene, &layout);
            match step {
                Step::Down => {
                    assert!(
                        input.begin_scroll_gesture(&scene, &layout, point, now, kind),
                        "{point:?} {kind:?}"
                    )
                }
                Step::Move => {
                    input.move_scroll_gesture(&scene, &layout, point, now);
                }
                Step::Up => {
                    let release = input.end_scroll_gesture(&scene, &layout, point, now);
                    if release.tap
                        && let Some(hit) = input.target_at(&scene, &layout, point)
                    {
                        assert!(ui.dispatch_at(&scene, &hit.path, "clicked"));
                    }
                }
                Step::Cancel => input.cancel_scroll_gesture(),
                Step::Refresh => {}
            }
            for event in input.take_swipe_events() {
                event.apply(ui, &scene);
            }
        }
        drive(
            &mut self.aot,
            &mut self.inputs[0],
            self.size,
            self.kind,
            self.now,
            point,
            step,
        );
        drive(
            &mut self.live,
            &mut self.inputs[1],
            self.size,
            self.kind,
            self.now,
            point,
            step,
        );
        assert_eq!(self.live.take_error(), None);
    }
}

impl Pair<HandGesturesDemo> {
    fn hand(kind: ScrollGestureKind) -> Self {
        Self::new(
            HandGesturesDemo::new(),
            "gestures.xr",
            include_str!("gestures.xr"),
            "HandGesturesDemo",
            kind,
            Size::new(790., 486.),
        )
    }

    fn check(&mut self, preview: &[i64], selected: &[i64]) {
        for index in 0..self.aot.get_remaining() {
            for (name, actual, expected) in [
                (
                    "preview",
                    self.aot.invoke_preview(index),
                    preview.contains(&index),
                ),
                (
                    "selected",
                    self.aot.invoke_selected(index),
                    selected.contains(&index),
                ),
            ] {
                assert_eq!(actual, expected, "AOT {name}({index})");
                assert_eq!(
                    self.live.invoke(name, &[index.into()]).unwrap(),
                    Some(expected.into()),
                    "interpreter {name}({index})"
                );
            }
        }
        for (name, value) in [
            ("tracking", Value::Bool(self.aot.get_tracking())),
            ("armed", self.aot.get_armed().into()),
            ("remaining", self.aot.get_remaining().into()),
            ("taps", self.aot.get_taps().into()),
            ("submissions", self.aot.get_submissions().into()),
            ("cancelled", self.aot.get_cancelled().into()),
            ("played", self.aot.get_played().into()),
        ] {
            assert_eq!(self.live.get(name).unwrap(), value, "{name}");
        }
    }
}

#[test]
fn sweep_retract_cross_anchor_and_toggle_keep_the_original_selection() {
    for kind in [ScrollGestureKind::Touch, ScrollGestureKind::MouseControl] {
        let mut p = Pair::hand(kind);
        p.step(Step::Down, 126., 290.);
        p.step(Step::Up, 129., 290.);
        p.check(&[1], &[1]);
        p.step(Step::Down, 260., 290.);
        p.step(Step::Move, 528., 290.);
        p.check(&[1, 3, 4, 5, 6, 7], &[1]);
        p.step(Step::Move, 328., 290.);
        p.check(&[1, 3, 4], &[1]);
        p.step(Step::Up, 61., 290.);
        p.check(&[0, 1, 2, 3], &[0, 1, 2, 3]);
        p.step(Step::Down, 126., 290.);
        p.step(Step::Move, 260., 290.);
        p.check(&[0], &[0, 1, 2, 3]);
        p.step(Step::Up, 198., 290.);
        p.check(&[0, 3], &[0, 3]);
        assert_eq!(p.aot.get_taps(), 1);
        assert!(!p.aot.get_tracking());
    }
}

#[test]
fn dragging_up_plays_the_range_or_a_single_card_once() {
    for kind in [ScrollGestureKind::MouseControl, ScrollGestureKind::Touch] {
        let mut p = Pair::hand(kind);
        p.step(Step::Down, 126., 290.);
        p.step(Step::Move, 261., 290.);
        p.step(Step::Move, 261., 220.);
        assert!(p.aot.get_armed());
        p.check(&[1, 2, 3], &[]);
        p.step(Step::Up, 261., 140.);
        assert_eq!(p.aot.get_played(), "4    5    6");
        assert_eq!(p.aot.get_remaining(), 7);
        p.step(Step::Down, 65., 290.);
        p.step(Step::Up, 131., 290.);
        p.check(&[0, 1], &[0, 1]);
        p.step(Step::Down, 65., 290.);
        p.step(Step::Up, 65., 188.);
        assert_eq!(p.aot.get_played(), "3    7");
        // The fifth card extends past the last stride, up to x=408.
        p.step(Step::Down, 394., 290.);
        p.step(Step::Move, 394., 225.);
        p.step(Step::Up, 394., 145.);
        assert_eq!(p.aot.get_played(), "Q");
        assert_eq!(p.aot.get_submissions(), 3);
        assert_eq!(p.aot.get_taps(), 0);
        p.check(&[], &[]);
    }
}

#[test]
fn reserved_lift_space_cannot_start_a_drag_and_keyboard_activation_still_works() {
    let mut p = Pair::hand(ScrollGestureKind::MouseControl);
    p.step(Step::Down, 63., 198.);
    p.step(Step::Move, 281., 198.);
    p.step(Step::Up, 281., 198.);
    p.check(&[], &[]);
    fn toggle<C: Component>(app: C) -> xrack_testing::UiDriver<C> {
        let mut ui = xrack_testing::UiDriver::headless(app, Size::new(790., 486.));
        ui.tab();
        assert!(ui.activate(xrack_layout::ActivationKey::Space));
        ui
    }
    let aot = toggle(p.aot);
    let live = toggle(p.live);
    assert_eq!(aot.component().get_selected_count(), 1);
    assert_eq!(
        live.component().get("selected-count").unwrap(),
        1_i64.into()
    );
}

#[test]
fn cancellation_is_reversible_and_an_old_release_cannot_play_a_new_deal() {
    let mut p = Pair::hand(ScrollGestureKind::Touch);
    p.step(Step::Down, 65., 290.);
    p.step(Step::Up, 65., 290.);
    p.step(Step::Down, 260., 290.);
    p.step(Step::Move, 260., 180.);
    p.check(&[3], &[0]);
    p.step(Step::Up, 260., 249.);
    p.check(&[0], &[0]);
    p.step(Step::Down, 125., 290.);
    p.step(Step::Move, 850., 290.);
    assert_eq!(p.aot.get_last(), 9);
    p.step(Step::Cancel, 850., 290.);
    p.check(&[0], &[0]);
    p.step(Step::Down, 260., 290.);
    p.step(Step::Move, 260., 150.);
    p.aot.invoke_cancel_drag();
    p.live.invoke("cancel-drag", &[]).unwrap();
    p.step(Step::Up, 260., 150.);
    assert_eq!(p.aot.get_cancelled(), 3);
    for captured in [true, false] {
        p.step(Step::Down, 260., 290.);
        if captured {
            p.step(Step::Move, 260., 175.);
        }
        p.aot.invoke_reset();
        p.live.invoke("reset", &[]).unwrap();
        p.step(Step::Up, 260., 134.);
        p.check(&[], &[]);
    }
    assert_eq!(p.aot.get_cancelled(), 4);
    assert_eq!(p.aot.get_remaining(), 10);
    assert_eq!(p.aot.get_submissions(), 0);
}

impl Pair<GestureProbe> {
    fn probe(kind: ScrollGestureKind) -> Self {
        Self::new(
            GestureProbe::new(),
            "gesture-probe.xr",
            include_str!("gesture-probe.xr"),
            "GestureProbe",
            kind,
            Size::new(320., 200.),
        )
    }
    fn counts(&self, inner: i64, outer: i64) {
        assert_eq!((self.aot.get_inner(), self.aot.get_outer()), (inner, outer));
        assert_eq!(self.live.get("inner").unwrap(), inner.into());
        assert_eq!(self.live.get("outer").unwrap(), outer.into());
    }
}

#[test]
fn priority_only_breaks_ties_between_eligible_swipes_and_leaves_scroll_available() {
    for kind in [ScrollGestureKind::Touch, ScrollGestureKind::MouseControl] {
        let mut p = Pair::probe(kind);
        p.step(Step::Down, 20., 110.);
        p.aot.set_outer_priority(10);
        p.live.set("outer-priority", 10_i64.into()).unwrap();
        p.step(Step::Up, 148., 110.);
        p.counts(1, 0);
        p.step(Step::Down, 20., 110.);
        p.step(Step::Up, 140., 110.);
        p.counts(1, 1);
        p.step(Step::Down, 140., 110.);
        p.step(Step::Up, 20., 110.);
        p.counts(2, 1);
        // Gaps do not arm a range.
        p.step(Step::Down, 111., 110.);
        p.step(Step::Up, 20., 110.);
        p.counts(2, 1);
        p.step(Step::Down, 140., 110.);
        p.step(Step::Move, 70., 110.);
        p.aot.set_revision(1);
        p.live.set("revision", 1_i64.into()).unwrap();
        p.step(Step::Refresh, 70., 110.);
        p.step(Step::Up, 35., 110.);
        assert_eq!(p.aot.get_cancellations(), 1);
        assert_eq!(p.live.get("cancellations").unwrap(), 1_i64.into());
        p.step(Step::Down, 140., 110.);
        p.step(Step::Move, 70., 110.);
        p.aot.set_interactive(false);
        p.live.set("interactive", false.into()).unwrap();
        p.step(Step::Refresh, 70., 110.);
        p.step(Step::Up, 35., 110.);
        assert_eq!(p.aot.get_cancellations(), 2);
        assert_eq!(p.live.get("cancellations").unwrap(), 2_i64.into());
        p.aot.set_interactive(true);
        p.live.set("interactive", true.into()).unwrap();
        p.step(Step::Down, 140., 150.);
        p.step(Step::Move, 141., 34.);
        fn frame(input: &Interaction, ui: &impl Component, size: Size) -> f32 {
            let (_, layout) =
                prepare_scene_with_input(ui, ui.render_shared(), size, &mut FixedText, input);
            layout.children[0]
                .scroll_on(xrack_runtime::Orientation::Vertical)
                .unwrap()
                .offset
        }
        let offset = frame(&p.inputs[0], &p.aot, p.size);
        assert!(offset > 0.);
        assert_eq!(frame(&p.inputs[1], &p.live, p.size), offset);
        p.step(Step::Up, 141., 32.);
        p.counts(2, 1);
    }
}
