//! The same inputs are delivered to generated Rust, a live interpreted
//! component and a Rust view with explicit two-way State links.
use xrack::ui::{
    App, Button, ComboBox, DelayButton, DoubleSpinBox, Expander, GroupBox, PageIndicator,
    RangeSlider, SearchField, Slider, SpinBox, State, Switch, Text, Window, app,
};
use xrack::{Component, ControlAction as Action, Node, RangeAction, SpinAction};

fn native() -> App {
    let amount = State::new(1.25);
    let increment = State::new(0.25);
    let score = State::new(3i64);
    let low = State::new(20.);
    let high = State::new(80.);
    let gain = State::new(10.);
    let active = State::new(false);
    let folded = State::new(false);
    let enabled = State::new(true);
    let confirmed = State::new(false);
    let delay = State::new(250i64);
    let page = State::new(1i64);
    let interactive = State::new(true);
    let query = State::new(String::new());
    let selection = State::new(0i64);
    let draft = State::new("red".to_owned());
    let trace = State::new(String::new());
    app(move || {
        let note = |ch| {
            let trace = trace.clone();
            move |correct: bool| trace.update(|s| s.push(if correct { ch } else { '!' }))
        };
        let decimal = amount.clone();
        let integer = score.clone();
        let (lo, hi, level) = (low.clone(), high.clone(), gain.clone());
        let (on, armed, current) = (active.clone(), confirmed.clone(), page.clone());
        let (step, hold, allow) = (increment.clone(), delay.clone(), interactive.clone());
        let (selected, accepted) = (draft.clone(), draft.clone());
        let (d, i, c, r, s, u) = (
            note('D'),
            note('I'),
            note('C'),
            note('R'),
            note('S'),
            note('U'),
        );
        Window::new()
            .child(
                DoubleSpinBox::new()
                    .link_value(&amount)
                    .decimals(2)
                    .minimum(-2.)
                    .maximum(4.)
                    .step_size(&increment)
                    .on_edited(move |n| d(n == decimal.get())),
            )
            .child(
                SpinBox::new()
                    .link_value(&score)
                    .step_size(2)
                    .on_edited(move |n| i(n == integer.get())),
            )
            .child(
                RangeSlider::new()
                    .link_lower_value(&low)
                    .link_upper_value(&high)
                    .on_changed(move |lower, upper| {
                        c(lower == 40. && upper == 80.);
                        lo.set(32.);
                        hi.set(76.);
                    })
                    .on_released(move |lower, upper| r(lower == 32. && upper == 76.)),
            )
            .child(
                Slider::new()
                    .link_value(&gain)
                    .on_changed(move |n| {
                        s(n == 50.);
                        level.set(25.);
                    })
                    .on_released(move |n| u(n == 25.)),
            )
            .child(
                Switch::new()
                    .link_checked(&active)
                    .on_toggled(trace.action(move |t| t.push(if on.get() { 'T' } else { '!' }))),
            )
            .child(
                Expander::new()
                    .link_expanded(&folded)
                    .on_expanded_changed(trace.handler(|t, v| t.push(if v { 'E' } else { 'e' }))),
            )
            .child(
                GroupBox::new()
                    .checkable(true)
                    .link_checked(&enabled)
                    .on_toggled(trace.handler(|t, v| t.push(if v { 'g' } else { 'G' }))),
            )
            .child(
                DelayButton::new()
                    .link_checked(&confirmed)
                    .delay(&delay)
                    .on_activated(
                        trace.action(move |t| t.push(if armed.get() { 'H' } else { '!' })),
                    ),
            )
            .child(
                PageIndicator::new()
                    .link_current_index(&page)
                    .count(4)
                    .interactive(&interactive)
                    .on_changed(
                        trace.handler(move |t, n| {
                            t.push(if n == current.get() { 'P' } else { '!' })
                        }),
                    ),
            )
            .child(
                SearchField::new()
                    .link_text(&query)
                    .live(true)
                    .on_edited(trace.handler(|t, _| t.push('Q')))
                    .on_accepted(trace.handler(|t, _| t.push('A')))
                    .on_search_triggered(trace.handler(|t, _| t.push('L'))),
            )
            .child(
                ComboBox::new()
                    .model(vec!["red".into(), "blue".into()])
                    .link_current_index(&selection)
                    .editable(true)
                    .link_edit_text(&draft)
                    .on_selected(
                        trace.handler(move |t, v| {
                            t.push(if v == selected.get() { 'B' } else { '!' })
                        }),
                    )
                    .on_accepted(
                        trace.handler(move |t, v| {
                            t.push(if v == accepted.get() { 'F' } else { '!' })
                        }),
                    ),
            )
            .child(Button::new().on_clicked(move || {
                step.set(0.5);
                hold.set(600);
                allow.set(false);
            }))
            .child(Text::new().id("audit").text(&trace))
    })
}

