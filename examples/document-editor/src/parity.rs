use super::derive_example::CodeEditor;
use super::*;
use word_meter::WordMeter;
use xrack::{Value, XRackItem as _, layout::Size};
use xrack_interpreter::Program;
use xrack_testing::UiDriver;

fn editor_program() -> Program {
    let path = "examples/document-editor/editor.xr";
    let mut compiled =
        xrack_compiler::prepare_preview(include_str!("../editor.xr"), path, Default::default())
            .unwrap();
    let catalog = compiled.take_translation_catalog();
    let (program, _) =
        Program::from_module_with_file_resources(&compiled.module, path, catalog).unwrap();
    program
}

#[test]
fn text_preview_keeps_both_sources_and_never_saves_the_preedit() {
    let _guard = word_meter::register().unwrap();
    let size = Size::new(960., 600.);
    let mut aot = UiDriver::headless(TextPreview::new(), size);
    let mut live = UiDriver::headless(editor_program().create("TextPreview").unwrap(), size);
    let markdown = "**North** [station](#map)";
    let html = "<i>South</i> &amp; <b>East</b>";
    let check = |aot: &UiDriver<TextPreview, _>,
                 live: &UiDriver<xrack_interpreter::Instance, _>,
                 source: &str,
                 expected: &str| {
        assert_eq!(aot.component().get_source(), source);
        assert_eq!(aot.component().get_plain(), expected);
        let exported = aot.component().get_markdown_output();
        assert_eq!(
            live.component().get("markdown-output").unwrap(),
            Value::String(exported.clone())
        );
        assert_eq!(StyledText::markdown_or_plain(&exported).text(), expected);
        assert_eq!(
            live.component().get("source").unwrap(),
            Value::String(source.to_owned())
        );
        assert_eq!(
            live.component().get("plain").unwrap(),
            Value::String(expected.to_owned())
        );
        for node in ["article", "input", "info"] {
            assert_eq!(
                aot.node(node).text("text"),
                live.node(node).text("text"),
                "{node}"
            );
        }
        assert!(aot.component().get_source_lines() > 0 && aot.component().get_preview_lines() > 0);
    };
    assert!(!aot.component().get_source().is_empty());
    aot.click("input");
    live.click("input");
    aot.fill_focused(markdown);
    live.fill_focused(markdown);
    check(&aot, &live, markdown, "North station");
    assert!(aot.begin_composition(97) && live.begin_composition(97));
    assert!(aot.update_composition(97, "bei") && live.update_composition(97, "bei"));
    check(&aot, &live, markdown, "North stationbei");
    assert_eq!(aot.component().get_marked(), "bei");
    aot.update(|ui| ui.invoke_choose_format(true));
    live.update(|ui| {
        ui.invoke("choose-format", &[Value::Bool(true)]).unwrap();
    });
    assert!(!aot.finish_composition(97, "北") && !live.finish_composition(97, "北"));
    assert!(aot.component().get_marked().is_empty());
    aot.fill_focused(html);
    live.fill_focused(html);
    check(&aot, &live, html, "South & East");
    aot.click("markdown");
    live.click("markdown");
    check(&aot, &live, markdown, "North station");
    aot.click("html");
    live.click("html");
    check(&aot, &live, html, "South & East");
}

