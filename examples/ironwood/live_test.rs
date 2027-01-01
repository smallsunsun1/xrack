//! Run the real file watcher against a private source tree. Never edit runfiles.
use std::{
    fs,
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};
mod live_fixture;
use xrack_runtime::{ComponentExt, EventLoopError, EventLoopRegistration};
use xrack_testing::{Size, UiDriver};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

#[test]
fn a_saved_layout_edit_keeps_the_match_and_signal_connections() -> Result {
    if !live_fixture::start()? {
        return Ok(());
    }
    let path = PathBuf::from(std::env::var_os("XRACK_LIVE_FILE").ok_or("missing live entry")?);
    let (tx, rx) = mpsc::channel();
    let _events = EventLoopRegistration::new(move |job| {
        tx.send(job).map_err(|_| EventLoopError::NotRunning)
    })?;
    let (game, _session) = ironwood_game::launch(false);
    let mut ui = UiDriver::headless(game, Size::new(1280., 720.));
    assert!(ui.component().get_has_river() && ui.component().get_river_mesh().is_loaded());
    ui.click("key-base");
    ui.dispatch_focus_key(
        &xrack_runtime::KeyEvent {
            key: "w".into(),
            ..Default::default()
        },
        true,
    );
    assert_eq!(ui.component().get_gold(), 160);
    let generation = ui.component().source_generation();
    let original = fs::read_to_string(&path)?;
    let original_x = ui.bounds("key-base").x;
    let edit = live_fixture::shift_keep_key(&original, 3)?;
    assert_ne!(original, edit);
    let start = Instant::now();
    fs::write(&path, edit)?;
    while ui.component().source_generation() == generation {
        let remaining = Duration::from_secs(15)
            .checked_sub(start.elapsed())
            .ok_or("watcher timed out")?;
        let job = rx.recv_timeout(remaining)?;
        ui.update(|_| job());
    }
    eprintln!("Ironwood saved edit applied in {:?}", start.elapsed());
    assert_eq!(ui.component().get_gold(), 160);
    assert!(!ui.component().get_figures().is_empty());
    ui.advance_frame(Duration::from_millis(50));
    assert_eq!(ui.bounds("key-base").x, original_x - 3.);
    ui.click("key-base");
    ui.dispatch_focus_key(
        &xrack_runtime::KeyEvent {
            key: "w".into(),
            ..Default::default()
        },
        true,
    );
    assert_eq!(ui.component().get_gold(), 135);
    assert_eq!(ui.component().get_last_order(), "w");
    // Change only an image. Binary resources must not be read as .xr sources.
    let icon = path.with_file_name("assets").join("chassis.svg");
    let mut svg = fs::read_to_string(&icon)?;
    svg.push('\n');
    let generation = ui.component().source_generation();
    fs::write(icon, svg)?;
    let start = Instant::now();
    while ui.component().source_generation() == generation {
        let remaining = Duration::from_secs(15)
            .checked_sub(start.elapsed())
            .ok_or("asset watcher timed out")?;
        let job = rx.recv_timeout(remaining)?;
        ui.update(|_| job());
    }
    assert_eq!(ui.component().get_gold(), 135);
    // A reload must preserve both host callbacks and the simulation barrier.
    ui.update(|app| {
        app.set_smooth_motion(true);
        app.set_threaded_simulation(true);
    });
    let submitted = std::rc::Rc::new(std::cell::Cell::new(false));
    let observed = submitted.clone();
    let _spy =
        ui.component()
            .frame()
            .connect_component(ui.component().as_weak(), move |game, ()| {
                if game.get_step_pending() {
                    observed.set(true);
                }
            });
    for _ in 0..4 {
        ui.advance_frame(Duration::from_millis(50));
    }
    ui.click("key-p");
    assert!(submitted.get());
    assert!(ui.component().get_paused());
    assert!(!ui.component().get_step_pending());
    Ok(())
}
