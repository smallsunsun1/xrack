//! State-machine commands for XRack ports, the Studio debugger and recorded Play.

use crate::{
    animation::{MotionPlayback, MotionResult, MotionTransition, PlaybackMode},
    graph::MotionGraph,
};
use xrack_ecs::{EditError, Registry};

const CONTROL: &str = "MotionPlayback";

pub(super) fn register(r: &mut Registry) -> Result<(), EditError> {
    let destination = |state: i64| {
        u32::try_from(state)
            .ok()
            .filter(|id| *id != 0)
            .ok_or(EditError::InvalidValue)
    };
    r.register_method::<MotionPlayback, (i64, bool), ()>(
        CONTROL,
        "travel-motion",
        &["state", "reset-on-teleport"],
        move |control, (state, reset)| {
            control.travel(destination(state)?, reset);
            Ok(())
        },
    )?;
    r.register_method::<MotionPlayback, (i64, bool), ()>(
        CONTROL,
        "start-motion",
        &["state", "reset"],
        move |control, (state, reset)| {
            control.start(destination(state)?, reset);
            Ok(())
        },
    )?;
    r.register_method::<MotionPlayback, (), ()>(CONTROL, "release-motion", &[], |control, ()| {
        control.release();
        Ok(())
    })?;
    r.register_query::<MotionPlayback, (), i64>(CONTROL, "motion-target", &[], |control, ()| {
        Ok(control.target.into())
    })?;
    r.register_query::<MotionPlayback, (), bool>(CONTROL, "motion-holding", &[], |control, ()| {
        Ok(control.mode == PlaybackMode::Hold)
    })?;
    r.register_event::<MotionGraph, MotionTransition, (i64, i64)>(
        "MotionGraph",
        "motion-entered",
        &["previous", "state"],
        |m| Some((m.entity, (m.from.into(), m.to.into()))),
    )?;
    r.register_event::<MotionPlayback, MotionResult, (i64, bool)>(
        CONTROL,
        "motion-arrived",
        &["state", "teleported"],
        |m| match *m {
            MotionResult::Arrived {
                entity,
                target,
                teleported,
            } => Some((entity, (target.into(), teleported))),
            _ => None,
        },
    )?;
    r.register_event::<MotionPlayback, MotionResult, (i64,)>(
        CONTROL,
        "motion-rejected",
        &["state"],
        |m| match *m {
            MotionResult::Rejected { entity, target } => Some((entity, (target.into(),))),
            _ => None,
        },
    )
}
