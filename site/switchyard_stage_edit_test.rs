use std::{path::Path, time::Duration};
use switchyard_stage::SwitchyardRidge;
use xrack_interpreter::Program;
use xrack_runtime::Value;
use xrack_testing::{Size, UiDriver};

const RIDGE: &str =
    include_str!("../crates/xrack-lsp/vscode/templates/switchyard/ui/ridge.xrstage");
const GAME: &str = include_str!("../crates/xrack-lsp/vscode/templates/switchyard/ui/switchyard.xr");
const ENTRY: &str = "crates/xrack-lsp/vscode/templates/switchyard/ui/switchyard.xr";

#[test]
fn editing_preserves_the_run_and_rejects_pickups_that_require_the_locked_exit()
-> Result<(), Box<dyn std::error::Error>> {
    // Use the same standard module directory as the AOT generator.
    let preview = xrack_compiler::prepare_preview_with_ui_modules(
        GAME,
        ENTRY,
        Default::default(),
        Some(Path::new("crates/xrack/ui")),
    )?;
    let live = Program::from_module(&preview.module)?.create("SwitchyardRidge")?;
    live.set("stage-text", RIDGE.to_owned().into())?;
    assert_eq!(live.invoke("load-stage", &[])?, Some(true.into()));
    let mut aot = SwitchyardRidge::new();
    aot.set_stage_text(RIDGE.into());
    assert!(aot.invoke_load_stage());
    let size = Size::new(760.0, 476.0);
    let mut aot = UiDriver::headless(aot, size);
    let mut live = UiDriver::headless(live, size);
    aot.click("down-button");
    live.click("down-button");
    for _ in 0..4 {
        aot.advance_frame(Duration::from_millis(17));
        live.advance_frame(Duration::from_millis(17));
    }
    assert_eq!(aot.component().get_cell(), 15);
    assert_eq!(aot.component().get_energy(), 1);

    let valid = RIDGE.replace("# . . . . . #", "# # . . . . #");
    let trapped = RIDGE
        .replace("# S . . G . #", "# S # . G . #")
        .replace("# . # . . . #", "# . # # . . #");
    for (draft, accepted) in [(valid, true), (trapped, false)] {
        aot.update(|game| assert_eq!(game.invoke_reload_stage(draft.clone()), accepted));
        let mut outcome = None;
        live.update(|game| outcome = Some(game.invoke("reload-stage", &[draft.into()])));
        assert_eq!(
            outcome.ok_or("missing reload result")??,
            Some(accepted.into())
        );
        let app = aot.component();
        assert_eq!(app.get_cell(), 15);
        assert_eq!(app.get_moves(), 1);
        assert_eq!(app.get_energy(), 1);
        assert_eq!(
            app.get_stage_error(),
            if accepted {
                ""
            } else {
                "A route must reach every energy cell before entering the exit."
            }
        );
        let values: [(&str, Value); 4] = [
            ("cell", app.get_cell().into()),
            ("moves", app.get_moves().into()),
            ("energy", app.get_energy().into()),
            ("stage-error", app.get_stage_error().into()),
        ];
        for (name, value) in values {
            assert_eq!(live.component().get(name)?, value);
        }
        assert_eq!(live.component().take_error(), None);
    }

    // The first edit stays in force even though the next draft was rejected.
    aot.click("down-button");
    live.click("down-button");
    for _ in 0..4 {
        aot.advance_frame(Duration::from_millis(17));
        live.advance_frame(Duration::from_millis(17));
    }
    assert_eq!(aot.component().get_status(), "Wall ahead.");
    assert_eq!(
        live.component().get("status")?,
        "Wall ahead.".to_owned().into()
    );
    Ok(())
}
