//! Window-free game runs. All combat rules still execute in game.xr.
use super::Emberwatch;
use std::{
    fs,
    io::{self, Read},
    path::Path,
};

type Command = [i64; 3];
type Trace = Vec<(Command, Vec<i64>)>;
fn state(ui: &Emberwatch) -> Vec<i64> {
    vec![
        ui.get_phase(),
        ui.get_wave(),
        ui.get_ticks(),
        ui.get_life(),
        ui.get_foe(),
        ui.get_hero_x(),
        ui.get_pz(),
        ui.get_ex(),
        ui.get_ez(),
        ui.get_coins(),
        ui.get_shards(),
        ui.get_tonics(),
        i64::from(ui.get_equipped()),
        ui.get_windup(),
        ui.get_chain(),
        ui.get_roll(),
        ui.get_focus(),
        ui.get_ward(),
        ui.get_hurt(),
        ui.get_arc(),
    ]
}
fn apply(ui: &mut Emberwatch, command: Command) -> io::Result<()> {
    match command {
        [0, 0, 4] if matches!(ui.get_phase(), 0 | 2) => ui.invoke_enter(),
        [0, 0, 5] if ui.get_phase() == 2 => ui.invoke_forge(),
        [x @ -1..=1, z @ -1..=1, action @ 0..=3] if ui.get_phase() == 1 => {
            ui.invoke_advance(x, z, action)
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid replay command",
            ));
        }
    }
    Ok(())
}
fn fresh() -> Emberwatch {
    let mut ui = Emberwatch::new();
    ui.set_realtime(false);
    ui
}
pub fn simulate(delay: usize, equip: bool, cast: bool) -> io::Result<Trace> {
    let mut ui = fresh();
    let mut trace = Vec::new();
    for step in 0usize..2000 {
        let command = match ui.get_phase() {
            0 => [0, 0, 4],
            2 if equip && !ui.get_equipped() => [0, 0, 5],
            2 => [0, 0, 4],
            1 => {
                let dx = ui.get_ex() - ui.get_hero_x();
                let dz = ui.get_ez() - ui.get_pz();
                let range = dx.abs() + dz.abs();
                let action = if range > 16 || !step.is_multiple_of(delay.max(1)) {
                    0
                } else if cast && ui.get_focus() == 0 {
                    3
                } else {
                    1
                };
                [
                    if range > 9 { dx.signum() } else { 0 },
                    if range > 9 { dz.signum() } else { 0 },
                    action,
                ]
            }
            _ => return Ok(trace),
        };
        apply(&mut ui, command)?;
        trace.push((command, state(&ui)));
    }
    Err(io::Error::other("Simulation exceeded 2000 steps"))
}

pub fn replay(trace: &Trace) -> io::Result<()> {
    if trace.is_empty() || trace.len() > 2000 {
        return Err(io::Error::other("Invalid replay length"));
    }
    let mut ui = fresh();
    for (i, (input, expected)) in trace.iter().enumerate() {
        apply(&mut ui, *input)?;
        let actual = state(&ui);
        if actual != *expected {
            return Err(io::Error::other(format!(
                "First mismatch at command {}: expected {expected:?}, got {actual:?}",
                i + 1
            )));
        }
    }
    if !matches!(ui.get_phase(), 3 | 4) {
        return Err(io::Error::other("Truncated recording"));
    }
    Ok(())
}
pub fn run(args: &[String]) -> io::Result<()> {
    match args {
        [flag, path] if flag == "--record" => {
            let trace = simulate(1, true, true)?;
            replay(&trace)?;
            let out = fs::File::create_new(path)?;
            serde_json::to_writer(out, &(1u32, trace))?;
        }
        [flag, path] if flag == "--replay" => {
            let mut bytes = Vec::new();
            fs::File::open(Path::new(path))?
                .take(1_048_577)
                .read_to_end(&mut bytes)?;
            if bytes.len() > 1_048_576 {
                return Err(io::Error::other("Recording too large"));
            }
            let (version, trace): (u32, Trace) = serde_json::from_slice(&bytes)?;
            if version != 1 {
                return Err(io::Error::other("Unknown recording version"));
            }
            replay(&trace)?;
            println!("Verified {} commands", trace.len());
        }
        [flag] if flag == "--simulate" => {
            println!("interval,equipped,flare,commands,won,hp");
            for delay in [1, 8, 15, 30, 60] {
                for equip in [false, true] {
                    for cast in [false, true] {
                        let trace = simulate(delay, equip, cast)?;
                        replay(&trace)?;
                        let (_, last) = trace
                            .last()
                            .ok_or_else(|| io::Error::other("Empty match"))?;
                        println!(
                            "{delay},{equip},{cast},{},{},{}",
                            trace.len(),
                            last[0] == 3,
                            last[3]
                        );
                    }
                }
            }
        }
        _ => {
            return Err(io::Error::other(
                "Usage: play [--simulate | --record FILE | --replay FILE]",
            ));
        }
    }
    Ok(())
}
