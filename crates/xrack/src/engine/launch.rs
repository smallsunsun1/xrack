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
    let mut args = std::env::args().skip(1);
    let mut headless = false;
    let mut level = None;
    while let Some(option) = args.next() {
        match option.as_str() {
            "--headless" => headless = true,
            "--level" if level.is_none() => {
                level = Some(
                    args.next()
                        .ok_or_else(|| io::Error::other("Missing level ID"))?,
                )
            }
            _ => return Err(io::Error::other(format!("Unexpected game option {option}"))),
        }
    }
    if headless {
        let map = game.load(root, level.as_deref())?;
        let live = game.headless(map, 60)?;
        println!("{}: {} ticks", game.id(), live.app.time().tick);
        return Ok(());
    }
    let game = game
        .request_scene()
        .prepare(|| game.load(root, level.as_deref()))?
        .activate();
    let status = game.app.scene_status();
    let ui = game.bind_screen(create());
    crate::platform::run_with_first_submission(ui, move || {
        status.acknowledge_frame();
    })
    .map_err(io::Error::other)
}

#[cfg(feature = "studio")]
fn connected<C: GameScreen>(game: &Game, create: impl FnOnce() -> C) -> io::Result<()> {
    use super::frames::Producer;
    use crate::game::studio::{self, FrameSize};
    let ui = create();
    let weak = ui.weak();
    let mut fields = crate::game::FieldBindings::default();
    C::bind_fields(&mut fields);
    let mut initial = Some(ui);
    let mut viewport = None;
    studio::serve_viewport(game, env!("CARGO_PKG_VERSION"), move |file, native| {
        let mut producer = None;
        if let Some(file) = file {
            let raster = FrameSize::default();
            let view = crate::platform::offscreen_view(
                initial
                    .take()
                    .ok_or_else(|| io::Error::other("Missing view"))?,
                raster.dimensions(),
                raster.scale(),
            )
            .map_err(io::Error::other)?;
            #[cfg(any(target_os = "linux", windows))]
            let opened = {
                let _ = native;
                Producer::external(file, view.gpu().0)
            };
            #[cfg(not(any(target_os = "linux", windows)))]
            let opened = Producer::with_density(file, view.gpu().0, native);
            match opened {
                Ok(p) => producer = Some(p),
                Err(e) => eprintln!("Shared texture unavailable: {e}"),
            }
            viewport = Some(view);
        }
        Ok((
            producer.is_some(),
            move |live: &crate::game::RunningGame, raster: FrameSize, slot: Option<usize>| {
                if let Some(ui) = initial.take() {
                    viewport = Some(
                        crate::platform::offscreen_view(ui, raster.dimensions(), raster.scale())
                            .map_err(io::Error::other)?,
                    );
                }
                let view = viewport
                    .as_mut()
                    .ok_or_else(|| io::Error::other("GPU viewport unavailable"))?;
                let mut ui = weak
                    .upgrade()
                    .ok_or_else(|| io::Error::other("Game window detached"))?;
                ui.present(live);
                fields.update(live, &mut ui);
                view.resize(raster.dimensions(), raster.scale())
                    .map_err(io::Error::other)?;
                if let Some(index) = slot {
                    let Some(writer) = producer.as_mut() else {
                        let pixels = view.snapshot().map_err(io::Error::other)?.rgba;
                        live.app.scene_status().acknowledge_frame();
                        return Ok(pixels);
                    };
                    writer.resize(view.gpu().0, raster)?;
                    writer.draw_view(view, index)?;
                    live.app.scene_status().acknowledge_frame();
                    return Ok(Vec::new());
                }
                let mut bytes = Vec::new();
                view.snapshot()
                    .map_err(io::Error::other)?
                    .write_png(&mut bytes)
                    .map_err(io::Error::other)?;
                live.app.scene_status().acknowledge_frame();
                Ok(bytes)
            },
        ))
    })
}
