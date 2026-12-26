//! Identical edits for retained Rust and MLIR components and fresh controls.
//! No text or device metrics appear in the HUD.
use oracle_ui::ProbeHud;
use std::rc::Rc;
use xrack_layout::{FrameCache, Interaction, PreparedFrame, Size, layout_with_input};
use xrack_runtime::{Color, Component, Length, Node};
use xrack_testing::FixedText;

pub type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
pub const WIDTH: u32 = 96;
pub const HEIGHT: u32 = 64;

#[derive(Clone, Copy, Debug)]
pub struct State {
    pub width: i32,
    pub shift: i32,
    pub tint: u32,
    pub alert: bool,
    pub interactive: bool,
    pub recording: bool,
    pub passive: bool,
}
pub const INITIAL: State = State {
    width: 40,
    shift: 0,
    tint: 0x2ed1a0ff,
    alert: false,
    interactive: true,
    recording: false,
    passive: false,
};
pub const KEYFRAMES: [State; 5] = [
    INITIAL,
    State {
        tint: 0xeb546dff,
        ..INITIAL
    },
    State {
        tint: 0xeb546dff,
        shift: 4,
        ..INITIAL
    },
    State {
        width: 88,
        shift: 4,
        tint: 0xeb546dff,
        ..INITIAL
    },
    State {
        width: 88,
        shift: 4,
        tint: 0xeb546dff,
        alert: true,
        ..INITIAL
    },
];

impl State {
    fn apply(self, aot: &mut ProbeHud, live: &xrack_interpreter::Instance) -> Result {
        let width = Length(self.width.into());
        let shift = Length(self.shift.into());
        let tint = Color(self.tint);
        aot.set_fill_width(width);
        aot.set_shift(shift);
        aot.set_tint(tint);
        aot.set_alert(self.alert);
        aot.set_interactive(self.interactive);
        aot.set_recording(self.recording);
        aot.set_passive(self.passive);
        live.set("fill-width", width.into())?;
        live.set("shift", shift.into())?;
        live.set("tint", tint.into())?;
        live.set("alert", self.alert.into())?;
        live.set("interactive", self.interactive.into())?;
        live.set("recording", self.recording.into())?;
        live.set("passive", self.passive.into())?;
        Ok(())
    }
}

/// Replay the same prefix for each seed, including a no-op and a return to
/// defaults. Vary just one dimension on most following updates.
pub fn cases(seed: u64, count: usize) -> Vec<State> {
    let mut cases = KEYFRAMES.to_vec();
    // TouchArea conservatively disables placement reuse and damage replay.
    // Run the same visual states with and without that input layer.
    let passive = State {
        passive: true,
        ..INITIAL
    };
    cases.extend([
        INITIAL,
        INITIAL,
        passive,
        State {
            recording: true,
            ..passive
        },
        passive,
        State {
            shift: 4,
            ..passive
        },
        passive,
        INITIAL,
    ]);
    let mut current = INITIAL;
    let mut bits = seed;
    for _ in 0..count {
        bits = bits
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let n = (bits >> 32) as u32;
        match n % 7 {
            0 => current.width = (n / 7 % 94) as i32 + 1,
            1 => current.shift = (n / 7 % 17) as i32 - 8,
            2 => current.alert = !current.alert,
            3 => current.interactive = !current.interactive,
            5 => current.passive = !current.passive,
            4 => current.tint = (n & 0xffffff00) | 0xff,
            _ => current = KEYFRAMES[(n as usize / 7) % KEYFRAMES.len()],
        }
        cases.push(current);
    }
    cases
}
pub fn seeds(defaults: &[u64]) -> Result<Vec<u64>> {
    match std::env::var("XRACK_TEST_SEED") {
        Ok(s) => Ok(vec![s.parse()?]),
        Err(_) => Ok(defaults.to_vec()),
    }
}

fn frame(cache: &mut FrameCache, scene: Rc<Node>) -> PreparedFrame {
    let viewport = Size::new(WIDTH as f32, HEIGHT as f32);
    let input = Interaction::default();
    cache.prepare(scene, viewport, &input, |s| {
        let layout = layout_with_input(&s, viewport, &mut FixedText, &input);
        (s, layout)
    })
}

pub struct Comparison {
    pub incremental: [PreparedFrame; 2],
    pub rebuilt: [PreparedFrame; 2],
}
pub const BACKENDS: [&str; 2] = ["aot", "interpreter"];

/// A stable topology is required for the transform-only reuse path.
pub fn translated(mut visit: impl FnMut(usize, &Comparison) -> Result) -> Result {
    use oracle_ui::MovingMeter;
    let module = xrack_compiler::compile(include_str!("hud.xr"), "tests/rendering/oracle/hud.xr")?;
    let program = xrack_interpreter::load_mlir(&module.mlir)?;
    let mut aot = MovingMeter::new();
    let live = program.create("MovingMeter")?;
    let mut generated = FrameCache::default();
    let mut interpreted = FrameCache::default();
    for (step, x) in [0., 4., -12., 16., 0.].into_iter().enumerate() {
        let mut fresh = MovingMeter::new();
        let other = program.create("MovingMeter")?;
        aot.set_offset(Length(x));
        live.set("offset", Length(x).into())?;
        fresh.set_offset(Length(x));
        other.set("offset", Length(x).into())?;
        let frames = Comparison {
            incremental: [
                frame(&mut generated, aot.render_shared()),
                frame(&mut interpreted, live.render_shared()),
            ],
            rebuilt: [
                frame(&mut FrameCache::default(), fresh.render_shared()),
                frame(&mut FrameCache::default(), other.render_shared()),
            ],
        };
        visit(step, &frames)?;
    }
    Ok(())
}

pub fn exercise(
    seeds: &[u64],
    count: usize,
    mut visit: impl FnMut(u64, usize, State, &Comparison) -> Result,
) -> Result {
    let module = xrack_compiler::compile(include_str!("hud.xr"), "tests/rendering/oracle/hud.xr")?;
    let program = xrack_interpreter::load_mlir(&module.mlir)?;
    for &seed in seeds {
        let mut aot = ProbeHud::new();
        let live = program.create("ProbeHud")?;
        let mut generated = FrameCache::default();
        let mut interpreted = FrameCache::default();
        for (step, state) in cases(seed, count).into_iter().enumerate() {
            state.apply(&mut aot, &live)?;
            // Recreate both the binding graph and layout. Invalidating only
            // the retained layout would let a stale scene pass both checks.
            let mut fresh_aot = ProbeHud::new();
            let fresh_live = program.create("ProbeHud")?;
            state.apply(&mut fresh_aot, &fresh_live)?;
            let frames = Comparison {
                incremental: [
                    frame(&mut generated, aot.render_shared()),
                    frame(&mut interpreted, live.render_shared()),
                ],
                rebuilt: [
                    frame(&mut FrameCache::default(), fresh_aot.render_shared()),
                    frame(&mut FrameCache::default(), fresh_live.render_shared()),
                ],
            };
            visit(seed, step, state, &frames)?;
        }
    }
    Ok(())
}