#[test]
fn images_and_description_actions_match_in_both_backends() {
    use xrack::{Image, LoadedImage, RecordList, RecordValue};
    let _guard = word_meter::register().unwrap();
    let asset = Image::Loaded(
        LoadedImage::from_rgba8([2, 1], vec![255, 0, 0, 255, 0, 80, 255, 255]).unwrap(),
    );
    let row = PageSection {
        picture: true,
        ordinal: 1,
        asset,
        description: "雪山 · Mountain".into(),
        aspect: 0.5,
        ..Default::default()
    };
    let record = RecordValue::new(
        "PageSection",
        [
            ("picture".into(), Value::Bool(true)),
            ("ordinal".into(), Value::Int(1)),
            ("active".into(), Value::Bool(false)),
            ("content".into(), Value::StyledText(StyledText::default())),
            ("asset".into(), Value::Image(row.asset.clone())),
            ("description".into(), Value::String(row.description.clone())),
            ("aspect".into(), Value::Float(0.5)),
        ]
        .into(),
    );
    let live = editor_program().create("Editor").unwrap();
    live.set(
        "sections",
        Value::RecordList(RecordList::new("PageSection", vec![record])),
    )
    .unwrap();
    let mut app = Editor::new();
    app.set_sections(vec![row]);
    let calls = Rc::new(RefCell::new(Vec::new()));
    let first = calls.clone();
    app.on_describe_picture(move |id, text| first.borrow_mut().push((id, text)));
    let second = calls.clone();
    live.on(
        "describe-picture",
        Rc::new(move |args| {
            let [Value::Int(id), Value::String(value)] = args else {
                panic!("expected an image and description")
            };
            second.borrow_mut().push((*id, value.clone()));
            Ok(None)
        }),
    )
    .unwrap();
    let size = Size::new(1040., 780.);
    let mut compiled = UiDriver::headless(app, size);
    let mut interpreter = UiDriver::headless(live, size);
    let label = ["雪山"];
    let a = super::tests::by_name(compiled.scene(), &label).unwrap();
    let b = super::tests::by_name(interpreter.scene(), &label).unwrap();
    assert_eq!(a, b);
    assert_eq!(
        compiled.scene().at_path(&a).unwrap().kind,
        xrack::ItemKind::Image
    );
    assert_eq!(
        compiled
            .scene()
            .at_path(&a)
            .unwrap()
            .properties
            .get("source"),
        interpreter
            .scene()
            .at_path(&b)
            .unwrap()
            .properties
            .get("source")
    );
    let button = super::tests::by_name(
        compiled.scene(),
        &["Edit description of image", "的替代文本"],
    )
    .unwrap();
    compiled.click_at_path(&button);
    interpreter.click_at_path(&button);
    compiled.click("alt-field");
    interpreter.click("alt-field");
    compiled.fill_focused("Morning · 早晨");
    interpreter.fill_focused("Morning · 早晨");
    compiled.click("alt-apply");
    interpreter.click("alt-apply");
    assert_eq!(*calls.borrow(), vec![(0, "Morning · 早晨".to_owned()); 2]);
    assert_eq!(interpreter.component().take_error(), None);
}

#[test]
fn draft_paste_preserves_nested_content_in_both_backends() {
    let _guard = word_meter::register().unwrap();
    let live = editor_program().create("Editor").unwrap();
    let events = Rc::new(RefCell::new(Vec::new()));
    let mut editor = Editor::new();
    let captured = events.clone();
    editor.on_edit(move |value, _, _| captured.borrow_mut().push(value));
    let captured = events.clone();
    live.on(
        "edit",
        Rc::new(move |args| {
            let [Value::StyledText(value), Value::Int(_), Value::Int(_)] = args else {
                panic!("wrong rich edit type")
            };
            captured.borrow_mut().push(value.clone());
            Ok(None)
        }),
    )
    .unwrap();
    let mut a = UiDriver::headless(editor, Size::new(920., 600.));
    let mut b = UiDriver::headless(live, Size::new(920., 600.));
    a.update(|ui| ui.invoke_select_range(0, 0));
    b.update(|ui| {
        ui.invoke("select-range", &[Value::Int(0), Value::Int(0)])
            .unwrap();
    });
    let html =
        "<table><tr><td>start<table><tr><td><b>内</b></td></tr></table>end</td></tr></table>";
    let plain = "\nstart\n内\nend\n";
    assert!(a.paste_html(plain, html) && b.paste_html(plain, html));
    let value = a.component().get_formatted();
    assert_eq!(value.tables().count(), 2);
    assert_eq!(*events.borrow(), vec![value.clone(); 2]);
    assert_eq!(value, StyledText::from_html(html).unwrap());
    assert_eq!(
        b.component().get("formatted").unwrap(),
        Value::StyledText(value)
    );
    assert_eq!(b.component().take_error(), None);
}

