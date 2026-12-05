mod table_workload;

use std::time::Duration;
use table_workload::{GRID, ROW_COUNT, VIEWPORT, aot, interpreted, scroll, update_visible};
use xrack_interpreter::HostValue;
use xrack_runtime::{Component, VecModel};
use xrack_testing::{ActivationKey, TableEditCommit, TargetError, UiDriver};

#[test]
fn module_package_can_move_with_its_sources_resources_and_aot_output()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{fs, path::PathBuf};

    let root = std::env::var_os("TEST_TMPDIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join(format!("xrack-module-{}", std::process::id()));
    fs::create_dir(&root)?;
    let source = root.join("source");
    fs::create_dir(&source)?;
    fs::write(
        source.join("icon.svg"),
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="red"/></svg>"#,
    )?;
    fs::write(
        source.join("body.xr"),
        r#"
        export component Card inherits Rectangle {
            Image { source <- @image-url("icon.svg"); }
        }
    "#,
    )?;
    let entry = source.join("library.xr");
    fs::write(
        &entry,
        r#"
        import { Card } from "body.xr";
        export component Badge inherits Card {
            out property <int> answer: 42;
        }
    "#,
    )?;
    let staging = root.join("build");
    let manifest = xrack_compiler::pack_module(&entry, &staging, None, None)?;
    assert_eq!(manifest.components, ["Badge"]);
    assert!(staging.join(&manifest.rust).is_file());
    let installed = root.join("installed");
    fs::rename(&staging, &installed)?;
    fs::remove_dir_all(&source)?;

    let program = xrack_interpreter::load_module_package(&installed)?;
    let instance = program.create("Badge")?;
    assert_eq!(instance.get("answer")?, HostValue::Int(42));
    assert!(
        instance.render().children[0]
            .image_asset("source")
            .is_some()
    );
    let importer = r#"
        import { Badge as AppBadge } from "installed/xrack-module.json";
        export component UI inherits Window { AppBadge {} }
    "#;
    let dependent = root.join("app.xr");
    fs::write(&dependent, importer)?;
    let compiled = xrack_compiler::compile(importer, &dependent.to_string_lossy())?;
    assert!(compiled.rust.to_string().contains("UI"));
    fs::remove_dir_all(&root)?;
    Ok(())
}

fn exercise_table<C: Component>(
    component: C,
    rows: VecModel<String>,
) -> Result<usize, Box<dyn std::error::Error>> {
    let mut ui = UiDriver::headless(component, VIEWPORT);
    let first_key = rows.row_key(0).ok_or("missing first model key")?;
    assert!(ui.find_row_path(GRID, first_key, None).is_ok());
    assert!(matches!(
        ui.find_row_path(GRID, first_key, Some("missing")),
        Err(TargetError::Missing(_))
    ));
    assert!(matches!(
        ui.find_path("missing"),
        Err(TargetError::Missing(_))
    ));

    for _ in 0..12 {
        scroll(&mut ui);
    }
    assert!(matches!(
        ui.find_row_path(GRID, first_key, None),
        Err(TargetError::Missing(_))
    ));
    let row = update_visible(&mut ui, &rows, 42);
    let key = rows.row_key(row).ok_or("missing updated model key")?;
    let path = ui.find_table_cell_path(GRID, key, 0)?;
    assert_eq!(
        ui.scene().at_path(&path).and_then(|cell| cell.text("text")),
        Some("Updated 042")
    );
    assert!(ui.node(GRID).children.len() < 30);
    assert_eq!(
        ui.node(GRID).list.map(|list| list.row_count),
        Some(ROW_COUNT)
    );

    ui.click_at_path(&path);
    assert_eq!(
        ui.input()
            .focused
            .as_ref()
            .and_then(|target| target.row_key),
        Some(key)
    );
    assert!(
        ui.node(GRID)
            .table_selection
            .as_ref()
            .is_some_and(|selection| selection.contains_cell(key, 0))
    );
    assert!(ui.begin_table_edit());
    ui.fill_focused("Edited by keyboard");
    assert_eq!(ui.finish_table_edit(), TableEditCommit::Changed);
    assert_eq!(rows.row(row).as_deref(), Some("Edited by keyboard"));

    // Keep the model's row key when its source index changes.
    rows.insert(0, "New first row".into());
    ui.update(|_| {});
    assert_eq!(rows.row_index(key), Some(row + 1));
    let path = ui.find_table_cell_path(GRID, key, 0)?;
    assert_eq!(
        ui.scene().at_path(&path).and_then(|cell| cell.text("text")),
        Some("Edited by keyboard")
    );
    Ok(row)
}

