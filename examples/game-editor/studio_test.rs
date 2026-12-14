use studio_ui::Studio;
use xrack_runtime::{Component, Value};
use xrack_testing::{ContactButton, ContactPhase, PointerDevice, PointerStep, Size, UiDriver};

fn drag<C: Component>(ui: &mut UiDriver<C>, start: [f32; 2], end: [f32; 2]) -> Result<(), String> {
    for (phase, at) in [
        (ContactPhase::Down, start),
        (ContactPhase::Move, end),
        (ContactPhase::Up, end),
    ] {
        ui.dispatch_pointer_event(PointerStep {
            device: PointerDevice::Mouse,
            contact: 1,
            button: ContactButton::Primary,
            phase,
            at,
        })?;
    }
    Ok(())
}
#[test]
fn imports_and_subtree_moves_survive_save() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_game::map::WorldMap;
    let root = std::env::temp_dir().join(format!("xrack-editor-{}", std::process::id()));
    std::fs::create_dir(&root)?;
    let file = root.join("world.tmj");
    let mesh = root.join("peak.obj");
    std::fs::write(&mesh, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")?;
    let (app, _scope) = studio::open(&file, std::slice::from_ref(&mesh))?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    ui.click("attach");
    drag(&mut ui, [65., 178.], [65., 178.])?;
    assert!(ui.component().get_failed());
    ui.click("cancel");
    ui.click("prefab");
    assert!(!ui.component().get_failed());
    assert!(
        ui.component()
            .get_library()
            .iter()
            .any(|row| row.label.contains("预制体"))
    );
    drag(&mut ui, [1030., 335.], [632., 345.])?;
    assert_eq!(ui.component().get_points().len(), 14);
    ui.click("save");
    let captured = WorldMap::from_tiled(&std::fs::read(&file)?)?;
    let copies = captured.scene.instances()[1].members();
    assert_eq!(captured.scene.parent_id(copies[1]), Some(copies[0]));
    assert_eq!(captured.scene.parent_id(copies[2]), Some(copies[0]));
    ui.click("undo");
    drag(&mut ui, [65., 146.], [65., 146.])?;

    ui.click("right");
    drag(&mut ui, [1040., 144.], [590., 325.])?;
    assert_eq!(ui.component().get_command(), "drop");
    assert!(ui.component().get_points().iter().any(|p| p.file));
    ui.click("undo");
    assert!(!ui.component().get_points().iter().any(|p| p.file));
    ui.click("redo");
    ui.click("save");
    assert!(!ui.component().get_dirty());
    let map = WorldMap::from_tiled(&std::fs::read(&file)?)?;
    assert_eq!(map.objects[0].at, [293, 270]);
    assert_eq!(map.objects[1].at, [357, 242]);
    assert_eq!(map.scene.parent_id(2), Some(1));
    assert_eq!(map.objects.last().unwrap().kind, "peak.obj");
    let (reopened, _scope) = studio::open(&file, std::slice::from_ref(&mesh))?;
    assert_eq!(reopened.get_points().len(), map.objects.len());
    std::fs::remove_file(mesh)?;
    std::fs::remove_file(file)?;
    std::fs::remove_dir(root)?;
    Ok(())
}

#[test]
fn interpreted_and_generated_editor_commands_agree() -> Result<(), Box<dyn std::error::Error>> {
    let preview = xrack_compiler::prepare_preview(
        include_str!("studio.xr"),
        "examples/game-editor/studio.xr",
        Default::default(),
    )?;
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        "examples/game-editor/studio.xr",
        None,
    )?;
    let live = program.create("Studio")?;
    let mut a = UiDriver::headless(Studio::new(), Size::new(1200., 740.));
    let mut b = UiDriver::headless(live.clone(), Size::new(1200., 740.));
    for (id, cmd) in [
        ("undo", "undo"),
        ("model", "model"),
        ("right", "move"),
        ("attach", "attach"),
        ("save", "save"),
    ] {
        a.click(id);
        b.click(id);
        assert_eq!(a.component().get_command(), cmd);
        assert_eq!(live.get("command")?, Value::String(cmd.into()));
    }
    drag(&mut a, [400., 350.], [480., 320.])?;
    drag(&mut b, [400., 350.], [480., 320.])?;
    assert_eq!(a.component().get_command(), "canvas");
    assert_eq!(live.get("command")?, Value::String("canvas".into()));
    assert_eq!(live.take_error(), None);
    Ok(())
}
