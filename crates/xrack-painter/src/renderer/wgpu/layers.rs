//! Keep large canvas attachments resident across independent image draws.
//! Compute dependencies on texture identity, since two image IDs can alias.
use super::{Image, ImageStore, RenderTarget, Texture};
use crate::renderer::{Command, CommandType};
use std::collections::HashSet;

pub(super) fn schedule(
    commands: Vec<Command>,
    images: &ImageStore<Image>,
    screen: &wgpu::Texture,
) -> Vec<Command> {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ENABLED.get_or_init(|| std::env::var_os("XRACK_LAYER_SCHEDULE").is_none_or(|v| v != "0"))
        || !commands.iter().any(|c| {
            matches!(
                c.cmd_type,
                CommandType::SetRenderTarget(RenderTarget::Image(_))
            )
        })
    {
        return commands;
    }
    let texture = |id| match &images.get(id)?.texture {
        Texture::Internal(t) if t != screen => Some(t),
        _ => None,
    };
    let Some(plan) = plan(&commands, texture) else {
        return commands;
    };
    static TRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *TRACE.get_or_init(|| std::env::var("XRACK_VIEWPORT_TRACE").as_deref() == Ok("1")) {
        eprintln!("canvas groups={} removed={}", plan.ends.len(), plan.removed);
    }
    if plan.removed == 0 {
        return commands;
    }
    // Stable partition within each dependency interval. Do this before
    // assigning fan indices, dynamic offsets and per-pass stencil liveness.
    let mut scheduled = Vec::with_capacity(commands.len());
    let mut main = Vec::new();
    let mut offscreen = false;
    let mut iter = commands.into_iter();
    let mut begin = 0;
    for end in plan.ends {
        let prefix = scheduled.len();
        for c in iter.by_ref().take(end - begin) {
            match c.cmd_type {
                CommandType::SetRenderTarget(RenderTarget::Image(_)) => offscreen = true,
                CommandType::SetRenderTarget(RenderTarget::Screen) => {
                    offscreen = false;
                    continue;
                }
                _ => {}
            }
            if offscreen {
                scheduled.push(c);
            } else {
                main.push(c);
            }
        }
        if scheduled.len() > prefix && !main.is_empty() {
            scheduled.push(Command::new(CommandType::SetRenderTarget(
                RenderTarget::Screen,
            )));
        }
        scheduled.append(&mut main);
        begin = end;
    }
    scheduled
}

struct Plan {
    ends: Vec<usize>,
    removed: usize,
}

// Image passes keep their relative order. Moving one before earlier screen
// draws is safe until it writes a texture sampled by those draws. A recycled
// layer then starts a new interval. No pass can sample the screen itself.
fn plan<T: Eq + std::hash::Hash>(
    commands: &[Command],
    texture: impl Fn(crate::ImageId) -> Option<T>,
) -> Option<Plan> {
    let mut reads = HashSet::new();
    let mut screen = true;
    let mut have_draws = false;
    let mut ends = Vec::new();
    let mut removed = 0;
    let mut pending = false;
    for (i, c) in commands.iter().enumerate() {
        let mask = match &c.cmd_type {
            CommandType::SetRenderTarget(RenderTarget::Screen) => {
                screen = true;
                continue;
            }
            CommandType::SetRenderTarget(RenderTarget::Image(id)) => {
                if reads.contains(&texture(*id)?) {
                    ends.push(i);
                    reads.clear();
                    have_draws = false;
                }
                pending = have_draws;
                screen = false;
                continue;
            }
            CommandType::StartBlur { .. }
            | CommandType::FinishBlur { .. }
            | CommandType::RenderFilteredImage { .. } => return None,
            CommandType::ClearRect { .. }
            | CommandType::ClipFill
            | CommandType::ClipReset { .. } => None,
            CommandType::Triangles { params }
            | CommandType::ConvexFill { params }
            | CommandType::Stroke { params } => params.clip_mask,
            CommandType::ConcaveFill {
                stencil_params,
                fill_params,
            } => {
                if stencil_params.clip_mask.is_some() {
                    return None;
                }
                fill_params.clip_mask
            }
            CommandType::StencilStroke { params1, params2 } => {
                if params1.clip_mask.is_some() {
                    return None;
                }
                params2.clip_mask
            }
        };
        if screen {
            removed += usize::from(pending);
            pending = false;
            have_draws = true;
        }
        for id in [c.image, c.glyph_texture.image_id(), mask.map(|m| m.image)]
            .into_iter()
            .flatten()
        {
            let t = texture(id)?;
            if screen {
                reads.insert(t);
            }
        }
    }
    if !screen {
        return None;
    }
    ends.push(commands.len());
    Some(Plan { ends, removed })
}