#[test]
fn identical_document_replacement_cancels_a_pending_composition_in_both_engines() {
    let _guard = word_meter::register().unwrap();
    let live = editor_program().create("Editor").unwrap();
    let mut generated = Editor::new();
    let original = "北🙂e\u{301} العربية";
    let formatted = StyledText::from_plain_text(original);
    live.set("formatted", Value::StyledText(formatted.clone()))
        .unwrap();
    generated.set_formatted(formatted);
    let mut a = UiDriver::headless(generated, Size::new(920., 600.));
    let mut b = UiDriver::headless(live, Size::new(920., 600.));
    a.update(|ui| ui.invoke_select_range(0, 0));
    b.update(|ui| {
        ui.invoke("select-range", &[Value::Int(0), Value::Int(0)])
            .unwrap();
    });
    assert!(a.begin_composition(7) && b.begin_composition(7));
    assert!(a.update_composition(7, "zhong") && b.update_composition(7, "zhong"));
    assert_eq!(a.component().get_draft(), original);
    assert_eq!(
        b.component().get("draft").unwrap(),
        Value::String(original.into())
    );
    a.update(|ui| ui.set_document_revision(1));
    b.update(|ui| ui.set("document-revision", Value::Int(1)).unwrap());
    assert_eq!(a.node("body").int("document-revision"), Some(1));
    assert_eq!(b.node("body").int("document-revision"), Some(1));
    assert!(!a.finish_composition(7, "迟到"));
    assert!(!b.finish_composition(7, "迟到"));
    assert_eq!(a.component().get_draft(), original);
    assert_eq!(
        b.component().get("draft").unwrap(),
        Value::String(original.into())
    );
    assert!(a.begin_composition(8) && b.begin_composition(8));
    assert!(a.update_composition(8, "zhong") && b.update_composition(8, "zhong"));
    assert!(a.finish_composition(8, "中") && b.finish_composition(8, "中"));
    let actual = a.component().get_draft();
    assert_eq!(actual, format!("{original}中"));
    assert_eq!(
        b.component().get("draft").unwrap(),
        Value::String(actual.into())
    );
}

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
    let program = editor_program();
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

#[test]
fn picker_uses_the_original_selection_and_ignores_stale_drafts_in_both_backends() {
    let _guard = word_meter::register().unwrap();
    let live = editor_program().create("Editor").unwrap();
    let mut generated = Editor::new();
    let text = "北风\nDraft";
    let formatted = StyledText::from_plain_text(text);
    live.set("formatted", Value::StyledText(formatted.clone()))
        .unwrap();
    generated.set_formatted(formatted);
    let calls = Rc::new(RefCell::new(Vec::new()));
    let record = calls.clone();
    generated.on_command(move |command, anchor, caret| {
        assert_eq!(command, EditCommand::Ink);
        record.borrow_mut().push((anchor, caret));
    });
    let record = calls.clone();
    live.on(
        "command",
        Rc::new(move |args| {
            let [_, Value::Int(anchor), Value::Int(caret)] = args else {
                panic!("unexpected format arguments")
            };
            record.borrow_mut().push((*anchor, *caret));
            Ok(None)
        }),
    )
    .unwrap();
    let mut a = UiDriver::headless(generated, Size::new(920., 600.));
    let mut b = UiDriver::headless(live, Size::new(920., 600.));
    for stale in [false, true] {
        a.update(|app| app.invoke_select_range(10, 3));
        b.update(|app| {
            app.invoke("select-range", &[Value::Int(10), Value::Int(3)])
                .unwrap();
        });
        a.click("pick-ink");
        b.click("pick-ink");
        if stale {
            a.update(|app| app.set_formatted(StyledText::from_plain_text("new")));
            b.update(|app| {
                app.set(
                    "formatted",
                    Value::StyledText(StyledText::from_plain_text("new")),
                )
                .unwrap()
            });
        }
        assert!(a.component().get_picking_ink(), "AOT stale={stale}");
        assert_eq!(b.component().get("picking-ink").unwrap(), Value::Bool(true));
        let hex = if stale { "#C15217" } else { "#4567AB" };
        a.fill_focused(hex);
        b.fill_focused(hex);
        let mut accept = a.path("ink-picker");
        accept.extend([1, 1]);
        a.click_at_path(&accept);
        b.click_at_path(&accept);
        assert_eq!(
            a.component().get_ink(),
            xrack::Color(if stale { 0xc15217ff } else { 0x4567abff })
        );
        assert_eq!(
            b.component().get("ink").unwrap(),
            Value::Color(a.component().get_ink())
        );
        assert_eq!(*calls.borrow(), [(10, 3), (10, 3)]);
        assert_eq!(b.component().take_error(), None);
    }
}

