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
