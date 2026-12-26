//! Typed ports for clip playback and frame markers.
use super::{EditError, Registry};
use crate::atlas::{Flipbook, SpriteFinished, SpriteMarker, Strip};

pub(super) fn expose(r: &mut Registry) -> Result<(), EditError> {
    r.register_method::<Flipbook, (String, bool), ()>(
        "Flipbook",
        "play-clip",
        &["name", "restart"],
        |sprite, (name, restart)| {
            sprite
                .play_clip(&name, restart)
                .map(|_| ())
                .map_err(|_| EditError::InvalidValue)
        },
    )?;
    r.register_method::<Flipbook, (String,), ()>(
        "Flipbook",
        "queue-clip",
        &["name"],
        |sprite, (name,)| {
            sprite
                .queue_clip(&name)
                .map_err(|_| EditError::InvalidValue)
        },
    )?;
    r.register_method::<Flipbook, (), ()>("Flipbook", "clear-clip-queue", &[], |sprite, ()| {
        sprite.clear_queue();
        Ok(())
    })?;
    r.register_query::<Flipbook, (), i64>("Flipbook", "queued-clip-count", &[], |sprite, ()| {
        Ok(sprite.queued.len() as i64)
    })?;
    r.register_query::<Flipbook, (String,), bool>(
        "Flipbook",
        "has-clip",
        &["name"],
        |sprite, (name,)| Ok(sprite.named(&name).is_some()),
    )?;
    r.register_query::<Flipbook, (), String>("Flipbook", "active-clip", &[], |sprite, ()| {
        Ok(sprite.active.clone())
    })?;
    r.register_event::<Flipbook, crate::atlas::SpriteFrameChanged, (i64,)>(
        "Flipbook",
        "sprite-frame-changed",
        &["frame"],
        |e| Some((e.actor, (i64::from(e.frame),))),
    )?;
    r.register_event::<Flipbook, crate::atlas::SpriteLooped, (String, i64)>(
        "Flipbook",
        "clip-looped",
        &["name", "cycles"],
        |e| {
            Some((
                e.actor,
                (e.clip.clone(), i64::try_from(e.cycles).unwrap_or(i64::MAX)),
            ))
        },
    )?;
    r.register_event::<Flipbook, SpriteFinished, (String, i64)>(
        "Flipbook",
        "clip-finished",
        &["name", "frame"],
        |e| (!e.clip.is_empty()).then(|| (e.actor, (e.clip.clone(), i64::from(e.frame)))),
    )?;
    r.register_method::<Flipbook, (i64, i64), ()>(
        "Flipbook",
        "play-sprite",
        &["first", "frames"],
        |sprite, (first, frames)| {
            let clip = Strip {
                first: first.try_into().map_err(|_| EditError::InvalidValue)?,
                frames: frames.try_into().map_err(|_| EditError::InvalidValue)?,
                ticks: sprite.clip.ticks,
            };
            sprite
                .play(clip, sprite.mode)
                .map_err(|_| EditError::InvalidValue)
        },
    )?;
    r.register_method::<Flipbook, (bool,), ()>(
        "Flipbook",
        "pause-sprite",
        &["paused"],
        |sprite, (paused,)| {
            sprite.playing = !paused;
            Ok(())
        },
    )?;
    r.register_query::<Flipbook, (), i64>("Flipbook", "sprite-frame", &[], |sprite, ()| {
        Ok(sprite.frame().into())
    })?;
    r.register_event::<Flipbook, SpriteFinished, (i64,)>(
        "Flipbook",
        "sprite-finished",
        &["frame"],
        |e| Some((e.actor, (e.frame.into(),))),
    )?;
    r.register_method::<Flipbook, (i64,), ()>(
        "Flipbook",
        "set-clip-speed",
        &["percent"],
        |s, (speed,)| {
            s.set_speed(speed.try_into().map_err(|_| EditError::InvalidValue)?)
                .map_err(|_| EditError::InvalidValue)
        },
    )?;
    r.register_method::<Flipbook, (i64,), ()>(
        "Flipbook",
        "seek-clip-frame",
        &["index"],
        |s, (index,)| {
            s.seek_frame(index.try_into().map_err(|_| EditError::InvalidValue)?)
                .map_err(|_| EditError::InvalidValue)
        },
    )?;
    r.register_query::<Flipbook, (), i64>("Flipbook", "clip-frame", &[], |s, ()| {
        Ok(s.logical_frame().into())
    })?;
    r.register_query::<Flipbook, (), i64>("Flipbook", "clip-speed", &[], |s, ()| {
        Ok(s.speed.into())
    })?;
    r.register_query::<Flipbook, (), i64>("Flipbook", "clip-duration", &[], |s, ()| {
        Ok(s.period() as i64)
    })?;
    r.register_query::<Flipbook, (), bool>("Flipbook", "clip-complete", &[], |s, ()| {
        Ok(s.completed)
    })?;
    r.register_event::<Flipbook, SpriteMarker, (String, i64)>(
        "Flipbook",
        "animation-marker",
        &["name", "count"],
        |e| {
            Some((
                e.actor,
                (e.name.clone(), i64::try_from(e.count).unwrap_or(i64::MAX)),
            ))
        },
    )
}
