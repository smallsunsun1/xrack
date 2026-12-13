use host_probe_aot::{HostProbe, Place, SearchRow};
use xrack_interpreter::load_mlir;
use xrack_runtime::{RecordList, RecordValue, Value};

#[test]
fn host_record_interfaces_preserve_the_same_rows_and_callbacks()
-> Result<(), Box<dyn std::error::Error>> {
    let source = include_str!("host_probe.xr");
    let compiled = xrack_compiler::compile(source, "bindings/host_probe.xr")?;
    let instance = load_mlir(&compiled.mlir)?.create("HostProbe")?;
    let mut native = HostProbe::new();
    let row = SearchRow {
        label: "XRack".into(),
        place: Place {
            name: "Shenzhen".into(),
            tags: vec!["UI".into()].into(),
        },
        score: 0.75,
    };
    native.set_rows(vec![row.clone()]);
    let place = RecordValue::new(
        "Place",
        [
            ("name".into(), Value::String("Shenzhen".into())),
            ("tags".into(), Value::StringList(vec!["UI".into()])),
        ]
        .into(),
    );
    let erased = RecordValue::new(
        "SearchRow",
        [
            ("label".into(), Value::String("XRack".into())),
            ("place".into(), Value::Record(place)),
            ("score".into(), Value::Float(0.75)),
        ]
        .into(),
    );
    instance.set(
        "rows",
        Value::RecordList(RecordList::new("SearchRow", vec![erased.clone()])),
    )?;
    assert_eq!(instance.get("count")?, Value::Int(native.get_count()));
    assert_eq!(native.invoke_echo(row.clone()), row);
    assert_eq!(
        instance.invoke("echo", &[Value::Record(erased.clone())])?,
        Some(Value::Record(erased))
    );
    Ok(())
}

#[test]
fn property_watches_switch_branches_cancel_and_leave_unused_bindings_lazy()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::Cell, rc::Rc};
    use xrack_host::PropertyObservation;
    let source = r#"
        export global Preferences {
            in-out property <bool> local: true;
            in-out property <int> fallback: 7;
            private property <int> hidden: 99;
        }
        export component DraftEditor inherits Window {
            in-out property <int> draft: 2;
            out property <int> selected <- Preferences.local ? root.draft : Preferences.fallback;
            pure callback expensive() -> int;
            out property <int> unused <- root.expensive();
        }
    "#;
    let program = load_mlir(&xrack_compiler::compile(source, "watch.xr")?.mlir)?;
    let page = program.create("DraftEditor")?;
    let calls = Rc::new(Cell::new(0));
    let seen = calls.clone();
    page.on(
        "expensive",
        Rc::new(move |_| {
            seen.set(seen.get() + 1);
            Ok(Some(Value::Int(123)))
        }),
    )?;
    let preferences = page.global("Preferences")?;
    for key in [
        "missing",
        "Preferences.hidden",
        "DraftEditor.draft",
        "expensive",
    ] {
        assert!(
            PropertyObservation::new(&page, key, || {}).is_err(),
            "{key}"
        );
    }
    let wakes = Rc::new(Cell::new(0));
    let queued = wakes.clone();
    let watch = PropertyObservation::new(&page, "selected", move || queued.set(queued.get() + 1))?;
    let globals = Rc::new(Cell::new(0));
    let queued = globals.clone();
    let global = PropertyObservation::new(&page, "Preferences.fallback", move || {
        queued.set(queued.get() + 1)
    })?;
    assert_eq!(watch.read()?, Value::Int(2));
    assert_eq!(global.read()?, Value::Int(7));
    preferences.set("fallback", 9.into())?;
    assert_eq!((wakes.get(), globals.get()), (0, 1));
    page.set("draft", 4.into())?;
    page.set("draft", 8.into())?;
    preferences.set("local", Value::Bool(false))?;
    assert_eq!(wakes.get(), 1);
    assert_eq!(watch.read()?, Value::Int(9));
    assert_eq!(global.read()?, Value::Int(9));
    page.set("draft", 10.into())?;
    assert_eq!(wakes.get(), 1);
    drop(global);
    preferences.set("fallback", 12.into())?;
    assert_eq!((wakes.get(), globals.get()), (2, 1));
    assert_eq!(watch.read()?, Value::Int(12));
    assert_eq!(calls.get(), 0);
    drop(preferences);
    drop(page);
    assert!(watch.read().is_err());
    Ok(())
}