#[test]
fn formatted_scratchpad_is_a_host_free_two_way_editor_in_both_backends() {
    let _guard = word_meter::register().unwrap();
    let program = editor_program();
    for locale in ["en-US", "zh-CN"] {
        let size = Size::new(960., 724.);
        let language = xrack::LocaleContext::default();
        language.set_locale(locale).unwrap();
        let compiled = RichPad::new();
        let interpreted = program.create("RichPad").unwrap();
        xrack::Component::set_locale_context(&compiled, language.clone());
        xrack::Component::set_locale_context(&interpreted, language);
        let mut aot = UiDriver::headless(compiled, size);
        let mut live = UiDriver::headless(interpreted, size);
        let check = |aot: &UiDriver<RichPad, _>,
                     live: &UiDriver<xrack_interpreter::Instance, _>| {
            let note = aot.component().get_note();
            assert_eq!(
                live.component().get("note").unwrap(),
                Value::StyledText(note.clone())
            );
            assert_eq!(aot.node("body").text("text"), Some(note.text()));
            assert_eq!(live.node("body").text("text"), Some(note.text()));
            note
        };
        let source = check(&aot, &live);
        aot.click("sunrise");
        live.click("sunrise");
        let with_image = check(&aot, &live);
        assert_eq!(with_image.inline_images().len(), 1);
        let illustration = &with_image.inline_images()[0].image;
        assert_eq!(
            illustration.alt(),
            if locale == "en-US" {
                "Sunrise on the canal"
            } else {
                "运河日出"
            }
        );
        assert_eq!((illustration.width(), illustration.height()), (40., 30.));
        assert_eq!(illustration.source().size(), [96, 72]);
        aot.click("undo");
        live.click("undo");
        assert_eq!(check(&aot, &live), source);
        assert_eq!(source.links().len(), 1);
        assert_eq!(source.runs()[0].style.font_size.unwrap().pixels(), 26.);
        assert!(
            source
                .runs()
                .iter()
                .any(|r| r.style.baseline == xrack::TextBaseline::Superscript)
        );
        assert!(
            source
                .runs()
                .iter()
                .any(|r| r.style.baseline == xrack::TextBaseline::Subscript)
        );
        assert!(
            source
                .text()
                .contains(if locale == "en-US" { "canal" } else { "运河" })
        );
        aot.click("select");
        live.click("select");
        assert_eq!(aot.component().get_selected(), source.text());
        aot.click("bold");
        live.click("bold");
        let strong = check(&aot, &live);
        assert_ne!(strong, source);
        assert_eq!(strong.links(), source.links());
        assert!(strong.runs().iter().all(|r| r.style.bold));
        aot.click("excerpt");
        live.click("excerpt");
        let fragment = check(&aot, &live);
        assert!(fragment.text().contains(if locale == "en-US" {
            "Field note"
        } else {
            "观察记录"
        }));
        assert!(fragment.runs().iter().any(|r| r.style.italic));
        for before in [&strong, &source] {
            aot.click("undo");
            live.click("undo");
            assert_eq!(&check(&aot, &live), before);
        }
        aot.click("redo");
        live.click("redo");
        assert_eq!(check(&aot, &live), strong);
        aot.click("title-text");
        live.click("title-text");
        let title = check(&aot, &live);
        assert!(
            title
                .runs()
                .iter()
                .all(|r| r.style.font_size.unwrap().pixels() == 32.)
        );
        aot.click("lowered");
        live.click("lowered");
        let lowered = check(&aot, &live);
        assert!(
            lowered
                .runs()
                .iter()
                .all(|r| r.style.baseline == xrack::TextBaseline::Subscript)
        );
        aot.click("undo");
        live.click("undo");
        assert_eq!(check(&aot, &live), title);
        assert_eq!(source.paragraph_style_at(0).space_after.pixels(), 10.);
        aot.click("paragraph-gap");
        live.click("paragraph-gap");
        let spaced = check(&aot, &live);
        assert_ne!(spaced, title);
        assert_eq!(spaced.text(), title.text());
        assert_eq!(
            spaced.paragraph_style_at(0).space_after,
            spaced.paragraph_style_at(spaced.text().len()).space_after
        );
        aot.click("undo");
        live.click("undo");
        assert_eq!(check(&aot, &live), title);
        assert!(matches!(
            source.list_marker_at(source.text().len()),
            Some(xrack::ListMarker::Task(false))
        ));
        for action in [
            "show-lists",
            "number-list",
            "indent",
            "outdent",
            "tasks",
            "complete",
            "unlist",
        ] {
            aot.click(action);
            live.click(action);
            let after = check(&aot, &live);
            assert_eq!(after.text(), source.text());
            assert_eq!(after.links(), source.links());
            let end = after.text().len();
            match action {
                "number-list" | "outdent" => assert_eq!(
                    after.list_marker_at(0),
                    Some(xrack::ListMarker::Numbered(1))
                ),
                "indent" => assert_eq!(after.paragraph_style_at(end).list.unwrap().depth, 2),
                "tasks" => assert_eq!(
                    after.list_marker_at(0),
                    Some(xrack::ListMarker::Task(false))
                ),
                "complete" => assert_eq!(
                    after.list_marker_at(end),
                    Some(xrack::ListMarker::Task(true))
                ),
                "unlist" => assert!(after.paragraphs().iter().all(|p| p.style.list.is_none())),
                _ => assert_eq!(after, title),
            }
        }
        aot.click("undo");
        live.click("undo");
        assert_eq!(
            check(&aot, &live).list_marker_at(0),
            Some(xrack::ListMarker::Task(true))
        );
    }
}

