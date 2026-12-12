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
