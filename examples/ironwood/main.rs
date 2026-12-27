use clap::Parser;

#[derive(Parser)]
struct Options {
    /// 3D rendering preset: native, quality, balanced, performance, auto, or 50–100.
    #[arg(long)]
    quality: Option<xrack_platform_winit::RenderQuality>,
    /// Run a seeded, muted 4K skirmish in a native window, then close it.
    /// Set XRACK_FRAME_PROFILE_DIR to save Metal presentation timestamps.
    #[arg(long, value_parser=clap::value_parser!(u32).range(8..=7200),conflicts_with_all=["room_host","room_join","duel_host","join","bot","map","seed","house","opponent","record","replay","host","watch","resume","map_file"])]
    window_bench: Option<u32>,
    /// Loopback 2v2, verified room with replenishing armies. Target fighters per side.
    #[arg(long,requires="window_bench",value_parser=clap::value_parser!(u16).range(8..=96))]
    battle_size: Option<u16>,
    /// Add Metal completion markers to a separate diagnostic window run.
    #[arg(long, requires = "window_bench")]
    gpu_timing: bool,
    /// Maximum number of queued game frames. One favors input latency.
    #[arg(long,default_value_t=2,value_parser=clap::value_parser!(u8).range(1..=2))]
    queue_depth: u8,
    /// Defer CPU frame preparation until a drawable slot is available.
    #[arg(long)]
    late_prepare: bool,
    /// Schedule the next input sample using recent GPU retirement and CPU costs on Metal.
    #[arg(long)]
    late_input: bool,
    /// Optional frame rate cap. Zero follows the display.
    #[arg(long,default_value_t=0,value_parser=clap::value_parser!(u16).range(0..=1000))]
    fps: u16,
    /// Run local fixed steps on the UI thread for comparison.
    #[arg(long)]
    inline_simulation: bool,
    /// Use only the current simulation pose for comparison.
    #[arg(long)]
    fixed_poses: bool,
    /// Host a shared-army room, e.g. 127.0.0.1:43172. You lead the west.
    #[arg(long, conflicts_with_all=["room_join","duel_host","join","bot","map_file","record","replay","host","watch","resume"])]
    room_host: Option<std::net::SocketAddr>,
    /// Join a trusted LAN room as east commander, either assistant, or observer.
    #[arg(long, conflicts_with_all=["duel_host","join","bot","map_file","map","seed","house","opponent","record","replay","host","watch","resume"])]
    room_join: Option<std::net::SocketAddr>,
    /// Choose east, west-support, east-support or watch.
    #[arg(long, value_enum, requires = "room_join")]
    seat: Option<ironwood_game::Station>,

    /// Host a two-player lockstep game, e.g. 127.0.0.1:43171.
    #[arg(long,conflicts_with_all=["join","bot","record","replay","host","watch","resume"])]
    duel_host: Option<std::net::SocketAddr>,
    /// Join a friend. The host supplies the map and seed.
    #[arg(long,conflicts_with_all=["map","map_file","seed","bot","record","replay","host","watch","resume"])]
    join: Option<std::net::SocketAddr>,
    /// Your house. Both sides can choose freely.
    #[arg(long,value_enum,conflicts_with_all=["replay","watch","resume"])]
    house: Option<ironwood_game::House>,
    #[arg(long,value_enum,conflicts_with_all=["duel_host","join","replay","watch","resume"])]
    opponent: Option<ironwood_game::House>,
    /// Render at 3840 by 2160 in full screen.
    #[arg(long = "4k", visible_alias = "uhd")]
    uhd: bool,
    /// Skip setup and choose a computer. Passive leaves the opposing base idle.
    #[arg(long,value_parser=["passive","easy","normal","hard"],conflicts_with_all=["watch","resume","replay"])]
    bot: Option<String>,
    /// Choose a layout for the skirmish.
    #[arg(long,value_parser=["ford","forest"],conflicts_with_all=["watch","resume","replay"])]
    map: Option<String>,
    /// Start a match with a validated Tiled map. Supports recording and hosting.
    #[arg(long,conflicts_with_all=["map","watch","resume","replay"])]
    map_file: Option<std::path::PathBuf>,
    /// Play a complete authored project.
    #[arg(long,conflicts_with_all=["map_file","map","watch","resume","replay","host","seed","bot","house","opponent","room_host","duel_host","room_join","join","window_bench"])]
    project: Option<std::path::PathBuf>,
    #[arg(long, requires = "project")]
    level: Option<String>,
    /// Wait for a single spectator on the loopback interface before starting.
    #[arg(long, conflicts_with = "watch")]
    host: Option<u16>,
    /// Watch a local match from its first tick.
    #[arg(long)]
    watch: Option<u16>,
    /// Start a reproducible match with this seed.
    #[arg(long,conflicts_with_all=["watch","resume","replay"])]
    seed: Option<u64>,
    /// Create a new command recording without overwriting an existing file.
    #[arg(long,conflicts_with_all=["watch","resume","replay"])]
    record: Option<std::path::PathBuf>,
    /// Play a recording at the simulation rate.
    #[arg(long,conflicts_with_all=["watch","host","resume"])]
    replay: Option<std::path::PathBuf>,
    /// Rebuild a match up to the final recorded event and take control.
    #[arg(long,conflicts_with_all=["watch","host"])]
    resume: Option<std::path::PathBuf>,
}

