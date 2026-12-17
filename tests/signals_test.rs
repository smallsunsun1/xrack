#![cfg(test)]

use std::{cell::RefCell, rc::Rc};
use xrack_interpreter::{Program, ReloadableInstance};
use xrack_runtime::Value;

const SOURCE: &str = include_str!("signals.xr");

fn program(source: &str, optimize: bool) -> Program {
    let module =
        xrack_compiler::mlir::lower_module(&xrack_compiler::parse(source).unwrap(), "signals.xr")
            .unwrap();
    if optimize {
        Program::from_module(&module.optimize().unwrap()).unwrap()
    } else {
        Program::from_module(&module).unwrap()
    }
}

#[test]
fn ordered_inline_and_independent_listeners_with_early_returns() {
    let mut ui = signals_ui::Arena::new();
    let events = Rc::new(RefCell::new(Vec::new()));
    let log = events.clone();
    let weak = ui.as_weak();
    let connection = ui.scored().connect(move |(name, points)| {
        log.borrow_mut()
            .push((name.clone(), *points, weak.upgrade().unwrap().get_log()));
    });
    ui.invoke_attack(3);
    let first = "A7B7CplayerD3E3";
    assert_eq!(
        *events.borrow(),
        [("player".to_string(), 3, first.to_string())]
    );
    assert_eq!(ui.get_log(), format!("{first}."));
    connection.disconnect();
    ui.invoke_attack(7);
    assert_eq!(ui.get_log(), format!("{first}.A0B0CplayerD7E7!."));
    assert_eq!(events.borrow().len(), 1);
    for optimize in [false, true] {
        let interpreted = program(SOURCE, optimize).create("Arena").unwrap();
        assert!(
            interpreted
                .invoke("scored", &[Value::String("player".into()), Value::Int(1)])
                .is_err()
        );
        assert!(interpreted.on("scored", Rc::new(|_| Ok(None))).is_err());
        assert!(interpreted.signal("attack").is_err());
        let seen = Rc::new(RefCell::new(Vec::new()));
        let record = seen.clone();
        let guard = interpreted
            .connect("scored", move |args| {
                record.borrow_mut().push(args.to_vec())
            })
            .unwrap();
        interpreted.invoke("attack", &[3.into()]).unwrap();
        assert_eq!(
            *seen.borrow(),
            [vec![Value::String("player".into()), Value::Int(3)]]
        );
        drop(guard);
        interpreted.invoke("attack", &[7.into()]).unwrap();
        assert_eq!(seen.borrow().len(), 1);
        assert_eq!(interpreted.get("log").unwrap(), Value::String(ui.get_log()));
    }
}

#[test]
fn reload_preserves_connections_once_and_rejects_changed_payloads() {
    let initial = program(SOURCE, false);
    let old = initial.create("Vitals").unwrap();
    let host = ReloadableInstance::new(old.clone());
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = events.clone();
    let connection = host
        .connect("damaged", move |args| seen.borrow_mut().push(args.to_vec()))
        .unwrap();
    old.invoke("hit", &[2.into()]).unwrap();
    let updated = program(&SOURCE.replace("hp: 10", "hp: 20"), true);
    host.reload(&updated).unwrap();
    old.invoke("hit", &[1.into()]).unwrap();
    host.current().invoke("hit", &[2.into()]).unwrap();
    assert_eq!(events.borrow().len(), 2);
    for (original, replacement) in [
        ("Normal, Critical", "Normal, Dodged, Critical"),
        ("callback allowed", "pure callback allowed"),
        (
            "callback allowed(amount: int) -> bool =>",
            "public function allowed(amount: int) -> bool",
        ),
    ] {
        assert!(SOURCE.contains(original));
        let incompatible = program(&SOURCE.replace(original, replacement), false);
        assert!(host.reload(&incompatible).is_err(), "{replacement}");
    }
    host.current().invoke("hit", &[3.into()]).unwrap();
    assert_eq!(events.borrow().len(), 3);
    assert!(connection.is_connected());
    drop(host);
    assert!(!connection.is_connected());
}

