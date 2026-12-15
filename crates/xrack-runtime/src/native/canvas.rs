//! Per-context drawing state. Command buffers remain owned by the caller.
use crate::world::*;

#[derive(Default)]
pub struct CanvasStack {
    saved: Vec<CanvasState>,
}

pub fn save(stack: &mut CanvasStack, state: CanvasState) -> i64 {
    stack.saved.push(state);
    stack.saved.len() as i64
}

pub fn restore(stack: &mut CanvasStack) -> CanvasState {
    stack.saved.pop().unwrap_or_default()
}

pub fn reset(stack: &mut CanvasStack, state: CanvasState) -> CanvasState {
    stack.saved.clear();
    state
}

pub fn compose(mut command: DrawState, mut state: DrawState) -> DrawState {
    command.transform = command.transform.then(state.transform);
    command.opacity *= state.opacity;
    command.clip = super::graphics::clip(command.clip, state.clip, false);
    state.paths.append(&mut command.paths);
    command.paths = state.paths;
    if command.blend == CanvasBlend::Inherit {
        command.blend = state.blend;
    }
    command
}

// Keep the clipping rule and the equality contract the same for typed
// commands and interpreter records. Each adapter detaches its own list fields.
pub(crate) fn prefix_len(count: usize, limit: i64) -> usize {
    usize::try_from(limit).map_or(count, |limit| limit.min(count))
}
pub(crate) fn prefix_matches(saved: usize, live: usize, equal: impl FnMut(usize) -> bool) -> bool {
    saved <= live && (0..saved).all(equal)
}
pub fn snapshot(mut input: CanvasBuffer, limit: i64) -> CanvasBuffer {
    input
        .commands
        .truncate(prefix_len(input.commands.len(), limit));
    input
}
pub fn same_prefix(saved: CanvasBuffer, live: CanvasBuffer) -> bool {
    prefix_matches(saved.commands.len(), live.commands.len(), |i| {
        saved.commands[i] == live.commands[i]
    })
}