fn log(scene: &Node) -> &str {
    scene
        .find("audit")
        .unwrap_or_else(|| panic!("missing audit label in control fixture"))
        .text("text")
        .unwrap_or_default()
}

fn exercise(ui: &mut dyn Component) {
    let first = ui.render();
    assert!(ui.control_at(&first, &[0], Action::Spin(SpinAction::Increase)));
    let scene = ui.render();
    assert_eq!(scene.children[0].number("value"), Some(1.5));
    assert_eq!(first.children[0].number("value"), Some(1.25));
    assert!(ui.control_at(&scene, &[1], Action::Spin(SpinAction::Increase)));
    let scene = ui.render();
    assert_eq!(scene.children[1].int("value"), Some(5));
    assert_eq!(log(&scene), "DI");
    assert!(!ui.control_at(
        &scene,
        &[1],
        Action::Spin(SpinAction::CommitIfCurrent {
            original: 3,
            value: 7
        })
    ));
    assert!(!ui.control_at(&scene, &[0], Action::DelayButton(true)));

    assert!(ui.adjust_range_at(&scene, &[2, 0], RangeAction::CommitFraction(0.4)));
    let scene = ui.render();
    assert_eq!(log(&scene), "DICR");
    assert!(ui.adjust_range_at(&scene, &[3], RangeAction::CommitFraction(0.5)));
    let scene = ui.render();
    assert_eq!(log(&scene), "DICRSU");

    assert!(ui.control_at(&scene, &[4], Action::SetSwitch(true)));
    let scene = ui.render();
    assert!(!ui.control_at(&scene, &[4], Action::SetSwitch(true)));
    assert!(!ui.dispatch_at(&scene, &[5], "expanded-changed"));
    assert!(ui.dispatch_at(&scene, &[5], "clicked"));
    let scene = ui.render();
    assert!(!ui.control_at(&scene, &[5], Action::Expander(true)));
    assert!(ui.control_at(&scene, &[5], Action::Expander(false)));
    let scene = ui.render();
    assert!(ui.dispatch_at(&scene, &[6], "clicked"));
    let scene = ui.render();
    assert_eq!(log(&scene), "DICRSUTEeG");
    assert!(ui.control_at(&scene, &[7], Action::DelayButton(true)));
    let scene = ui.render();
    assert!(!ui.control_at(&scene, &[7], Action::DelayButton(true)));
    assert!(ui.control_at(&scene, &[7], Action::DelayButton(false)));
    let scene = ui.render();
    assert!(ui.control_at(&scene, &[8], Action::Select(2)));
    let scene = ui.render();
    assert!(!ui.control_at(&scene, &[8], Action::Select(2)));
    assert!(!ui.control_at(&scene, &[8], Action::Select(4)));
    assert_eq!(log(&scene), "DICRSUTEeGHP");

    assert!(ui.edit_at(&scene, &[9], "text".into()));
    let scene = ui.render();
    assert!(ui.control_at(&scene, &[9], Action::SubmitSearch));
    let scene = ui.render();
    assert_eq!(log(&scene), "DICRSUTEeGHPQLAL");
    assert!(ui.control_at(&scene, &[10], Action::Select(1)));
    let scene = ui.render();
    assert!(ui.edit_at(&scene, &[10], "red".into()));
    let scene = ui.render();
    assert!(ui.control_at(&scene, &[10], Action::AcceptComboText));
    let saved = ui.render();
    assert_eq!(log(&saved), "DICRSUTEeGHPQLALBF");

    assert!(ui.dispatch_at(&saved, &[11], "clicked"));
    assert!(!ui.control_at(&saved, &[0], Action::Spin(SpinAction::Increase)));
    assert!(!ui.control_at(&saved, &[7], Action::DelayButton(true)));
    assert!(!ui.control_at(&saved, &[8], Action::Select(3)));
    let current = ui.render();
    assert_eq!(log(&current), log(&saved));
    assert!(ui.control_at(&current, &[0], Action::Spin(SpinAction::Increase)));
    assert_eq!(ui.render().children[0].number("value"), Some(2.0));
    assert_eq!(log(&first), "");
}

