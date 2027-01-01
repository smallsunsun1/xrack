//! Play an authored stage directly from its external content directory.
//! Changing the stage, sprite pages, graphs or recordings requires no relink.
use super::*;
use effects::stage2d::Production;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::{cell::RefCell, rc::Rc, sync::Arc};
#[cfg(not(target_arch = "wasm32"))]
use xrack::game::stage2d::{Scene, Take};
use xrack_runtime::SceneScope;

#[cfg(not(target_arch = "wasm32"))]
pub fn run(input: &Path, opts: &Options) -> Result<()> {
    let file = if input.is_file() {
        input.to_path_buf()
    } else {
        let bundled = assets::Source::locate()?;
        let key = input.to_str().ok_or("Invalid stage path")?;
        xrack::game::stage2d::asset("", key)?;
        Path::new(&bundled.sounds()).join(key)
    };
    let file = file
        .canonicalize()
        .map_err(|e| format!("Missing stage {}: {e}", file.display()))?;
    let root = file.parent().ok_or("Stage has no directory")?;
    let dir = root.to_path_buf();
    let read = move |key: &str| -> Result<Vec<u8>> {
        let root = dir.as_path();
        xrack::game::stage2d::asset("", key)?;
        let item = root
            .join(key)
            .canonicalize()
            .map_err(|e| format!("{key}: {e}"))?;
        if !item.starts_with(root) {
            return Err("Stage asset outside project".into());
        }
        std::fs::read(item).map_err(|e| e.to_string())
    };
    let scene = Scene::decode(&std::fs::read(&file).map_err(|e| e.to_string())?)?;
    let tier = fx::DeviceTier::parse(&opts.tier)?;
    let mut player = Production::open(scene, tier, read)?;
    if let Some(file) = &opts.take {
        let take = Take::decode(
            &player.plan,
            &std::fs::read(file).map_err(|e| e.to_string())?,
        )?;
        player.use_take(Some(Arc::new(take)))?;
    }
    let max = player.plan.scene.duration;
    let tick = if opts.check && opts.snapshot.is_none() && opts.ticks == 0 {
        max
    } else {
        opts.ticks
    };
    if opts.check {
        player.advance(tick)?;
    } else {
        player.seek(tick)?;
    }
    println!(
        "Stage {:?}   {tick}/{max}   {:?}   {} actors, {} skill instances, {} particles, {} broken tiles, {} pieces, {} water impulses, {} solid contacts, {} water entries, {} sounds, {:.4} m3.",
        file.file_name().unwrap_or_default(),
        tier,
        player.plan.scene.actors.len(),
        player.players.len(),
        player.particle_count(),
        player.frame.destroyed.len(),
        player.frame.fragments.len(),
        player.frame.splashes,
        player.frame.contacts,
        player.frame.water_entries,
        player.sounds.len(),
        player.frame.water_volume
    );
    if opts.check && opts.snapshot.is_none() {
        return Ok(());
    }
    let realtime = opts.snapshot.is_none();
    let host = mount_stage(player, &opts.locale, root, realtime, opts.quiet)?;
    if let Some(path) = &opts.snapshot {
        return snapshot(host, path);
    }
    xrack_platform_winit::run(host.ui).map_err(|e| e.to_string())
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn mount_stage(
    player: Production<'static>,
    locale: &str,
    root: &Path,
    realtime: bool,
    quiet: bool,
) -> Result<Host> {
    let root = root.to_path_buf();
    bind_stage(player, locale, realtime, quiet, move |ui, path| {
        ui.invoke_stage_audio(root.join(path).to_string_lossy().replace('\\', "/"));
    })
}
pub(super) fn bind_stage(
    player: Production<'static>,
    locale: &str,
    realtime: bool,
    quiet: bool,
    play_sound: impl Fn(&mut Tidelight, &str) + 'static,
) -> Result<Host> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static ID: AtomicU64 = AtomicU64::new(1);
    let name = format!("rehearsal-{}", ID.fetch_add(1, Ordering::Relaxed));
    let art = player.bind(&name)?;
    let mut ui = Tidelight::new();
    let context = xrack_runtime::LocaleContext::default();
    context.set_locale(locale)?;
    xrack_runtime::ComponentExt::set_locale_context(&ui, context);
    ui.set_canvas(name);
    ui.set_mode(6);
    ui.set_realtime(realtime);
    ui.set_sound_off(quiet || !realtime);
    ui.set_total_ticks(i64::from(player.plan.scene.duration));
    ui.set_stage_tick(i64::from(player.frame.tick));
    ui.set_generation(1);
    ui.set_baked_stage(player.baked());
    let mut scope = SceneScope::new();
    let state = Rc::new(RefCell::new(player));
    scope.keep(ui.intent().connect_component(ui.as_weak(), move |ui, key| {
        let result = (|| -> Result<()> {
            let mut player = state.try_borrow_mut().map_err(|_| "Stage update is busy")?;
            let t = player.frame.tick;
            let duration = player.plan.scene.duration;
            match key.as_str() {
                "advance" => {
                    if ui.get_stage_paused() {
                        return Ok(());
                    }
                    if t >= duration {
                        player.restart()?;
                    }
                    player.advance(1)?;
                    if !ui.get_sound_off() {
                        for event in &player.sounds {
                            play_sound(ui, event);
                        }
                    }
                }
                "pause" | "accept" => ui.set_stage_paused(!ui.get_stage_paused()),
                "reset" => player.restart()?,
                "back" => {
                    ui.set_stage_paused(true);
                    player.seek(t.saturating_sub(1))?;
                }
                "forward" => {
                    ui.set_stage_paused(true);
                    player.seek((t + 1).min(duration))?;
                }
                "quiet" => ui.set_sound_off(!ui.get_sound_off()),
                "take" => {
                    if player.baked() {
                        player.use_take(None)?;
                    } else {
                        let take = Arc::new(player.plan.record()?);
                        player.use_take(Some(take))?;
                    }
                    ui.set_baked_stage(player.baked());
                }
                _ => return Ok(()),
            }
            ui.set_stage_tick(i64::from(player.frame.tick));
            ui.set_generation(ui.get_generation().wrapping_add(1));
            Ok(())
        })();
        if let Err(e) = result {
            ui.set_error_text(e);
            ui.set_stage_paused(true);
        }
    }));
    Ok(Host {
        ui,
        _session: host::Session {
            _art: art,
            _scope: scope,
        },
    })
}
