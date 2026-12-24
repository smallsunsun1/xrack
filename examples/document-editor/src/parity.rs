use super::derive_example::CodeEditor;
use super::*;
use word_meter::WordMeter;
use xrack::{Value, XRackItem as _, layout::Size};
use xrack_interpreter::Program;
use xrack_testing::UiDriver;

#[test]
fn derived_editor_uses_typed_ports_and_writes_before_notifying() {
    let _guard = xrack::register_item(CodeEditor::new).unwrap();
    let source = CodeEditor::DECLARATION.to_owned()
        + r#"
        export component Host inherits Window {
            in-out property <string> draft: "start";
            out property <string> observed: "";
            out property <int> line: 0;
            out property <int> column: 0;
            editor := CodeEditor {
                text <-> root.draft;
                width: 150px; height: 52px;
                language: "rust"; font-size: 18px;
                cursor-changed(row, col) => {
                    root.observed = root.draft;
                    root.line = row;
                    root.column = col;
                }
            }
        }
    "#;
    let compiled =
        xrack_compiler::prepare_preview(&source, "typed.xr", Default::default()).unwrap();
    let program = Program::from_module(&compiled.module).unwrap();
    let mut ui = UiDriver::headless(program.create("Host").unwrap(), Size::new(250., 120.));
    ui.click("editor");
    assert_eq!(
        ui.component().get("draft").unwrap(),
        Value::String("start!".into())
    );
    assert_eq!(
        ui.component().get("observed").unwrap(),
        Value::String("start!".into())
    );
    assert_eq!(ui.component().get("line").unwrap(), Value::Int(7));
    assert_eq!(ui.component().get("column").unwrap(), Value::Int(-2));
    ui.click("editor");
    assert_eq!(
        ui.component().get("draft").unwrap(),
        Value::String("start!!".into())
    );
    for bad in [
        source.replace("18px", "false"),
        source.replace("cursor-changed(row, col)", "cursor-changed(row)"),
        source.replace("language: \"rust\"", "language <-> root.draft"),
    ] {
        assert!(xrack_compiler::prepare_preview(&bad, "invalid.xr", Default::default()).is_err());
    }
}

#[test]
fn native_widget_observes_independent_aot_and_interpreter_inputs() {
    let handles = Rc::new(RefCell::new(Vec::new()));
    let created = handles.clone();
    let _guard = xrack::register_item(move || {
        let meter = WordMeter::default();
        created.borrow_mut().push(meter.show_characters());
        meter
    })
    .unwrap();
    assert_eq!(
        WordMeter::DECLARATION,
        include_str!("../word-meter/ui/word-meter.xr")
    );
    let source = include_str!("../editor.xr");
    let compiled = xrack_compiler::prepare_preview(
        source,
        "examples/document-editor/editor.xr",
        Default::default(),
    )
    .unwrap();
    let program = Program::from_module(&compiled.module).unwrap();
    let interpreted = program.create("Editor").unwrap();
    let mut app = Editor::new();
    app.set_words(14);
    app.set_characters(64);
    interpreted.set("words", Value::Int(14)).unwrap();
    interpreted.set("characters", Value::Int(64)).unwrap();
    let size = Size::new(920., 600.);
    let mut aot = UiDriver::headless(app, size);
    let mut live = UiDriver::headless(interpreted, size);
    let handles = handles.take();
    assert_eq!(handles.len(), 2);
    aot.update(|_| assert!(handles[0].set(true)));
    assert!(aot.component().get_show_characters());
    assert!(!handles[1].get());
    live.update(|_| assert!(handles[1].set(true)));
    assert_eq!(
        live.component().get("show-characters").unwrap(),
        Value::Bool(true)
    );
    aot.update(|c| c.set_show_characters(false));
    live.update(|c| c.set("show-characters", Value::Bool(false)).unwrap());
    assert!(!handles[0].get() && !handles[1].get());
    aot.click("meter");
    assert!(aot.component().get_show_characters());
    assert_eq!(
        live.component().get("show-characters").unwrap(),
        Value::Bool(false)
    );
    live.click("meter");
    assert_eq!(aot.component().get_last_count(), 64);
    assert_eq!(live.component().get("last-count").unwrap(), Value::Int(64));
    aot.click("meter");
    live.click("meter");
    assert_eq!(aot.component().get_last_count(), 14);
    assert_eq!(live.component().get("last-count").unwrap(), Value::Int(14));
    drop(live);
    assert!(!handles[1].set(true));
    assert!(handles[0].set(true));
}