#[test]
fn aot_controls() {
    exercise(&mut host_behavior_ui::BehaviorProbe::new());
}

#[test]
fn interpreted_controls() {
    let doc = xrack_compiler::parse(include_str!("behavior.xr")).unwrap();
    let ir = xrack_compiler::lower(&doc, "behavior.xr").unwrap();
    let program = xrack_interpreter::Program::from_module(&ir).unwrap();
    exercise(&mut program.create("BehaviorProbe").unwrap());
}

#[test]
fn native_controls() {
    exercise(&mut native());
}

fn native_typed() -> Result<App, &'static str> {
    use xrack::ui::{
        Calendar, Dialog, SwipeContent, SwipeDelegate, SwipeLeft, TimePicker, Tumbler,
    };
    use xrack::{Date, SwipeSide, Time};
    let appointment = State::new(Time::new(7, 24, 0).ok_or("invalid appointment time")?);
    let day = State::new(Date::new(2024, 2, 29).ok_or("invalid leap day")?);
    let month = State::new(Date::new(2024, 2, 1).ok_or("invalid initial month")?);
    let wheel = State::new(0i64);
    let revealed = State::new(SwipeSide::Closed);
    let query = State::new(String::new());
    let live = State::new(true);
    let showing = State::new(true);
    let trace = State::new(String::new());
    let note =
        State::new(xrack::StyledText::from_markdown("Seed").map_err(|_| "invalid initial note")?);
    Ok(app(move || {
        let current_month = month.clone();
        let live_control = live.clone();
        let (applied, accepted) = (showing.clone(), showing.clone());
        Window::new()
            .child(TimePicker::new().link_time(&appointment).on_changed(
                trace.handler(|s, t: Time| s.push(if t.hour == 8 { 'T' } else { '!' })),
            ))
            .child(
                Calendar::new()
                    .link_date(&day)
                    .link_display_month(&month)
                    .on_changed(trace.handler(move |s, value: Date| {
                        s.push(if current_month.get().month == value.month {
                            'C'
                        } else {
                            '!'
                        })
                    }))
                    .on_month_changed(
                        trace.handler(|s, d: Date| s.push(if d.month == 3 { 'M' } else { '!' })),
                    ),
            )
            .child(
                Tumbler::new()
                    .model(vec!["red".into(), "green".into(), "blue".into()])
                    .link_current_index(&wheel)
                    .on_changed(trace.handler(|s, i| s.push(if i == 2 { 'W' } else { '!' }))),
            )
            .child(
                SearchField::new()
                    .link_text(&query)
                    .live(&live)
                    .on_edited(trace.handler(move |s, _| {
                        s.push('Q');
                        live_control.set(false);
                    }))
                    .on_search_triggered(trace.handler(|s, _| s.push('!'))),
            )
            .child(
                SwipeDelegate::new()
                    .link_open_side(&revealed)
                    .full_swipe_left(true)
                    .on_changed(
                        trace.handler(|s, side| {
                            s.push(if side == SwipeSide::Left { 'S' } else { '!' })
                        }),
                    )
                    .on_full_swiped(trace.handler(|s, _| s.push('F')))
                    .child(
                        SwipeLeft::new()
                            .width(xrack::ui::px(48))
                            .child(Button::new().text("Pin")),
                    )
                    .child(SwipeContent::new().child(Text::new().text("Row"))),
            )
            .child(
                Dialog::new()
                    .link_open(&showing)
                    .on_applied(
                        trace.action(move |s| s.push(if applied.get() { 'P' } else { '!' })),
                    )
                    .on_accepted(
                        trace.action(move |s| s.push(if accepted.get() { '!' } else { 'A' })),
                    ),
            )
            .child(Text::new().id("audit").text(&trace))
            .child(
                xrack::ui::TextArea::new()
                    .link_styled_content(&note)
                    .on_styled_edited(trace.handler(|s, _| s.push('R')))
                    .on_edited(trace.handler(|s, _| s.push('E'))),
            )
    }))
}