#[test]
fn typed_and_interpreted_property_observers_agree_on_list_mutations()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::Cell, rc::Rc};
    let compiled = xrack_compiler::compile(include_str!("host_probe.xr"), "host_probe.xr")?;
    let dynamic = load_mlir(&compiled.mlir)?.create("HostProbe")?;
    let native = HostProbe::new();
    let native_wakes = Rc::new(Cell::new(0));
    let n = native_wakes.clone();
    let tracker = xrack_runtime::PropertyTracker::new(move || n.set(n.get() + 1));
    let dynamic_wakes = Rc::new(Cell::new(0));
    let n = dynamic_wakes.clone();
    let observer =
        xrack_host::PropertyObservation::new(&dynamic, "count", move || n.set(n.get() + 1))?;
    let sample = || -> Result<i64, String> {
        let count = tracker.evaluate(|| native.get_count());
        assert_eq!(observer.read()?, Value::Int(count));
        Ok(count)
    };
    assert_eq!(sample()?, 0);
    let typed = native.model_rows();
    let rows = dynamic.record_model("rows")?;
    let tags = xrack_runtime::VecModel::from(vec![String::from("UI")]);
    let row = SearchRow {
        label: "Available".into(),
        place: Place {
            name: "Shenzhen".into(),
            tags: vec!["UI".into()].into(),
        },
        score: 1.0,
    };
    let place = RecordValue::new(
        "Place",
        [
            ("name".into(), Value::String("Shenzhen".into())),
            ("tags".into(), Value::StringModel(tags.clone())),
        ]
        .into(),
    );
    let erased = RecordValue::new(
        "SearchRow",
        [
            ("label".into(), Value::String("Available".into())),
            ("place".into(), Value::Record(place)),
            ("score".into(), Value::Float(1.0)),
        ]
        .into(),
    );
    for _ in 0..2 {
        typed.push(row.clone());
        rows.model().push(erased.clone());
    }
    assert_eq!((native_wakes.get(), dynamic_wakes.get()), (1, 1));
    assert_eq!(sample()?, 2);
    let list_wakes = Rc::new(Cell::new(0));
    let n = list_wakes.clone();
    let list = xrack_host::PropertyObservation::new(&dynamic, "rows", move || n.set(n.get() + 1))?;
    drop(list.read()?);
    assert_eq!(
        list_wakes.get(),
        0,
        "dropping a temporary snapshot is not an edit"
    );
    tags.push("Mobile".into());
    assert_eq!(list_wakes.get(), 1);
    assert_eq!(
        dynamic_wakes.get(),
        1,
        "nested fields do not affect the row count"
    );
    drop(list.read()?);
    typed.remove(0);
    rows.model().remove(0);
    assert_eq!((native_wakes.get(), dynamic_wakes.get()), (2, 2));
    assert_eq!(sample()?, 1);
    rows.model().remove(0);
    drop(list.read()?);
    let before = list_wakes.get();
    tags.push("retired".into());
    assert_eq!(list_wakes.get(), before);
    Ok(())
}

