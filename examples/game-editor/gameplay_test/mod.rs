//! Studio tools, player sessions and matching source and AOT actor code.
mod action_chain;
mod campaign;
mod character;
mod collision;
mod distribution;
mod groups;
mod lift;
mod platform;
mod replay;
mod sensors;
mod shots;
mod state_channel;
mod timing;
use super::{drag, projects, wait_for_import};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use xrack_ecs::Inspection;
use xrack_game::{
    activity::InputActions,
    map::WorldMap,
    navigation::TopDownController,
    physics::{
        Area2D, AreaEvent2D, AreaPhase, Collider2D, CollisionLayers, Footprint, RayCast2D, Shape2D,
    },
};
use xrack_game_editor::{
    self as studio,
    play::{Appearance, Session},
};
use xrack_runtime::{ComponentExt, Value};
