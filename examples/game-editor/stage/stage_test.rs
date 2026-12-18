use stage_ui::StagePanel;
use std::{cell::RefCell, rc::Rc, time::Duration};
use xrack::{
    game::content::{Snapshot, studio::Project},
    runtime::Value,
};
use xrack_testing::{Size, UiDriver};
type Result = std::result::Result<(), Box<dyn std::error::Error>>;
#[test]
fn same_stage_controls_in_aot_and_interpreter() -> Result {
    let path = "examples/game-editor/stage/stage.xr";
    let mut prepared =
        xrack_compiler::prepare_preview(include_str!("stage.xr"), path, Default::default())?;
    let catalog = prepared.take_translation_catalog();
    let other = xrack_interpreter::Program::from_module_with_file_resources(
        &prepared.module,
        path,
        catalog,
    )?
    .0
    .create("StagePanel")?;
    let native = StagePanel::new();
    let left = Rc::new(RefCell::new(vec![]));
    let right = Rc::new(RefCell::new(vec![]));
    let a = left.clone();
    let b = right.clone();
    let _first = native
        .command()
        .connect(move |item| a.borrow_mut().push(item.clone()));
    let _second = other.connect("command", move |args| {
        let [Value::String(k), Value::Float(value)] = args else {
            panic!("wrong payload")
        };
        b.borrow_mut().push((k.to_string(), *value))
    })?;
    let size = Size::new(1120., 740.);
    let mut a = UiDriver::headless(native, size);
    let mut b = UiDriver::headless(other.clone(), size);
    let context = xrack::runtime::LocaleContext::default();
    for (tag, title) in [
        ("zh-CN", "XRack · 场景制作"),
        ("en-US", "XRack · Scene editor"),
    ] {
        context.set_locale(tag)?;
        a.update(|component| {
            xrack::runtime::Component::set_locale_context(component, context.clone())
        });
        b.update(|component| {
            xrack::runtime::Component::set_locale_context(component, context.clone())
        });
        assert_eq!(a.scene().text("title"), Some(title));
        assert_eq!(b.scene().text("title"), Some(title));
    }
    for id in [
        "city-mode",
        "loaded-mode",
        "reroll",
        "surface-mode",
        "pattern",
        "toggle",
        "seek",
        "add-key",
        "undo",
        "redo",
        "wave",
        "save",
        "publish",
    ] {
        a.click(id);
        b.click(id);
        assert_eq!(
            other.get("district")?,
            Value::Bool(a.component().get_district())
        );
        assert_eq!(left.borrow().as_slice(), right.borrow().as_slice());
    }
    assert!(left.borrow().len() >= 9);
    Ok(())
}
#[test]
fn edit_play_save_restart_and_install() -> Result {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (panel, _scope) = stage_tools::open(root)?;
    let mut app = UiDriver::headless(panel, Size::new(1120., 740.));
    assert!(!app.component().get_parcels().is_empty());
    assert!(app.component().get_finish().valid);
    assert!(!app.component().get_stripes());
    app.click("pattern");
    assert!(app.component().get_stripes());
    app.click("undo");
    assert!(!app.component().get_stripes());
    app.click("redo");
    assert!(app.component().get_stripes());
    app.click("toggle");
    app.advance_frame(Duration::from_millis(10));
    app.advance_frame(Duration::from_millis(250));
    let t = app.component().get_progress();
    assert!(t > 0. && t < 0.1);
    app.click("toggle");
    let count = app.component().get_markers().len();
    app.click("add-key");
    assert_eq!(app.component().get_markers().len(), count + 1);
    app.click("delete-key");
    assert_eq!(app.component().get_markers().len(), count);
    app.click("save");
    let project = Project::load(&root.join("scene.json"))?;
    assert!(project.finish.stripes);
    app.click("wave");
    let wave = std::fs::read(root.join("mix.wav"))?;
    assert_eq!(&wave[..4], b"RIFF");
    assert!(wave[44..].iter().any(|b| *b != 0));
    app.click("publish");
    let release = root.join("package");
    let review = Snapshot::inspect(&release)?;
    let installed = Snapshot::install(&release, &root.join("game"), "desktop", &review)?;
    assert_eq!(
        installed.read([0, 0])?.len(),
        app.component().get_parcels().len()
    );
    assert_eq!(stage_tools::decode(&installed)?, project);
    let world = xrack::engine::CompiledWorld::new(installed);
    let mut render = xrack::engine::RenderWorld::default();
    world.register_geometry(&mut render, 64 << 20, 1.)?;
    assert!(
        render
            .add_mesh(project.district.trees, xrack::scene3d::Mesh3D::Sphere)
            .is_err()
    );
    let mut external = project;
    external.finish.roughness = 90;
    external.save(&root.join("scene.json"))?;
    app.click("save");
    assert!(app.component().get_status().contains("disk"));
    assert_eq!(Project::load(&root.join("scene.json"))?, external);
    Ok(())
}