#[test]
fn formatted_note_link_tools_retain_the_selection_while_editing_the_address() {
    let _guard = word_meter::register().unwrap();
    let program = editor_program();
    for locale in ["zh-CN", "en-US"] {
        let language = xrack::LocaleContext::default();
        language.set_locale(locale).unwrap();
        let compiled = RichPad::new();
        let interpreted = program.create("RichPad").unwrap();
        xrack::Component::set_locale_context(&compiled, language.clone());
        xrack::Component::set_locale_context(&interpreted, language);
        let size = Size::new(960., 724.);
        let mut a = UiDriver::headless(compiled, size);
        let mut b = UiDriver::headless(interpreted, size);
        let note = a.component().get_note();
        for id in ["select", "show-links", "link-address-field"] {
            a.click(id);
            b.click(id);
        }
        a.fill_focused("#field");
        b.fill_focused("#field");
        a.click("apply-link-tool");
        b.click("apply-link-tool");
        let linked = a.component().get_note();
        assert_eq!(
            b.component().get("note").unwrap(),
            Value::StyledText(linked.clone())
        );
        assert_eq!(linked.text(), note.text());
        assert_eq!(
            linked.selection_link(0..linked.text().len()),
            Some("#field")
        );
        assert_eq!(linked.runs(), note.runs());
        assert_eq!(linked.paragraphs(), note.paragraphs());
        a.click("duplicate-tool");
        b.click("duplicate-tool");
        let repeated = a.component().get_note();
        assert_eq!(
            b.component().get("note").unwrap(),
            Value::StyledText(repeated.clone())
        );
        assert_eq!(repeated.text(), note.text().repeat(2));
        assert_eq!(a.component().get_selected(), note.text());
        a.click("undo");
        b.click("undo");
        assert_eq!(a.component().get_note(), linked);
        a.click("remove-link-tool");
        b.click("remove-link-tool");
        assert!(a.component().get_note().links().is_empty());
        assert_eq!(
            b.component().get("note").unwrap(),
            Value::StyledText(a.component().get_note())
        );
        a.click("undo");
        b.click("undo");
        a.click("undo");
        b.click("undo");
        assert_eq!(a.component().get_note(), note);
        assert_eq!(b.component().get("note").unwrap(), Value::StyledText(note));
    }
}

