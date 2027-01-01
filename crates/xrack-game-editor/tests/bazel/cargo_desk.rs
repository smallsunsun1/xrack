//! Drive the same public signal interface through both Studio UI backends.
use cargo_ui::CargoDesk;
use std::{cell::RefCell, rc::Rc};
use xrack_runtime::{ComponentExt, LocaleContext, Value};
use xrack_testing::{Size, UiDriver};
#[test]
fn cargo_actions_are_explicit_localized_and_match_live_ui() -> Result<(), Box<dyn std::error::Error>>
{
    let path = "crates/xrack-game-editor/ui/cargo.xr";
    let source = std::fs::read_to_string(path)?;
    let mut preview = xrack_compiler::prepare_preview(&source, path, Default::default())?;
    let catalog = preview.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        path,
        catalog,
    )?;
    let live = program.create("CargoDesk")?;
    let generated = CargoDesk::new();
    let locale = LocaleContext::default();
    live.set_locale_context(locale.clone());
    generated.set_locale_context(locale.clone());
    let left = Rc::new(RefCell::new(Vec::new()));
    let right = Rc::new(RefCell::new(Vec::new()));
    let a = left.clone();
    let _a = generated
        .request()
        .connect(move |(verb, value)| a.borrow_mut().push((verb.clone(), value.clone())));
    let b = right.clone();
    let _b = live.connect("request", move |args| {
        if let [Value::String(verb), Value::String(value)] = args {
            b.borrow_mut().push((verb.clone(), value.clone()));
        }
    })?;
    let mut native = UiDriver::headless(generated, Size::new(940., 614.));
    let mut runtime = UiDriver::headless(live.clone(), Size::new(940., 614.));
    let click = |a: &mut UiDriver<CargoDesk>,
                 b: &mut UiDriver<xrack_interpreter::Instance>,
                 button: &str| {
        a.try_click(button)
            .unwrap_or_else(|e| panic!("AOT {button}: {e}"));
        b.try_click(button)
            .unwrap_or_else(|e| panic!("Interpreter {button}: {e}"));
        assert_eq!(*left.borrow(), *right.borrow());
    };
    assert!(native.try_click("cargo-open").is_err());
    assert!(runtime.try_click("cargo-open").is_err());
    assert!(left.borrow().is_empty());
    click(&mut native, &mut runtime, "cargo-trust");
    assert_eq!(left.borrow().last().unwrap().0, "trust");
    native.update(|v| {
        v.set_trusted(true);
        v.set_installed(true);
        v.set_selected("weather".into());
    });
    runtime.update(|live| {
        live.set("trusted", Value::Bool(true)).unwrap();
        live.set("installed", Value::Bool(true)).unwrap();
        live.set("selected", Value::String("weather".into()))
            .unwrap();
    });
    locale.set_locale("zh-CN")?;
    click(&mut native, &mut runtime, "cargo-remove");
    click(&mut native, &mut runtime, "cargo-cancel");
    assert_eq!(left.borrow().len(), 1);
    click(&mut native, &mut runtime, "cargo-update");
    click(&mut native, &mut runtime, "cargo-apply");
    assert_eq!(
        left.borrow().last(),
        Some(&("update".to_owned(), "weather".to_owned()))
    );
    native.update(|v| v.set_busy(true));
    runtime.update(|live| live.set("busy", Value::Bool(true)).unwrap());
    assert!(native.try_click("cargo-check").is_err());
    assert!(runtime.try_click("cargo-check").is_err());
    assert_eq!(left.borrow().len(), 2);
    assert!(live.take_error().is_none());
    Ok(())
}

#[test]
fn project_hub_requires_explicit_trust_and_uses_same_actions()
-> Result<(), Box<dyn std::error::Error>> {
    let path = "crates/xrack-game-editor/ui/projects.xr";
    let source = std::fs::read_to_string(path)?;
    let mut preview = xrack_compiler::prepare_preview(&source, path, Default::default())?;
    let catalog = preview.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &preview.module,
        path,
        catalog,
    )?;
    let vm = program.create("ProjectHub")?;
    let mut ui = projects_ui::ProjectHub::new();
    let calls = Rc::new(RefCell::new(Vec::new()));
    let left = calls.clone();
    let _native = ui
        .request()
        .connect(move |(verb, _)| left.borrow_mut().push(verb.to_owned()));
    let right = calls.clone();
    let _live = vm.connect("request", move |args| {
        if let [Value::String(verb), _] = args {
            right.borrow_mut().push(verb.clone());
        }
    })?;
    ui.set_location("sample".into());
    vm.set("location", Value::String("sample".into()))?;
    let mut a = UiDriver::headless(ui, Size::new(1120., 694.));
    let mut b = UiDriver::headless(vm, Size::new(1120., 694.));
    assert!(!a.can_hit("hub-play") && !b.can_hit("hub-play"));
    a.click("hub-trust");
    b.click("hub-trust");
    assert_eq!(
        calls.borrow_mut().drain(..).collect::<Vec<_>>(),
        ["trust", "trust"]
    );
    a.update(|u| u.set_trusted(true));
    b.update(|u| u.set("trusted", Value::Bool(true)).unwrap());
    for (id, verb) in [
        ("hub-assets", "assets"),
        ("hub-scenes", "scenes"),
        ("hub-play", "open"),
        ("hub-plugins", "plugins"),
    ] {
        a.click(id);
        b.click(id);
        assert_eq!(
            calls.borrow_mut().drain(..).collect::<Vec<_>>(),
            [verb, verb]
        );
    }
    a.update(|u| u.set_selected(1));
    b.update(|u| u.set("selected", Value::Int(1)).unwrap());
    a.click("show-graph");
    b.click("show-graph");
    assert_eq!(
        calls.borrow_mut().drain(..).collect::<Vec<_>>(),
        ["graph", "graph"]
    );
    a.update(|u| {
        u.set_graph(true);
        u.set_graph_pages(2);
    });
    b.update(|u| {
        u.set("graph", Value::Bool(true)).unwrap();
        u.set("graph-pages", Value::Int(2)).unwrap();
    });
    assert!(!a.can_hit("graph-prev") && !b.can_hit("graph-prev"));
    for (id, verb) in [("graph-next", "graph-next"), ("graph-close", "graph-close")] {
        a.click(id);
        b.click(id);
        assert_eq!(
            calls.borrow_mut().drain(..).collect::<Vec<_>>(),
            [verb, verb]
        );
    }
    Ok(())
}