fn exercise_typed(ui: &mut dyn Component) -> Result<(), &'static str> {
    use xrack::{CalendarAction, Date, DialogCommand, DialogRole, SwipeSide, Tumbler};
    let scene = ui.render();
    let hours = Tumbler::from_node(scene.at_path(&[0, 0]).ok_or("missing hour tumbler")?);
    assert!(ui.control_at(&scene, &[0, 0], hours.select(8).ok_or("missing hour 8")?));
    assert!(!ui.control_at(&scene, &[0, 0], hours.select(9).ok_or("missing hour 9")?));
    let scene = ui.render();
    assert_eq!(log(&scene), "T");
    let date = Date::new(2024, 3, 9).ok_or("invalid selected date")?;
    assert!(ui.control_at(&scene, &[1], Action::Calendar(CalendarAction::Select(date))));
    assert!(!ui.control_at(&scene, &[1], Action::Calendar(CalendarAction::Select(date))));
    let scene = ui.render();
    assert_eq!(log(&scene), "TCM");
    let row = Tumbler::from_node(scene.at_path(&[2]).ok_or("missing row tumbler")?)
        .select(2)
        .ok_or("missing tumbler row 2")?;
    assert!(ui.control_at(&scene, &[2], row));
    let scene = ui.render();
    assert_eq!(log(&scene), "TCMW");
    assert!(ui.edit_at(&scene, &[3], "stop".into()));
    let scene = ui.render();
    assert_eq!(log(&scene), "TCMWQ");
    assert!(!ui.control_at(&scene, &[4], Action::SwipeDelegate(SwipeSide::Right)));
    assert!(ui.control_at(&scene, &[4], Action::SwipeDelegate(SwipeSide::Left)));
    let scene = ui.render();
    assert!(ui.control_at(
        &scene,
        &[4],
        Action::FullSwipe {
            side: SwipeSide::Left,
            from: SwipeSide::Left
        }
    ));
    let scene = ui.render();
    assert_eq!(log(&scene), "TCMWQSF");
    assert!(ui.control_at(&scene, &[5], Action::DialogCommand(DialogCommand::Apply)));
    let scene = ui.render();
    assert!(ui.control_at(&scene, &[5], Action::Dialog(DialogRole::Accept)));
    assert!(!ui.control_at(&scene, &[5], Action::Dialog(DialogRole::Accept)));
    let original = ui.render();
    assert_eq!(log(&original), "TCMWQSFPA");

    use xrack::{RoutedEvent, StyledText};
    let strong = StyledText::from_markdown("**Seed**").map_err(|_| "invalid formatted note")?;
    assert_eq!(
        original.children[7]
            .editable_styled_text()
            .ok_or("missing editable note")?
            .text(),
        strong.text()
    );
    assert!(RoutedEvent::EditStyled(&strong).deliver_input(ui, &original, &[7]));
    let formatted = ui.render();
    assert_eq!(log(&formatted), "TCMWQSFPAR");
    let changed = StyledText::from_markdown("New").map_err(|_| "invalid updated note")?;
    // Equal visible text cannot make a stale edit valid after a formatting change.
    assert!(!RoutedEvent::EditStyled(&changed).deliver_input(ui, &original, &[7]));
    assert!(RoutedEvent::EditStyled(&changed).deliver_input(ui, &formatted, &[7]));
    let scene = ui.render();
    assert_eq!(scene.children[7].editable_styled_text(), Some(&changed));
    assert_eq!(log(&scene), "TCMWQSFPARRE");
    Ok(())
}

