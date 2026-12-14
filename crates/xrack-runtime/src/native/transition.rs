//! The clock and curtain remain UI-owned. Each step stops at one phase
//! boundary so a synchronous handler can acknowledge or cancel the ticket.
use crate::world::{
    SceneTransition, SceneTransitionPhase as Phase, SceneTransitionResult as Outcome,
};

fn duration(value: f64) -> f64 {
    if value.is_finite() { value.max(0.) } else { 0. }
}

pub fn start(
    state: SceneTransition,
    target: String,
    cover: f64,
    reveal: f64,
    timeout: f64,
) -> SceneTransition {
    if state.phase != Phase::Idle || target.is_empty() || state.ticket == i64::MAX {
        return state;
    }
    SceneTransition {
        target,
        ticket: state.ticket + 1,
        phase: Phase::Covering,
        cover: duration(cover),
        reveal: duration(reveal),
        timeout: duration(timeout),
        ..Default::default()
    }
}

pub fn settle(mut state: SceneTransition, outcome: Outcome) -> SceneTransition {
    if matches!(state.phase, Phase::Covering | Phase::Loading) {
        state.outcome = outcome;
        state.reveal_from = state.opacity;
        state.elapsed = 0.;
        state.phase = Phase::Revealing;
    }
    state
}

pub fn advance(mut state: SceneTransition, seconds: f64) -> SceneTransition {
    if !seconds.is_finite() || seconds < 0. {
        return state;
    }
    let limit = match state.phase {
        Phase::Idle => return state,
        Phase::Covering => state.cover,
        Phase::Loading if state.timeout <= 0. => return state,
        Phase::Loading => state.timeout,
        Phase::Revealing => state.reveal,
    };
    state.elapsed = (state.elapsed + seconds).min(limit);
    let done = state.elapsed >= limit;
    let fraction = if done { 1. } else { state.elapsed / limit };
    match state.phase {
        Phase::Covering => {
            state.opacity = fraction;
            if done {
                state.phase = Phase::Loading;
                state.elapsed = 0.;
            }
        }
        Phase::Loading if done => return settle(state, Outcome::TimedOut),
        Phase::Revealing => {
            state.opacity = state.reveal_from * (1. - fraction);
            if done {
                state.phase = Phase::Idle;
                state.target.clear();
                state.elapsed = 0.;
            }
        }
        _ => {}
    }
    state
}