#[test]
fn a_generated_host_checks_only_the_contract_it_compiled() {
    let host = program(SOURCE, true);
    let extended = SOURCE
        .replace(
            "out property <int> hp:",
            "in property <bool> expanded; out property <int> hp:",
        )
        .replace(
            "out property <string> log;",
            "in property <int> other; out property <string> log;",
        );
    let next = program(&extended, true);
    let required = host.host_interface();
    required
        .check_live_component(next.host_interface(), "Vitals")
        .unwrap();
    assert!(!required.compatible_component(next.host_interface(), "Vitals"));
    for (from, to, detail) in [
        ("Normal, Critical", "Normal, Dodged, Critical", "HitKind"),
        (
            "callback allowed",
            "pure callback allowed",
            "callback allowed",
        ),
        (
            "signal retired();",
            "signal retired(); signal extra();",
            "signal extra",
        ),
        (
            "out property <int> hp:",
            "in-out property <int> hp:",
            "property hp",
        ),
    ] {
        let candidate = program(&extended.replace(from, to), false);
        let error = required
            .check_live_component(candidate.host_interface(), "Vitals")
            .unwrap_err();
        assert!(error.contains(detail), "{error}");
    }
    let other = program(
        &SOURCE.replace(
            "out property <string> log;",
            "in property <bool> new-field; out property <string> log;",
        ),
        false,
    );
    assert!(required.compatible_component(other.host_interface(), "Vitals"));
    // Another component's own generated host still needs all of its original members.
    let incomplete = program(
        &SOURCE.replace(
            "out property <string> log;",
            "private property <string> log;",
        ),
        true,
    );
    assert!(
        required
            .check_live_component(incomplete.host_interface(), "Arena")
            .is_err()
    );
}

#[test]
fn generated_aot_and_live_bindings_share_typed_payloads() {
    macro_rules! check {
        ($module:ident, $ui:expr) => {{
            use $module::{HitKind, HitReport, HitState};
            let mut ui = $ui;
            let events = Rc::new(RefCell::new(Vec::new()));
            let seen = events.clone();
            let _damage = ui
                .damaged()
                .connect(move |report: &HitReport| seen.borrow_mut().push(report.clone()));
            let _history = ui
                .history()
                .connect(|rows| assert_eq!(rows[0].remaining.hp, 0));
            let done = Rc::new(std::cell::Cell::new(false));
            let mark = done.clone();
            let _retired = ui.retired().connect(move |()| mark.set(true));
            ui.on_allowed(|value| value == 10);
            ui.invoke_hit(2);
            assert!(events.borrow().is_empty());
            ui.invoke_hit(10);
            assert!(done.get());
            assert_eq!(events.borrow()[0].kind, HitKind::Critical(10));
            assert_eq!(
                events.borrow()[0].remaining.tags.snapshot_untracked(),
                ["damage", "hit"]
            );
            let blocked = HitReport {
                source: "bot".into(),
                kind: HitKind::Blocked {
                    reason: "shield".into(),
                },
                remaining: HitState {
                    hp: 4,
                    tags: vec!["shield".to_owned()].into(),
                },
            };
            let published = ui.invoke_publish(blocked.clone());
            for report in [&published, &events.borrow()[1]] {
                assert_eq!(report.source, blocked.source);
                assert_eq!(report.kind, blocked.kind);
                assert_eq!(report.remaining.hp, 4);
                assert_eq!(report.remaining.tags.snapshot_untracked(), ["shield"]);
            }
        }};
    }
    check!(signals_ui, signals_ui::Vitals::new());
    check!(signals_live, signals_live::Vitals::try_new().unwrap());
}

#[test]
fn rejects_wrong_payloads_and_external_emission() {
    for (body, expected) in [
        (
            "mounted => { c.hit.emit(1); }",
            "only the declaring component",
        ),
        ("mounted => { root.tick.emit(true); }", "expected int"),
        ("mounted => { root.tick.emit(); }", "expects 1"),
        ("mounted => { root.tick(1); }", "emit"),
        ("private pure function f() { root.tick.emit(1); }", "pure"),
        ("on c.click(x) => {}", "requires a declared signal"),
        ("on c.hit() => {}", "expects 1"),
        ("callback relay <-> c.hit;", "only callbacks"),
        ("on missing.hit(x) => {}", "signal source"),
    ] {
        let source = format!(
            "component Actor inherits Object {{ signal hit(amount: int); callback click(x: int); }} component Test inherits Window {{ signal tick(value: int); c := Actor {{}} {body} }}"
        );
        let error = xrack_compiler::compile(&source, "bad.xr")
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains(expected), "{body}: {error}");
    }
}

#[test]
fn rust_sources_deliver_to_weak_component_slots_until_the_owner_is_gone() {
    let trigger = xrack_runtime::Signal::<i64>::new();
    let ui = signals_ui::Vitals::new();
    let link = trigger
        .receiver()
        .connect_component(ui.as_weak(), |ui, value| {
            ui.invoke_hit(*value);
        });
    trigger.emit(&4).unwrap();
    assert_eq!(ui.get_hp(), 6);
    drop(ui);
    assert!(!link.is_connected());
    trigger.emit(&4).unwrap();
    assert_eq!(trigger.listener_count(), 0);
}