#[test]
fn typed_notifications_in_all_three_hosts() -> Result<(), &'static str> {
    let doc = xrack_compiler::parse(include_str!("behavior.xr")).unwrap();
    let ir = xrack_compiler::lower(&doc, "behavior.xr").unwrap();
    let program = xrack_interpreter::Program::from_module(&ir).unwrap();
    exercise_typed(&mut host_behavior_ui::TypedControls::new())?;
    exercise_typed(&mut program.create("TypedControls").unwrap())?;
    exercise_typed(&mut native_typed()?)
}

mod property_scenes;

#[test]
fn prepared_inputs_geometry_and_hits_match_in_three_hosts() {
    use xrack::layout::{FrameCache, Interaction, Point, Size, TextMeasurer, layout_with_input};
    use xrack::{Color, Dimension, Length, PropertyId as Id};
    struct Metrics;
    impl TextMeasurer for Metrics {
        fn measure(&mut self, text: &str, size: f32, width: f32) -> Size {
            Size::new((text.len() as f32 * size * 0.5).min(width), size)
        }
    }
    let size = Size::new(320., 160.);
    let input = Interaction::default();
    for frames in property_scenes::snapshots() {
        let mut cache = FrameCache::default();
        for (index, scene) in frames.iter().chain([&frames[0]]).enumerate() {
            let shifted = matches!(index, 1 | 2);
            let selected = matches!(index, 2 | 3);
            let x = if shifted { 48. } else { 8. };
            let panel = &scene.children[0];
            use xrack::fields;
            assert_eq!(
                panel.field(fields::rectangle::X),
                Some(Dimension::Absolute(Length(x)))
            );
            assert_eq!(panel.field(fields::rectangle::OPACITY), Some(0.75));
            assert_eq!(
                scene.children[1].field(fields::label::TEXT),
                Some(if selected { "Readyblue" } else { "Ready" })
            );
            assert_eq!(
                scene.children[2].field(fields::combo_box::EDITABLE),
                Some(true)
            );
            assert_eq!(scene.children[3].field(fields::button::TEXT), Some("Move"));
            assert_eq!(panel.geometry().x, Dimension::Absolute(Length(x)));
            assert_eq!(panel.common_properties().opacity, 0.75);
            assert!(panel.properties.contains_key(Id::OPACITY));
            let paint = panel.rectangle_properties().unwrap();
            assert_eq!(
                paint.background.as_ref().and_then(|fill| fill.color()),
                Some(Color(if shifted { 0x1264caff } else { 0xca4612ff }))
            );
            let label = scene.children[1].text_properties().unwrap();
            assert_eq!(
                label.color,
                Some(Color(if shifted { 0x1545acff } else { 0x121822ff }))
            );
            assert_eq!(
                label.text.as_str(),
                Some(if selected { "Readyblue" } else { "Ready" })
            );
            let combo = scene.children[2].combo_box_properties().unwrap();
            assert!(combo.editable);
            assert_eq!(combo.selected_index(), Some(usize::from(selected)));
            assert_eq!(combo.current_text(), if selected { "blue" } else { "red" });
            let frame = cache.prepare(scene.clone(), size, &input, |root| {
                let layout = layout_with_input(&root, size, &mut Metrics, &input);
                (root, layout)
            });
            let fresh = layout_with_input(scene, size, &mut Metrics, &input);
            for path in [[0], [1], [2], [3]] {
                let item = frame.item_at(&path).unwrap();
                assert_eq!(item.layout.bounds, fresh.at_path(&path).unwrap().bounds);
                assert_eq!(item.node.kind, scene.at_path(&path).unwrap().kind);
            }
            let item = frame.item_at(&[0]).unwrap();
            assert!(item.contains_window(Point {
                x: x as f32 + 2.,
                y: 10.
            }));
            assert!(!item.contains_window(Point {
                x: if shifted { 10. } else { 50. },
                y: 10.
            }));
        }
    }
}