#[test]
fn qualified_mobile_state_is_scoped_and_validates_global_payloads()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_host::{member, state};
    let source = r#"
        export enum Mode { Normal, Private }
        export struct Entry { mode: Mode }
        global Internal { in-out property <int> count: 90; }
        export global Session {
            in-out property <int> count: 1;
            in-out property <[Entry]> recent: [Entry { mode: Mode::Private }];
            private property <int> secret: 0;
            out property <int> total <- root.count * 2;
        }
        export component Other inherits Window { in-out property <int> count: 9; }
        export component App inherits Window {
            in-out property <int> count: 2;
            out property <int> observed <- Session.total;
        }
    "#;
    let build = |src: &str| -> Result<_, Box<dyn std::error::Error>> {
        Ok(load_mlir(
            &xrack_compiler::compile(src, "globals.xr")?.mlir,
        )?)
    };
    let program = build(source)?;
    let ui = program.create("App")?;
    let (session, key) = member(&ui, "Session.count")?;
    session.set(key, 17.into())?;
    assert_eq!(ui.get("observed")?, Value::Int(34));
    assert_eq!(ui.get("count")?, Value::Int(2));
    assert_eq!(program.create("App")?.get("observed")?, Value::Int(2));
    for invalid in [
        "",
        ".count",
        "Session.",
        "Session.more.count",
        "Other.count",
        "Internal.count",
    ] {
        assert!(member(&ui, invalid).is_err(), "{invalid}");
        assert!(state::save(&ui, &[invalid]).is_err(), "{invalid}");
    }
    for invalid in ["Session.secret", "Session.total", "Session.unknown"] {
        assert!(state::save(&ui, &[invalid]).is_err(), "{invalid}");
    }
    assert!(state::save(&ui, &["Session.count", "Session.count"]).is_err());
    let saved = state::save(&ui, &["count", "Session.count", "Session.recent"])?;
    let reordered = build(
        &source
            .replace("Normal, Private", "Private, Normal")
            .replace("mode: Mode::Private", "mode: Mode::Normal"),
    )?;
    let restored = state::open(&reordered, "App", Some(saved.as_bytes()))?;
    assert_eq!(restored.get("count")?, Value::Int(2));
    assert_eq!(restored.get("observed")?, Value::Int(34));
    let expected = build(&source.replace("Normal, Private", "Private, Normal"))?.create("App")?;
    let restored_rows = restored.global("Session")?.record_model("recent")?;
    let expected_rows = expected.global("Session")?.record_model("recent")?;
    assert_eq!(restored_rows.model().len(), 1);
    assert_eq!(
        restored_rows.model().snapshot(),
        expected_rows.model().snapshot()
    );
    for incompatible in [
        source.replace("export global Session", "global Session"),
        source.replace("Normal, Private", "Normal, Private, OtherMode"),
        source.replace(
            "in-out property <int> count: 1;",
            "out property <int> count: 1;",
        ),
    ] {
        assert!(state::open(&build(&incompatible)?, "App", Some(saved.as_bytes())).is_err());
    }
    Ok(())
}