#[test]
fn scroll_update_and_edit_the_same_row_on_both_backends() -> Result<(), Box<dyn std::error::Error>>
{
    let (compiled, model) = aot();
    let compiled_row = exercise_table(compiled, model)?;
    let (instance, model) = interpreted()?;
    assert_eq!(exercise_table(instance, model)?, compiled_row);
    Ok(())
}

fn exercise_timers<C: Component>(component: C, counts: impl Fn(&C) -> (i64, i64)) {
    let mut ui = UiDriver::headless(component, VIEWPORT);
    ui.tab();
    assert_eq!(ui.focused(), Some("start"));
    assert!(ui.activate(ActivationKey::Enter));
    assert_eq!(ui.focused(), Some("editor"));
    assert_eq!(counts(ui.component()), (0, 0));
    ui.advance_time(Duration::from_millis(49));
    assert_eq!(counts(ui.component()), (0, 1));
    ui.advance_time(Duration::from_millis(1));
    assert_eq!(counts(ui.component()), (1, 1));
    ui.advance_time(Duration::from_secs(1));
    assert_eq!(counts(ui.component()), (1, 2));
}

#[test]
fn keyboard_and_virtual_timers_work_on_both_backends() -> Result<(), Box<dyn std::error::Error>> {
    let (compiled, _) = aot();
    exercise_timers(compiled, |ui| (ui.get_ticks(), ui.get_heartbeats()));
    let (instance, _) = interpreted()?;
    exercise_timers(instance, |ui| {
        let read = |name| match ui.get(name).unwrap() {
            HostValue::Int(count) => count,
            value => panic!("expected an integer, got {value:?}"),
        };
        (read("ticks"), read("heartbeats"))
    });
    Ok(())
}

