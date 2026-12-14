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