#[test]
fn saved_enum_names_survive_reordering_in_properties_payloads_and_lists()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_host::state;
    let source = r#"
        export enum Status { Idle, Ready }
        export enum Message { Value(Status), Empty }
        export struct Entry { state: Status }
        export struct Bundle { items: [Entry] }
        export component App inherits Window {
            in-out property <Status> status: Status::Idle;
            in-out property <Message> msg: Message::Value(Status::Ready);
            in-out property <Bundle> data: Bundle { items: [Entry { state: Status::Idle }] };
            in-out property <[Entry]> empty: [];
            in-out property <int> counter: 42;
        }
    "#;
    let build = |src: &str| -> Result<_, Box<dyn std::error::Error>> {
        Ok(load_mlir(&xrack_compiler::compile(src, "saved.xr")?.mlir)?)
    };
    let ui = build(source)?.create("App")?;
    let saved = state::save(&ui, &["status", "msg", "data", "empty"])?;
    let reordered = source
        .replace("Idle, Ready", "Ready, Idle")
        .replace("Value(Status), Empty", "Empty, Value(Status)");
    // A no-op restore must fail even when both declarations use the same names.
    let program = build(
        &reordered
            .replace("status: Status::Idle;", "status: Status::Ready;")
            .replace(
                "msg: Message::Value(Status::Ready);",
                "msg: Message::Empty;",
            )
            .replace("state: Status::Idle", "state: Status::Ready"),
    )?;

    let restored = state::open(&program, "App", Some(saved.as_bytes()))?;
    let expected = build(&reordered)?.create("App")?;
    assert_ne!(
        program.create("App")?.get("status")?,
        expected.get("status")?
    );
    for name in ["status", "msg", "data", "empty"] {
        let actual = restored.get_snapshot(name)?;
        let target = expected.get_snapshot(name)?;
        match (actual, target) {
            (Value::Record(a), Value::Record(b)) if name == "data" => {
                let (Some(Value::RecordList(a)), Some(Value::RecordList(b))) =
                    (a.field("items"), b.field("items"))
                else {
                    panic!("expected nested records")
                };
                assert_eq!(a.model().snapshot(), b.model().snapshot());
            }
            (Value::RecordList(a), Value::RecordList(b)) => {
                assert_eq!(a.model().snapshot(), b.model().snapshot())
            }
            (a, b) => assert_eq!(a, b, "{name}"),
        }
    }
    let wrong = build(&source.replace("Ready", "Changed"))?;
    assert!(state::open(&wrong, "App", Some(saved.as_bytes())).is_err());
    let empty = state::save(&ui, &["empty"])?;
    let changed = build(
        &source
            .replace(
                "Entry { state: Status }",
                "Entry { state: Status, code: int }",
            )
            .replace(
                "Entry { state: Status::Idle }",
                "Entry { state: Status::Idle, code: 1 }",
            ),
    )?;
    assert!(state::open(&changed, "App", Some(empty.as_bytes())).is_err());
    let counter = state::save(&ui, &["counter"])?;
    let mut missing: serde_json::Value = serde_json::from_str(&counter)?;
    missing.as_object_mut().unwrap().remove("schema").unwrap();
    assert!(state::open(&program, "App", Some(&serde_json::to_vec(&missing)?)).is_err());
    let mut bad_tag: serde_json::Value = serde_json::from_str(&saved)?;
    bad_tag["properties"]["status"]["record"]["fields"]["discriminant"]["int"] = (-1).into();
    assert!(state::open(&program, "App", Some(&serde_json::to_vec(&bad_tag)?)).is_err());
    Ok(())
}

// Each portable scalar is exercised through an actual property and callback.
// Use the same field names and wire types for the two mobile generators.
#[test]
fn portable_scalar_contract_generates_exact_mobile_getters()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_compiler::{MobileBindings, generate_mobile_bindings};
    let rows: Vec<serde_json::Value> = serde_json::from_str(include_str!("host/types.json"))?;
    let mut source = String::from("export component Probe inherits Window {");
    for row in &rows {
        let ty = row["name"].as_str().unwrap();
        let name = row["variant"].as_str().unwrap().to_ascii_lowercase();
        source.push_str(&format!(
            " in-out property <{ty}> test-{name}; callback accept-{name}({ty});"
        ));
        if row["model"] == true {
            source.push_str(&format!(" in-out property <[{ty}]> list-{name};"));
        }
    }
    source.push('}');
    let prepared =
        xrack_compiler::prepare_preview(&source, "host-contract.xr", Default::default())?;
    let schema = xrack_compiler::host_interface(&prepared.module)?;
    let swift = generate_mobile_bindings(&schema, &MobileBindings::Swift)?;
    let kotlin =
        generate_mobile_bindings(&schema, &MobileBindings::Kotlin("dev.xrack.probe".into()))?;
    for row in &rows {
        let mut name = row["variant"].as_str().unwrap().to_ascii_lowercase();
        name[..1].make_ascii_uppercase();
        let sw = row["swift"].as_str().unwrap();
        let kt = row["kotlin"].as_str().unwrap();
        assert!(
            swift.contains(&format!("getTest{name}() throws -> {sw} ")),
            "{name}"
        );
        assert!(
            kotlin.contains(&format!("getTest{name}(): {kt} ")),
            "{name}"
        );
        if row["model"] == true {
            assert!(swift.contains(&format!("getList{name}() throws -> [{sw}] ")));
            assert!(kotlin.contains(&format!("getList{name}(): kotlin.collections.List<{kt}> ")));
        }
    }
    Ok(())
}
