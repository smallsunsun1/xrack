//! One component drives both the standalone window and Studio's GPU viewport.
use crate::game::Game;
use std::{io, path::Path};

pub use xrack_game::GameScreen;
/// Keep the host-side bridge out of release binaries unless explicitly enabled.
/// A packaged player loads its adjacent content before looking for development data.
pub fn run_game<C: GameScreen>(
    game: Game,
    development_root: &Path,
    create: impl FnOnce() -> C,
) -> io::Result<()> {
    let arg = std::env::args_os().nth(1);
    if arg.as_deref() == Some(std::ffi::OsStr::new("--studio-ipc")) {
        #[cfg(feature = "studio")]
        return connected(&game, create);
        #[cfg(not(feature = "studio"))]
        return Err(io::Error::other(
            "Build the game with the studio feature to connect",
        ));
    }
    let installed = std::env::current_exe()?.with_file_name("content.xrgame");
    let root = if installed.exists() {
        &installed
    } else {
        development_root
    };
    let map = game.load(root, None)?;
    if arg.as_deref() == Some(std::ffi::OsStr::new("--headless")) {
        let live = game.headless(map, 60)?;
        println!("{}: {} ticks", game.id(), live.app.time().tick);
        return Ok(());
    }
    let ui = game.start(map)?.bind_screen(create());
    crate::run(ui).map_err(io::Error::other)
}

#[cfg(feature = "studio")]
fn connected<C: GameScreen>(game: &Game, create: impl FnOnce() -> C) -> io::Result<()> {
    let ui = create();
    let weak = ui.weak();
    // Defer graphics initialization until the first frame. Inspection and
    // packaging still work on a headless machine with no graphics adapter.
    let mut initial = Some(ui);
    let mut viewport = None;
    crate::game::studio::serve(game, env!("CARGO_PKG_VERSION"), move |live, raster| {
        let size = raster.dimensions();
        let scale = raster.scale();
        if let Some(ui) = initial.take() {
            viewport =
                Some(crate::platform::offscreen_view(ui, size, scale).map_err(io::Error::other)?);
        }
        let view = viewport
            .as_mut()
            .ok_or_else(|| io::Error::other("GPU viewport unavailable"))?;
        let mut ui = weak
            .upgrade()
            .ok_or_else(|| io::Error::other("Game window detached"))?;
        ui.present(live);
        view.resize(size, scale).map_err(io::Error::other)?;
        let mut bytes = Vec::new();
        view.snapshot()
            .map_err(io::Error::other)?
            .write_png(&mut bytes)
            .map_err(io::Error::other)?;
        Ok(bytes)
    })
}
