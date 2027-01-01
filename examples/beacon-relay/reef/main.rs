//! Breakwater uses the same external assets and callbacks in a standalone
//! window, headless playthrough and GPU snapshot.
mod assets;
mod course;
mod garden;
#[cfg(test)]
mod tests;

use art::Result;
use clap::Parser;
use garden::Garden;
use reef_ui::Breakwater;
use std::{cell::RefCell, path::PathBuf, rc::Rc};
use xrack::{
    effects::{self, art as view},
    game::{art2d as art, vfx as fx},
};
use xrack_runtime::SceneScope;

#[derive(Parser)]
struct Options {
    /// Locale tag such as zh-CN or en-US.
    #[arg(long)]
    locale: Option<String>,
    /// Play through the level without opening a desktop window.
    #[arg(long)]
    check: bool,
    /// Render a full window PNG instead of opening the window.
    #[arg(long)]
    snapshot: Option<PathBuf>,
    /// Follow the first waypoint for this many fixed steps.
    #[arg(long,default_value_t=0,value_parser=clap::value_parser!(u32).range(0..=1800))]
    ticks: u32,
    #[arg(long)]
    indirect: bool,
    #[arg(long)]
    ribbon: bool,
}
struct Window {
    ui: Breakwater,
    _scope: SceneScope,
    _world: effects::Binding,
    _effects: effects::Binding,
}
fn refresh(ui: &mut Breakwater, garden: &Garden) -> Result<()> {
    garden.paint()?;
    let g = &garden.game;
    ui.set_total(g.total as i64);
    ui.set_score((g.total - g.remaining.len()) as i64);
    ui.set_seconds(g.steps as f64 / 60.);
    ui.set_charge(1. - f64::from(g.recharge) / 52.);
    ui.set_won(g.won);
    ui.set_indirect(g.indirect);
    ui.set_generation(ui.get_generation().wrapping_add(1));
    Ok(())
}
fn apply(
    ui: &mut Breakwater,
    state: &RefCell<Garden>,
    edit: impl FnOnce(&mut Garden) -> Result<()>,
) {
    let mut garden = state.borrow_mut();
    match edit(&mut garden).and_then(|_| refresh(ui, &garden)) {
        Ok(()) => ui.set_error_text(String::new()),
        Err(err) => {
            ui.set_error_text(err);
            ui.set_realtime(false);
        }
    }
}
fn mount(garden: Garden, locale: Option<&str>, realtime: bool) -> Result<Window> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let key = COUNTER.fetch_add(1, Ordering::Relaxed);
    let world = format!("reef-{key}-world");
    let particles = format!("reef-{key}-particles");
    let world_handle = view::Stage::register(&world, garden.viewport.clone())?;
    let effects_handle = garden.current.register(&particles)?;
    let mut ui = Breakwater::new();
    if let Some(tag) = locale {
        let context = xrack_runtime::LocaleContext::default();
        context.set_locale(tag)?;
        xrack_runtime::ComponentExt::set_locale_context(&ui, context);
    }
    ui.set_world(world);
    ui.set_particles(particles);
    ui.set_realtime(realtime);
    refresh(&mut ui, &garden)?;
    let mut scope = SceneScope::new();
    let state = Rc::new(RefCell::new(garden));
    let copy = state.clone();
    scope.keep(ui.action().connect_component(ui.as_weak(), move |ui, op| {
        apply(ui, &copy, |garden| garden.command(op));
    }));
    let copy = state.clone();
    scope.keep(
        ui.target()
            .connect_component(ui.as_weak(), move |ui, (x, y)| {
                apply(ui, &copy, |garden| {
                    garden.game.aim([*x as f32, *y as f32]);
                    Ok(())
                });
            }),
    );
    scope.keep(
        ui.step()
            .connect_component(ui.as_weak(), move |ui, (x, y)| {
                apply(ui, &state, |garden| garden.step([*x as f32, *y as f32]));
            }),
    );
    Ok(Window {
        ui,
        _scope: scope,
        _world: world_handle,
        _effects: effects_handle,
    })
}
fn go(garden: &mut Garden, point: art::Point) -> Result<()> {
    if !garden.game.aim(point) {
        return Err(format!("No route to {point:?}"));
    }
    for _ in 0..620 {
        garden.step([0.; 2])?;
        let game = &garden.game;
        if game.won || course::distance(point, game.at) < 4. {
            garden.paint()?;
            return Ok(());
        }
    }
    Err(format!(
        "Stopped at {:?} while swimming to {point:?}",
        garden.game.at
    ))
}
fn complete(garden: &mut Garden) -> Result<()> {
    go(garden, [112., 154.])?;
    if garden.game.crates == 0 {
        return Err("The crate did not break".into());
    }
    garden.command("outfit")?;
    while !garden.game.remaining.is_empty() {
        let game = &garden.game;
        let start = game.remaining.len();
        let mut points = game
            .remaining
            .iter()
            .map(|&cell| game.world.layout.center(cell))
            .collect::<Vec<_>>();
        points.sort_by(|&a, &b| {
            course::distance(a, game.at).total_cmp(&course::distance(b, game.at))
        });
        let next = points
            .into_iter()
            .find(|&p| garden.game.aim(p))
            .ok_or("Unreachable crystal")?;
        go(garden, next)?;
        if garden.game.remaining.len() >= start {
            return Err(format!("Uncollected crystal at {next:?}"));
        }
    }
    go(garden, course::EXIT)?;
    if !garden.game.won {
        return Err("Exit stayed locked".into());
    }
    Ok(())
}
fn run(opts: Options) -> Result<()> {
    let mut garden = Garden::load()?;
    if opts.indirect {
        garden.command("light")?;
    }
    garden.game.outfit = opts.ribbon;
    if opts.check {
        complete(&mut garden)?;
        let g = &garden.game;
        println!(
            "Passage clear. Crystals {}. Crates {}. Ticks {}.",
            g.total, g.crates, g.steps
        );
    } else if opts.ticks > 0 {
        garden.game.aim([112., 154.]);
        for _ in 0..opts.ticks {
            garden.step([0.; 2])?;
        }
    }
    let window = mount(
        garden,
        opts.locale.as_deref(),
        !opts.check && opts.snapshot.is_none(),
    )?;
    if let Some(path) = opts.snapshot {
        use xrack_renderer_wgpu::{Renderer, preview::PreviewScene};
        if path.extension().is_none_or(|ext| ext != "png") {
            return Err("Snapshot must be a .png".into());
        }
        let mut renderer = pollster::block_on(Renderer::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))
        .map_err(|e| e.to_string())?;
        let frame = PreviewScene::new(Box::new(window.ui))
            .snapshot_at_scale(&mut renderer, 1)
            .map_err(|e| e.to_string())?;
        let mut png = Vec::new();
        frame.write_png(&mut png).map_err(|e| e.to_string())?;
        std::fs::write(path, png).map_err(|e| e.to_string())?;
    } else if !opts.check {
        xrack_platform_winit::run(window.ui)?;
    }
    Ok(())
}
fn main() -> std::process::ExitCode {
    match run(Options::parse()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
