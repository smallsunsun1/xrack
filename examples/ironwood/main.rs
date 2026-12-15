use clap::Parser;

#[derive(Parser)]
struct Options {
    /// Host a shared-army room, e.g. 127.0.0.1:43172. You lead the west.
    #[arg(long, conflicts_with_all=["room_join","duel_host","join","bot","map_file","record","replay","host","watch","resume","edit_map"])]
    room_host: Option<std::net::SocketAddr>,
    /// Join a trusted LAN room as east commander, either assistant, or observer.
    #[arg(long, conflicts_with_all=["duel_host","join","bot","map_file","map","seed","house","opponent","record","replay","host","watch","resume","edit_map"])]
    room_join: Option<std::net::SocketAddr>,
    /// Choose east, west-support, east-support or watch.
    #[arg(long, value_enum, requires = "room_join")]
    seat: Option<ironwood_game::Station>,

    /// Host a two-player lockstep game, e.g. 127.0.0.1:43171.
    #[arg(long,conflicts_with_all=["join","bot","record","replay","host","watch","edit_map","resume"])]
    duel_host: Option<std::net::SocketAddr>,
    /// Join a friend. The host supplies the map and seed.
    #[arg(long,conflicts_with_all=["map","map_file","seed","bot","record","replay","host","watch","edit_map","resume"])]
    join: Option<std::net::SocketAddr>,
    /// Your house. Both sides can choose freely.
    #[arg(long,value_enum,conflicts_with_all=["replay","watch","resume","edit_map"])]
    house: Option<ironwood_game::House>,
    #[arg(long,value_enum,conflicts_with_all=["duel_host","join","replay","watch","resume","edit_map"])]
    opponent: Option<ironwood_game::House>,
    /// Render at 3840 by 2160 in full screen.
    #[arg(long = "4k")]
    uhd: bool,
    /// Skip setup and choose a computer. Passive leaves the opposing base idle.
    #[arg(long,value_parser=["passive","easy","normal","hard"],conflicts_with_all=["watch","resume","replay"])]
    bot: Option<String>,
    /// Choose a layout for the skirmish.
    #[arg(long,value_parser=["ford","forest"],conflicts_with_all=["watch","resume","replay"])]
    map: Option<String>,
    /// Start a match with a validated Tiled map. Supports recording and hosting.
    #[arg(long,conflicts_with_all=["map","watch","resume","replay","edit_map"])]
    map_file: Option<std::path::PathBuf>,
    /// Open a Tiled file in the workshop, or start a new draft at this path.
    #[arg(long,conflicts_with_all=["watch","resume","replay","record","host","seed"])]
    edit_map: Option<std::path::PathBuf>,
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
    let options = Options::parse();
    let arena = if options.map.as_deref() == Some("forest") {
        ironwood_game::Arena::Forest
    } else {
        ironwood_game::Arena::Ford
    };
    let (ui, _session) = if let Some(addr) = options.room_host.or(options.room_join) {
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
        && options.edit_map.is_none()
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
        if let Some(path) = options.edit_map {
            ironwood_game::edit_map(options.uhd, path, arena, bot)
        } else {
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
    }
    .map_err(|e| e.to_string())?;
    xrack_platform_winit::run(ui)
}
