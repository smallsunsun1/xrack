#![cfg(test)]

use studio_ui::{InspectorField, Studio};
mod gameplay_test;
mod projects;
mod studio_suites;
use xrack_game_editor as studio;
use xrack_runtime::{Component, Value};
use xrack_testing::{ContactButton, ContactPhase, PointerDevice, PointerStep, Size, UiDriver};

// Fluent isolates interpolated values with FSI/PDI. Compare the visible
// words and numbers while preserving the directional controls in the UI.
fn display_status(ui: &Studio) -> String {
    ui.get_status().replace(['\u{2068}', '\u{2069}'], "")
}

fn field<C: Component>(ui: &mut UiDriver<C>, slot: usize, id: &str) {
    let path = element_path(ui, slot, id);
    ui.click_at_path(&path);
}
fn element_path<C: Component>(ui: &UiDriver<C>, slot: usize, id: &str) -> Vec<usize> {
    fn visit(
        node: &xrack_runtime::Node,
        id: &str,
        path: &mut Vec<usize>,
        paths: &mut Vec<Vec<usize>>,
    ) {
        if node.element_id() == Some(id) {
            paths.push(path.clone());
        }
        for (index, child) in node.children.iter().enumerate() {
            path.push(index);
            visit(child, id, path, paths);
            path.pop();
        }
    }
    let mut paths = vec![];
    visit(ui.scene(), id, &mut vec![], &mut paths);
    paths.remove(slot)
}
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

fn lookup(ui: &mut UiDriver<Studio>, name: &str) -> Result<(), String> {
    if !ui.component().get_properties() {
        ui.click("inspect");
    }
    if !ui.component().get_catalog() {
        ui.click("catalog");
    }
    ui.click("filter");
    ui.fill_focused(name);
    assert!(!ui.component().get_empty_results(), "missing {name}");
    drag(ui, [1022., 145.], [1022., 145.])?;
    assert!(!ui.component().get_catalog());
    assert!(
        ui.component().get_component_name().starts_with(name),
        "{}",
        ui.component().get_component_name()
    );
    Ok(())
}

fn drop_model<C: Component>(
    ui: &mut UiDriver<C>,
    file: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use xrack_layout::{FileDragInput, Interaction, Point};
    let mut input = Interaction::default();
    let paths: std::sync::Arc<[String]> =
        vec![file.canonicalize()?.to_string_lossy().into_owned()].into();
    let point = Point { x: 720., y: 486. };
    let scope = input.file_drop_scope(ui.layout());
    let target = scope
        .target(ui.scene(), ui.layout(), point, &paths)
        .ok_or_else(|| {
            format!(
                "file drop not accepted: {:?}, {:?}, {:?}",
                ui.layout_at(&ui.path("model-drop")).map(|x| x.bounds),
                ui.node("model-drop").strings("file-extensions"),
                ui.node("model-drop").boolean("accept-files", false)
            )
        })?;
    for command in [
        FileDragInput::Moved {
            sequence: 1,
            point,
            paths: paths.clone(),
        },
        FileDragInput::Dropped {
            sequence: 1,
            point,
            paths,
            target,
        },
    ] {
        let events = input
            .file_drag_event(ui.scene(), ui.layout(), command)
            .events;
        ui.update(|app| {
            let scene = app.render_shared();
            for event in events {
                event.apply(app, &scene);
            }
        });
    }
    Ok(())
}

fn drag_payload(ui: &mut UiDriver<Studio>, from: [f32; 2], to: [f32; 2]) {
    use xrack_layout::{Interaction, Point};
    let mut input = Interaction::default();
    let end = Point { x: to[0], y: to[1] };
    input.arm_drag(
        ui.scene(),
        ui.layout(),
        Point {
            x: from[0],
            y: from[1],
        },
    );
    let motion = input.drag_motion(ui.scene(), ui.layout(), end, None);
    assert!(motion.captured);
    let drop = input.finish_drag(ui.scene(), ui.layout(), end, None);
    // Virtual delegates live on the prepared scene, not the source tree.
    let scene = ui.scene().clone();
    assert!(
        drop.events
            .iter()
            .any(|event| matches!(event.event, xrack_runtime::DragEvent::Dropped { .. })),
        "{drop:?}"
    );
    ui.update(|app| {
        for event in motion.events.into_iter().chain(drop.events) {
            let is_drop = matches!(event.event, xrack_runtime::DragEvent::Dropped { .. });
            let applied = event.apply(app, &scene);
            assert!(!is_drop || applied, "drop did not reach the drop target");
        }
    });
}

fn wait_for_import(ui: &mut UiDriver<Studio>) -> Result<(), String> {
    use std::time::{Duration, Instant};
    let until = Instant::now() + Duration::from_secs(10);
    while ui.component().get_import_busy() {
        if Instant::now() > until {
            return Err(format!(
                "asset job did not finish: {}",
                ui.component().get_notice()
            ));
        }
        ui.advance_time(Duration::from_millis(75));
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}

fn drain_cells(app: &mut Studio) -> Result<(), String> {
    use std::time::{Duration, Instant};
    let deadline = Instant::now() + Duration::from_secs(8);
    while app.get_scenery_pending() > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(4));
        app.invoke_action("world-poll".into());
    }
    if app.get_scenery_pending() != 0 {
        return Err("stream stalled".into());
    }
    Ok(())
}

fn event_scene(tag: &str) -> Result<std::path::PathBuf, Box<dyn std::error::Error>> {
    // PIDs can be reused between invocations. Each caller owns and removes
    // the scene directory after its final reopen.
    let dir = tempfile::Builder::new()
        .prefix(&format!("actor-events-{tag}-"))
        .tempdir()?
        .keep();
    let file = dir.join("scene.xrscene");
    let mut map = xrack_game::map::WorldMap::new([32, 20], [32, 32])?;
    let id = map.place("camp", [300, 300])?;
    map.set_components(
        id,
        [("Appearance".into(), [("yaw".into(), "10".into())].into())].into(),
    )?;
    std::fs::write(&file, map.to_scene()?)?;
    Ok(file)
}