fn main() -> Result<(), String> {
    use xrack_platform_winit::{
        FrameProfileOptions, GameWindowOptions, PresentationProfile, run_game_window_with_quality,
    };
    let options = Options::parse();
    let pacing = GameWindowOptions {
        max_frames_in_flight: options.queue_depth,
        frame_rate_limit: options.fps,
        prepare_ahead: !options.late_prepare,
        late_input: options.late_input,
    };
    if let Some(seconds) = options.window_bench {
        let (mut ui, _scope) = if let Some(n) = options.battle_size {
            ironwood_game::battle_benchmark(n, seconds, !options.fixed_poses)
                .map_err(|e| e.to_string())?
        } else {
            let (mut ui, scope) =
                ironwood_game::play(true, None, Some(33471), None).map_err(|e| e.to_string())?;
            ui.set_smooth_motion(!options.fixed_poses);
            ui.set_benchmark_ticks(i64::from(seconds) * 20);
            ironwood_game::issue_benchmark_orders(&mut ui)?;
            (ui, scope)
        };
        ui.set_threaded_simulation(!options.inline_simulation);
        ui.set_benchmark_windowed(!options.uhd);
        let profile = FrameProfileOptions {
            presentation: if options.gpu_timing {
                PresentationProfile::PresentedAndGpu
            } else {
                PresentationProfile::Presented
            },
            ..Default::default()
        };
        eprintln!(
            "ironwood pacing={pacing:?} fixed_poses={}",
            options.fixed_poses
        );
        return run_game_window_with_quality(ui, pacing, profile, options.quality);
    }
    let arena = if options.map.as_deref() == Some("forest") {
        ironwood_game::Arena::Forest
    } else {
        ironwood_game::Arena::Ford
    };
    let local_motion = options.room_host.is_none()
        && options.room_join.is_none()
        && options.duel_host.is_none()
        && options.join.is_none()
        && options.watch.is_none()
        && options.replay.is_none();
    let (mut ui, _session) = if let Some(addr) = options.room_host.or(options.room_join) {
        let host = options.room_host.is_some();
        let seat = if host {
            ironwood_game::Station::West
        } else {
            options.seat.unwrap_or(ironwood_game::Station::East)
        };
        ironwood_game::room_play(
            options.uhd,
            addr,
            seat,
            host.then(|| ironwood_game::RoomRules {
                seed: options.seed.unwrap_or_else(|| {
                    use std::hash::{BuildHasher, RandomState};
                    RandomState::new().hash_one("ironwood-room")
                }),
                arena,
                houses: [
                    options.house.unwrap_or_default(),
                    options.opponent.unwrap_or_default(),
                ],
            }),
        )
    } else if let Some(addr) = options.duel_host.or(options.join) {
        ironwood_game::duel_play(
            options.uhd,
            addr,
            options.join.is_some(),
            options.seed,
            arena,
            options.map_file.as_deref(),
            options.house.unwrap_or_default(),
        )
    } else if let Some(root) = options.project {
        ironwood_game::play_project_recording(
            &root,
            options.level.as_deref(),
            options.uhd,
            options.record.as_deref(),
        )
    } else if let Some(path) = options.replay {
        ironwood_game::replay(options.uhd, &path)
    } else if let Some(path) = options.resume {
        ironwood_game::resume(options.uhd, &path)
    } else if let Some(port) = options.watch {
        ironwood_game::watch(options.uhd, port)
    } else if options.host.is_none()
        && options.record.is_none()
        && options.seed.is_none()
        && options.bot.is_none()
        && options.map.is_none()
        && options.map_file.is_none()
        && options.house.is_none()
        && options.opponent.is_none()
    {
        Ok(ironwood_game::lobby(options.uhd))
    } else {
        use ironwood_game::Bot;
        let bot = match options.bot.as_deref() {
            Some("passive") => Bot::Passive,
            Some("easy") => Bot::Easy,
            Some("hard") => Bot::Hard,
            _ => Bot::Normal,
        };
        ironwood_game::begin(ironwood_game::Launch {
            uhd: options.uhd,
            port: options.host,
            seed: options.seed,
            record: options.record.as_deref(),
            arena,
            bot,
            map: options.map_file.as_deref(),
            houses: [
                options.house.unwrap_or_default(),
                options.opponent.unwrap_or_default(),
            ],
        })
    }
    .map_err(|e| e.to_string())?;
    let network = options.room_host.is_some()
        || options.room_join.is_some()
        || options.duel_host.is_some()
        || options.join.is_some();
    ui.set_threaded_simulation((local_motion || network) && !options.inline_simulation);
    ui.set_smooth_motion((local_motion || network) && !options.fixed_poses);
    run_game_window_with_quality(ui, pacing, FrameProfileOptions::default(), options.quality)
}