#[test]
fn rich_table_note_toolbar_operates_in_chinese_and_english_with_a_shared_history() {
    let _guard = word_meter::register().unwrap();
    let program = editor_program();
    for locale in ["zh-CN", "en-US"] {
        let lang = xrack::LocaleContext::default();
        lang.set_locale(locale).unwrap();
        let compiled = RichPad::new();
        let interpreted = program.create("RichPad").unwrap();
        xrack::Component::set_locale_context(&compiled, lang.clone());
        xrack::Component::set_locale_context(&interpreted, lang);
        let size = Size::new(960., 724.);
        let mut a = UiDriver::headless(compiled, size);
        let mut b = UiDriver::headless(interpreted, size);
        let original = a.component().get_note();
        for action in ["select", "show-table", "table-insert"] {
            a.click(action);
            b.click(action);
        }
        let blank = StyledText::table(2, 2).unwrap();
        assert_eq!(a.component().get_note(), blank);
        assert_eq!(
            b.component().get("note").unwrap(),
            Value::StyledText(blank.clone())
        );
        for (action, depth) in [
            ("table-insert", 2),
            ("show-cells", 2),
            ("cell-align", 2),
            ("undo", 2),
            ("cells-back", 2),
            ("undo", 1),
        ] {
            a.click(action);
            b.click(action);
            let note = a.component().get_note();
            assert_eq!(a.component().get_grid_depth(), depth, "{action}");
            assert_eq!(b.component().get("grid-depth").unwrap(), Value::Int(depth));
            assert_eq!(
                b.component().get("note").unwrap(),
                Value::StyledText(note.clone())
            );
            if action == "cell-align" {
                let cell = note.tables().nth(1).unwrap()[0].style.cell.unwrap();
                assert_eq!(cell.format.vertical, xrack::TextVerticalAlignment::Center);
                assert_eq!(
                    note.tables().next().unwrap()[0]
                        .style
                        .cell
                        .unwrap()
                        .format
                        .vertical,
                    xrack::TextVerticalAlignment::Top
                );
            }
        }
        assert_eq!(a.component().get_note(), blank);
        for (action, count) in [
            ("table-header-tool", 4),
            ("table-add-row", 6),
            ("table-add-col", 9),
            ("table-remove-col", 6),
            ("table-remove-row", 4),
            ("table-remove", 0),
            ("undo", 4),
            ("table-done", 4),
        ] {
            a.click(action);
            b.click(action);
            let note = a.component().get_note();
            assert_eq!(note.paragraphs().len(), count, "{locale} {action}");
            assert_eq!(
                b.component().get("note").unwrap(),
                Value::StyledText(note.clone()),
                "{locale} {action}"
            );
            if count > 0 {
                assert!(
                    note.paragraph_style_at(1).cell.unwrap().header,
                    "{locale} {action}"
                );
            }
        }
        for _ in 0..6 {
            a.click("undo");
            b.click("undo");
        }
        assert_eq!(a.component().get_note(), original);
        assert_eq!(
            b.component().get("note").unwrap(),
            Value::StyledText(original)
        );
    }
}

#[test]
fn rich_note_paragraph_font_and_cell_panels_share_focus_and_undo_in_both_locales() {
    let _guard = word_meter::register().unwrap();
    let program = editor_program();
    for locale in ["zh-CN", "en-US"] {
        let lang = xrack::LocaleContext::default();
        lang.set_locale(locale).unwrap();
        let compiled = RichPad::new();
        let interpreted = program.create("RichPad").unwrap();
        xrack::Component::set_locale_context(&compiled, lang.clone());
        xrack::Component::set_locale_context(&interpreted, lang);
        let size = Size::new(960., 724.);
        let mut a = UiDriver::headless(compiled, size);
        let mut b = UiDriver::headless(interpreted, size);
        let original = a.component().get_note();
        let mut click = |id: &str| {
            a.click(id);
            b.click(id);
            let value = a.component().get_note();
            assert_eq!(
                b.component().get("note").unwrap(),
                Value::StyledText(value.clone()),
                "{locale} {id}"
            );
            value
        };
        click("select");
        click("show-layout");
        assert_eq!(click("quote-tool").paragraph_style_at(0).quote_depth, 1);
        assert_eq!(click("undo"), original);
        assert_eq!(
            click("indent-tool")
                .paragraph_style_at(0)
                .first_line_indent
                .pixels(),
            28.
        );
        assert_eq!(click("undo"), original);
        assert_eq!(
            click("spacing-tool")
                .paragraph_style_at(0)
                .line_height
                .resolve(12.),
            18.
        );
        assert_eq!(click("undo"), original);
        click("advanced-type");
        assert!(click("overline-tool").runs()[0].style.overline);
        assert_eq!(click("undo"), original);
        assert_eq!(
            click("weight-tool").runs()[0]
                .style
                .font_weight
                .unwrap()
                .value(),
            600
        );
        assert_eq!(click("undo"), original);
        assert_eq!(
            click("axes-tool").runs()[0]
                .style
                .font_variations
                .as_ref()
                .unwrap()
                .value(b"wght"),
            Some(720.)
        );
        assert_eq!(click("undo"), original);
        click("type-done");
        click("show-table");
        let blank = click("table-insert");
        click("show-cells");
        let merged = click("merge-right");
        assert_eq!(merged.table_at(1).unwrap().len(), 3);
        assert_eq!(click("split-cell"), blank);
        assert_eq!(click("undo"), merged);
        assert_eq!(click("undo"), blank);
        assert_eq!(click("undo"), original);
    }
}
