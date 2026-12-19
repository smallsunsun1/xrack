//! Test the independently reloadable Ironwood HUD inside compiled Studio.
use xrack_game_editor as studio;
mod live_fixture;
use ironwood_game::{Arena, balance, viewport};
use std::{
    fs,
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};
use xrack_game::map::MapFile;
use xrack_runtime::{EventLoopError, EventLoopRegistration, KeyEvent};
use xrack_testing::{Size, UiDriver};

#[test]
fn reload_the_mounted_player_without_restarting_or_rebinding_the_match()
-> Result<(), Box<dyn std::error::Error>> {
    if !live_fixture::start()? {
        return Ok(());
    }
    let path = PathBuf::from(std::env::var_os("XRACK_LIVE_FILE").ok_or("Missing entry")?);
    let (tx, rx) = mpsc::channel();
    let _events = EventLoopRegistration::new(move |job| {
        tx.send(job).map_err(|_| EventLoopError::NotRunning)
    })?;
    let temp = tempfile::tempdir()?;
    let map = temp.path().join("battle.tmj");
    MapFile::new(&map).save(&balance::template(Arena::Ford)?)?;
    let (app, _scope) = studio::open_with_playtest(
        &map,
        &[],
        balance::register,
        Some(studio::Playtest {
            validate: balance::validate,
            palette: viewport::PALETTE,
            mirror_layout: true,
            viewport: Some(Box::new(viewport::Workspace::new())),
            launch: Box::new(|_| panic!("Expected inline play")),
        }),
    )?;
    let mut ui = UiDriver::headless(app, Size::new(1200., 740.));
    assert_eq!(ui.component().get_game_problem(), "");
    ui.click("play");
    assert!(ui.component().get_game_hot());
    ui.advance_frame(Duration::from_millis(100));
    ui.click("pie-resource");
    assert_eq!(ui.component().get_game_gold(), 550);
    let tick = ui.component().get_game_tick();
    let generation = ui.component().get_game_version();
    let x = ui.bounds("key-base").x;
    let source = fs::read_to_string(&path)?;
    let changed = source.replace(
        "key-base := CouncilKey { x: 128px;",
        "key-base := CouncilKey { x: 121px;",
    );
    assert_ne!(source, changed);
    fs::write(&path, changed)?;
    let deadline = Instant::now() + Duration::from_secs(25);
    while ui.component().get_game_version() == generation {
        let job = rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))?;
        ui.update(|_| job());
        ui.advance_frame(Duration::from_millis(50));
    }
    assert!(ui.component().get_game_tick() > tick);
    assert_eq!(ui.component().get_game_gold(), 550);
    assert!(ui.bounds("key-base").x < x);
    ui.click("key-base");
    ui.dispatch_focus_key(
        &KeyEvent {
            key: "w".into(),
            ..Default::default()
        },
        true,
    );
    ui.advance_frame(Duration::from_millis(50));
    assert_eq!(ui.component().get_game_gold(), 525);
    ui.click("pie-stop");
    assert!(!ui.component().get_dirty());
    Ok(())
}
