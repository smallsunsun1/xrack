use tree_ui::{
    DirectionalTreeDemo, TreeBatchSelectionDemo, TreeBranchesDemo, TreeCommandsDemo, TreeDemo,
    TreeDisclosureDemo, VisibilityTreeDemo,
};

fn branch_move_demo() -> tree_ui::BranchMoveDemo {
    use std::{cell::Cell, rc::Rc};
    let mut ui = tree_ui::BranchMoveDemo::new();
    let captured = Rc::new(Cell::new(None));
    let begin = captured.clone();
    let weak = ui.as_weak();
    ui.on_begin_move(move |key| {
        begin.set(weak.upgrade().and_then(|ui| {
            let tree = ui.tree_snapshot("directory")?;
            tree.rows().get(tree.visible_index(key)?).copied()
        }));
    });
    let pending = captured.clone();
    let weak = ui.as_weak();
    ui.on_move_into(move |key, parent| {
        let Some(source) = pending.take().filter(|item| item.key == key) else {
            return false;
        };
        let Some(ui) = weak.upgrade() else {
            return false;
        };
        let Some(tree) = ui.tree_snapshot("directory") else {
            return false;
        };
        let files = ui.model_files();
        let destination = if parent == -1 {
            None
        } else {
            let Some(item) = tree
                .visible_index(parent)
                .and_then(|index| tree.rows().get(index))
            else {
                return false;
            };
            if !files.row(item.model_index).is_some_and(|file| file.folder) {
                return false;
            }
            Some(*item)
        };
        tree.reparent(
            &files,
            source,
            destination,
            |file| (file.key, file.parent),
            |file, key| file.parent = key,
        )
    });
    ui.on_finish_move(move || captured.set(None));
    ui.invoke_initialize();
    ui
}

fn main() -> std::process::ExitCode {
    let result = if std::env::args().nth(1).as_deref() == Some("--move") {
        xrack_platform_winit::run(branch_move_demo())
    } else if std::env::args().nth(1).as_deref() == Some("--commands") {
        xrack_platform_winit::run(TreeCommandsDemo::new())
    } else if std::env::args().nth(1).as_deref() == Some("--batch-selection") {
        xrack_platform_winit::run(TreeBatchSelectionDemo::new())
    } else if std::env::args().nth(1).as_deref() == Some("--rtl-tree") {
        xrack_platform_winit::run(DirectionalTreeDemo::new())
    } else if std::env::args().nth(1).as_deref() == Some("--disclosure") {
        xrack_platform_winit::run(TreeDisclosureDemo::new())
    } else if std::env::args().nth(1).as_deref() == Some("--branches") {
        let mut ui = TreeBranchesDemo::new();
        ui.invoke_initialize();
        xrack_platform_winit::run(ui)
    } else if std::env::args().nth(1).as_deref() == Some("--visibility") {
        let mut ui = VisibilityTreeDemo::new();
        let records = ui.model_records();
        ui.on_toggle_branch(move || {
            if let Some(mut branch) = records.row(1) {
                branch.visibility.shown = !branch.visibility.shown;
                records.set_row(1, branch);
            }
        });
        ui.invoke_initialize();
        xrack_platform_winit::run(ui)
    } else {
        let mut ui = TreeDemo::new();
        let records = ui.model_records();
        ui.on_sort_requested(move || {
            records.sort_by(|a, b| a.label.cmp(&b.label));
        });
        xrack_platform_winit::run(ui)
    };
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
