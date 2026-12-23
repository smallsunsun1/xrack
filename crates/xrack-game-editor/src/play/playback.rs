//! State-machine commands for XRack ports, the Studio debugger and recorded Play.
use super::{Session, invalid, recording::Order};
use std::io;
use xrack_ecs::{EditError, Registry};
use xrack_game::{
    animation::{MotionPlayback, MotionResult, MotionTransition, PlaybackMode},
    graph::MotionGraph,
};

const CONTROL: &str = "MotionPlayback";

pub(super) fn register(r: &mut Registry) -> Result<(), EditError> {
    r.register::<MotionPlayback>(CONTROL)?;
    r.require(CONTROL, "MotionGraph")?;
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

impl Session {
    /// Direct a live actor without modifying its authored graph or transform.
    /// The next simulation step consumes the request, even during single step.
    pub fn travel_motion(
        &mut self,
        actor: u32,
        state: u32,
        reset_on_teleport: bool,
    ) -> io::Result<()> {
        self.queue_motion(actor, Some(state), false, reset_on_teleport)
    }
    pub fn start_motion(&mut self, actor: u32, state: u32, reset: bool) -> io::Result<()> {
        self.queue_motion(actor, Some(state), true, reset)
    }
    pub fn release_motion(&mut self, actor: u32) -> io::Result<()> {
        self.queue_motion(actor, None, false, true)
    }
    fn queue_motion(
        &mut self,
        actor: u32,
        state: Option<u32>,
        direct: bool,
        reset: bool,
    ) -> io::Result<()> {
        if self.is_replaying() {
            return Err(invalid("Take control before directing an animation"));
        }
        self.apply_motion(actor, state, direct, reset)?;
        self.trial.order(Order::Motion {
            actor,
            state,
            direct,
            reset,
        });
        Ok(())
    }
    pub(super) fn apply_motion(
        &mut self,
        actor: u32,
        state: Option<u32>,
        direct: bool,
        reset: bool,
    ) -> io::Result<()> {
        let e = self
            .entity(actor)
            .ok_or_else(|| invalid("Missing animated actor"))?;
        let world = &mut self.runtime.app.world;
        let graph = world
            .get::<MotionGraph>(e)
            .ok_or_else(|| invalid("Attach a motion graph first"))?;
        let mut control = MotionPlayback::default();
        if let Some(state) = state {
            if graph.graph.node(state).is_none() {
                return Err(invalid("Unknown motion state"));
            }
            if direct {
                control.start(state, reset);
            } else {
                control.travel(state, reset);
            }
        }
        world
            .insert(e, control)
            .map_err(|_| invalid("Missing animated actor"))?;
        Ok(())
    }
}