#[test]
fn signals_are_distinct_from_callbacks_and_old_member_names_remain_legal() {
    let instance = program(SOURCE, false).create("Vitals").unwrap();
    assert!(
        instance
            .signals()
            .any(|(name, params)| name == "damaged" && params.len() == 1)
    );
    assert!(!instance.callbacks().any(|(name, _, _)| name == "damaged"));
    let source = r#"export component Compatible inherits Object {
        callback signal(v: int) -> int => { v }
        public function emit() -> int { root.signal(8) }
        public function run() -> int { root.emit() }
    }"#;
    let instance = program(source, true).create("Compatible").unwrap();
    assert_eq!(instance.invoke("run", &[]).unwrap(), Some(Value::Int(8)));
}

#[test]
fn verifier_rejects_forged_dispatch_and_incompatible_signal_markers() {
    use xrack_compiler::mlir::Module;
    let source = r#"export component Source inherits Object {
        signal fired(x: int);
        callback notify(x: int);
        public function run() {
            root.fired.emit(2);
            root.notify(3);
        }
    }"#;
    let module =
        xrack_compiler::mlir::lower_module(&xrack_compiler::parse(source).unwrap(), "emit.xr")
            .unwrap();
    let raw = module.to_mlir();
    assert!(raw.contains("\"xr.emit\""));
    for invalid in [
        raw.replace("\"xr.emit\"", "\"xr.invoke\""),
        raw.replace("\"xr.invoke\"", "\"xr.emit\""),
        raw.replace("xr.signal = \"true\"", "xr.signal = \"false\""),
    ] {
        assert_ne!(invalid, raw);
        assert!(
            Module::parse(&invalid)
                .and_then(|module| module.verify())
                .is_err()
        );
    }
}

#[test]
fn a_listener_can_disconnect_a_later_slot_and_reemit_through_a_method() {
    let mut ui = signals_ui::Vitals::new();
    let weak = ui.as_weak();
    let count = Rc::new(std::cell::Cell::new(0));
    let n = count.clone();
    let next = Rc::new(RefCell::new(None::<xrack_runtime::Connection>));
    let remove = next.clone();
    let _guard = ui.damaged().connect(move |report| {
        n.set(n.get() + 1);
        drop(remove.borrow_mut().take());
        if n.get() == 1 {
            weak.upgrade().unwrap().invoke_publish(report.clone());
        }
    });
    next.replace(Some(ui.damaged().connect(|_| panic!("disconnected slot"))));
    ui.invoke_hit(1);
    assert_eq!(count.get(), 1);
    ui.invoke_hit(1);
    assert_eq!(count.get(), 2);
}

#[test]
fn repeated_row_listeners_follow_replacement_and_are_not_duplicated_by_remount() {
    use xrack_testing::{Size, UiDriver};
    let size = Size::new(120.0, 80.0);
    let mut native = UiDriver::headless(signals_ui::RowSignals::new(), size);
    let mut interpreted =
        UiDriver::headless(program(SOURCE, true).create("RowSignals").unwrap(), size);
    let mut trace = String::new();
    let mut sum = 0;
    for rows in [vec![4_i64], vec![9], vec![], vec![2]] {
        interpreted.update(|ui| ui.set("items", Value::IntList(rows.clone())).unwrap());
        native.update(|ui| ui.set_items(rows.clone()));
        if let [value] = rows.as_slice() {
            native.click("hit");
            interpreted.click("hit");
            trace.push_str(&format!("0:{value};"));
            sum += value;
        } else {
            assert!(native.find_path("hit").is_err());
            assert!(interpreted.find_path("hit").is_err());
        }
        assert_eq!(native.component().get_total(), sum);
        assert_eq!(native.component().get_trace(), trace);
        assert_eq!(
            interpreted.component().get("total").unwrap(),
            Value::Int(sum)
        );
        assert_eq!(
            interpreted.component().get("trace").unwrap(),
            Value::String(trace.clone())
        );
    }
}

#[test]
fn filling_children_keeps_private_functions_out_of_the_callers_scope() {
    for (listener, body) in [
        ("", "public function run() { c.publish(1); }"),
        ("", "out property <int> n <- c.hidden();"),
        ("", "on c.moved(n) => { c.publish(n); }"),
        ("moved(n) => { c.publish(n); }", ""),
    ] {
        let source = format!(
            r#"component Card inherits Rectangle {{
                signal moved(n: int);
                private function publish(n: int) {{ root.moved.emit(n); }}
                private pure function hidden() -> int {{ 1 }}
                @children
            }}
            export component App inherits Window {{
                c := Card {{ {listener} Rectangle {{}} }}
                {body}
            }}"#
        );
        let error = xrack_compiler::compile(&source, "private.xr")
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("is private"), "{source}: {error}");
    }
}

