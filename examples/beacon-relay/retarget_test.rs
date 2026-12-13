use retarget_probe_ui::RetargetProbe;
use xrack_interpreter::Program;
use xrack_runtime::Value;

#[test]
fn transfer_recovers_from_bad_maps_and_accepts_mixed_poses()
-> Result<(), Box<dyn std::error::Error>> {
    let path = "examples/beacon-relay/retarget-probe.xr";
    let source = xrack_compiler::prepare_preview(
        include_str!("retarget-probe.xr"),
        path,
        Default::default(),
    )?;
    let (program, _) = Program::from_module_with_file_resources(&source.module, path, None)?;
    let mut aot = RetargetProbe::new();
    let live = program.create("RetargetProbe")?;
    for (name, expected) in [("errors", 1), ("translation", 7), ("layered", 7)] {
        let ok = match name {
            "errors" => aot.invoke_errors(),
            "translation" => aot.invoke_translation(),
            _ => aot.invoke_layered(),
        };
        let result = live.invoke(name, &[])?;
        assert!(
            ok,
            "AOT {name}, edits {} waist {:?}, interpreted result {result:?}",
            aot.get_edits(),
            aot.get_waist().origin
        );
        assert_eq!(result, Some(true.into()), "{name}");
        assert_eq!(aot.get_edits(), expected);
        for (key, node) in [
            ("waist", aot.get_waist()),
            ("wrist", aot.get_wrist()),
            ("heel", aot.get_heel()),
        ] {
            assert!(node.valid());
            assert_eq!(live.get(key)?, Value::MeshNode3D(node), "{name} {key}");
        }
        assert_eq!(live.take_error(), None);
    }
    Ok(())
}