#[test]
fn action_trace_keeps_source_row_and_result_across_backends()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{cell::RefCell, fs, path::PathBuf, rc::Rc, time::Instant};
    use xrack_runtime::{
        action_trace::{self, ActionContext, Origin, Recorder},
        frame_profile::{Capture, Frame, micros},
    };

    type Calls = Rc<RefCell<Vec<(String, ActionContext)>>>;
    fn run<C: Component>(
        backend: &str,
        component: C,
        model: VecModel<String>,
        calls: Calls,
    ) -> Result<Vec<(String, String, String, String)>, Box<dyn std::error::Error>> {
        let mut ui = UiDriver::headless(component, VIEWPORT);
        let started = Instant::now();
        let recorder = Recorder::new(1, started);
        let mut capture = Capture::new(16_667);
        for index in 0..2 {
            let key = model.row_key(index).ok_or("missing row")?;
            let path = ui.find_row_path(GRID, key, Some("refresh-button"))?;
            let node = ui.scene().at_path(&path).ok_or("missing button")?.clone();
            let click_started = Instant::now();
            assert!(
                recorder.dispatch_click(&node, Some(key), Origin::Mouse, 0, || {
                    ui.click_at_path(&path);
                    calls.borrow().len() == index + 1
                })
            );
            let frame = capture.record(Frame {
                at_us: micros(started.elapsed()),
                preparation: xrack_runtime::frame_profile::Preparation {
                    micros: micros(click_started.elapsed()),
                    ..Default::default()
                },
                ..Default::default()
            });
            recorder.submit(frame.number);
        }

        let (name, action) = calls
            .borrow()
            .first()
            .cloned()
            .ok_or("click lost its action")?;
        let result_started = Instant::now();
        action.in_scope(|| {
            assert!(model.set_row(0, format!("{name} updated")));
            ui.update(|_| {});
            action_trace::mark_update();
        });
        let frame = capture.record(Frame {
            at_us: micros(started.elapsed()),
            preparation: xrack_runtime::frame_profile::Preparation {
                micros: micros(result_started.elapsed()),
                ..Default::default()
            },
            ..Default::default()
        });
        recorder.submit(frame.number);

        let mut actions = Vec::new();
        recorder.write_csv(&mut actions)?;
        if let Some(directory) = std::env::var_os("TEST_UNDECLARED_OUTPUTS_DIR") {
            let directory = PathBuf::from(directory);
            fs::write(
                directory.join(format!("actions-{backend}.actions.csv")),
                &actions,
            )?;
            capture.write_csv(fs::File::create(
                directory.join(format!("actions-{backend}.csv")),
            )?)?;
        }
        let actions = String::from_utf8(actions)?;
        let rows: Vec<Vec<&str>> = actions
            .lines()
            .skip(1)
            .map(|row| row.split(',').collect())
            .collect();
        assert_eq!(rows.len(), 3, "{actions}");
        assert_eq!(&rows[0][..3], ["1", "1", "click"]);
        assert_eq!(&rows[1][..3], ["2", "2", "click"]);
        assert_eq!(&rows[2][..3], ["3", "1", "result"]);
        assert!(!rows[0][10].is_empty(), "{actions}");
        assert_ne!(rows[0][10], rows[1][10], "{actions}");
        assert_ne!(rows[0][11], rows[1][11], "{actions}");
        assert_eq!(rows[0][11], rows[2][11], "{actions}");
        assert_eq!(rows[0][7], "\"TraceTableCell\"");
        assert_eq!(rows[0][8], "\"refresh-button\"");
        assert!(rows[0][12].ends_with("table_workload.xr\""), "{actions}");
        assert!(rows[0][15].ends_with("table_workload.xr\""), "{actions}");
        assert_eq!(
            rows[0][13].parse::<usize>()? + 4,
            rows[0][16].parse::<usize>()?
        );
        assert_eq!(rows[0][13..15], rows[1][13..15]);
        Ok(rows
            .into_iter()
            .map(|row| {
                (
                    row[7].to_owned(),
                    row[8].to_owned(),
                    row[13].to_owned(),
                    row[16].to_owned(),
                )
            })
            .collect())
    }

    let aot_calls = Calls::default();
    let aot_events = aot_calls.clone();
    let mut compiled = table_workload_ui::TraceTable::new();
    compiled.set_records(vec!["Alpha".into(), "Beta".into()]);
    compiled.on_refresh_record(move |name| {
        if let Some(action) = action_trace::current() {
            aot_events.borrow_mut().push((name, action));
        }
    });
    let model = compiled.model_records();
    let aot_sources = run("aot", compiled, model, aot_calls)?;

    let compilation =
        xrack_compiler::compile(include_str!("table_workload.xr"), "tests/table_workload.xr")?;
    let instance = xrack_interpreter::load_mlir(&compilation.mlir)?.create("TraceTable")?;
    let model = instance.string_model("records")?;
    model.push("Alpha".into());
    model.push("Beta".into());
    let interpreted_calls = Calls::default();
    let interpreted_events = interpreted_calls.clone();
    instance.on(
        "refresh-record",
        Rc::new(move |arguments| {
            if let [xrack_runtime::Value::String(name)] = arguments
                && let Some(action) = action_trace::current()
            {
                interpreted_events
                    .borrow_mut()
                    .push((name.to_string(), action));
            }
            Ok(None)
        }),
    )?;
    let interpreter_sources = run("interpreter", instance, model, interpreted_calls)?;
    assert_eq!(aot_sources, interpreter_sources);
    Ok(())
}