#[test]
fn composed_and_inherited_signals_keep_their_lexical_owners() {
    let mut native = signals_ui::SlottedSignals::new();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let events = seen.clone();
    let _guard = native
        .moved()
        .connect(move |value| events.borrow_mut().push(*value));
    native.invoke_run();
    assert_eq!(native.get_total(), 9);
    assert_eq!(native.get_observed(), 322);
    assert_eq!(*seen.borrow(), [2]);
    for optimized in [false, true] {
        let ui = program(SOURCE, optimized).create("SlottedSignals").unwrap();
        let events = Rc::new(RefCell::new(Vec::new()));
        let log = events.clone();
        let _guard = ui
            .connect("moved", move |args| {
                log.borrow_mut().extend_from_slice(args)
            })
            .unwrap();
        ui.invoke("run", &[]).unwrap();
        assert_eq!(ui.get("total"), Ok(Value::Int(9)));
        assert_eq!(ui.get("observed"), Ok(Value::Int(322)));
        assert_eq!(*events.borrow(), [Value::Int(2)]);
    }
}

#[test]
fn host_emission_runs_root_handlers_before_listeners_and_checks_arguments() {
    macro_rules! check {
        ($app:expr) => {{
            let mut app = $app;
            let calls = Rc::new(RefCell::new(vec![]));
            let record = calls.clone();
            let connection = app
                .scored()
                .connect(move |(name, value)| record.borrow_mut().push((name.clone(), *value)));
            app.emit_scored("host".into(), 3);
            connection.disconnect();
            app.emit_scored("again".into(), 4);
            assert_eq!(app.get_log(), "D3E3D4E4");
            assert_eq!(*calls.borrow(), [("host".to_string(), 3)]);
        }};
    }
    check!(signals_ui::Arena::new());
    check!(signals_live::Arena::try_new().unwrap());
    for optimize in [false, true] {
        let root = program(SOURCE, optimize).create("Arena").unwrap();
        assert!(root.emit_signal("attack", &[Value::Int(2)]).is_err());
        assert!(root.emit_signal("vitals.retired", &[]).is_err());
        assert!(root.emit_signal("scored", &[]).is_err());
        assert!(
            root.emit_signal("scored", &[Value::Int(1), Value::Int(2)])
                .is_err()
        );
        assert_eq!(root.get("log").unwrap(), Value::String(String::new()));
        let seen = Rc::new(RefCell::new(vec![]));
        let log = seen.clone();
        let weak = root.as_weak();
        let guard = root
            .connect("scored", move |_| {
                log.borrow_mut()
                    .push(weak.upgrade().unwrap().get("log").unwrap())
            })
            .unwrap();
        root.emit_signal("scored", &[Value::String("host".into()), Value::Int(3)])
            .unwrap();
        drop(guard);
        assert_eq!(*seen.borrow(), [Value::String("D3E3".into())]);
    }
}

#[test]
fn emit_after_reload_targets_new_root_and_preserves_the_listener() {
    let host = ReloadableInstance::new(program(SOURCE, true).create("Arena").unwrap());
    let calls = Rc::new(RefCell::new(Vec::new()));
    let record = calls.clone();
    let connection = host
        .connect("scored", move |args| {
            record.borrow_mut().push(args.to_vec())
        })
        .unwrap();
    let args = [Value::String("host".into()), Value::Int(8)];
    host.emit_signal("scored", &args).unwrap();
    assert_eq!(
        host.current().get("log").unwrap(),
        Value::String("D8E8".into())
    );
    let replacement = program(
        &SOURCE.replace("+= \"D\" + value", "+= \"X\" + value"),
        true,
    );
    host.reload(&replacement).unwrap();
    host.emit_signal("scored", &args).unwrap();
    assert!(
        matches!(host.current().get("log").unwrap(),Value::String(log) if log.ends_with("X8E8"))
    );
    assert_eq!(calls.borrow().len(), 2);
    connection.disconnect();
    host.emit_signal("scored", &args).unwrap();
    assert_eq!(calls.borrow().len(), 2);
}

#[test]
fn typed_host_send_preserves_existing_accessors_even_with_prefix_collisions() {
    macro_rules! check {
        ($ui:expr) => {{
            let mut ui = $ui;
            let called = Rc::new(std::cell::Cell::new(0));
            let counter = called.clone();
            let _one = ui.ping().connect(move |()| counter.set(counter.get() + 1));
            let counter = called.clone();
            let _two = ui
                .emit_ping()
                .connect(move |()| counter.set(counter.get() + 2));
            ui.emit_ping_();
            assert_eq!(called.get(), 1);
            ui.emit_emit_ping();
            assert_eq!(called.get(), 3);
        }};
    }
    check!(signals_ui::EmitterNames::new());
    check!(signals_live::EmitterNames::try_new().unwrap());
}
