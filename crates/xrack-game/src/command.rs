//! Portable gameplay commands use stable scene IDs. Raw device events and
//! local UI actions are resolved before reaching this boundary.
use serde::{Deserialize, Serialize};
use std::io;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum GameplayCommand {
    Notify {
        sender: u32,
        group: String,
        value: i64,
        delivery: crate::groups::Delivery,
    },
    Motion {
        actor: u32,
        state: Option<u32>,
        direct: bool,
        reset: bool,
    },
    Move {
        actor: u32,
        #[serde(with = "coordinates")]
        point: [f64; 2],
    },
    Slot {
        actor: u32,
        slot: u32,
        target: u32,
    },
    Buy {
        actor: u32,
        item: u32,
    },
    Equip {
        actor: u32,
        item: u32,
        enabled: bool,
    },
    Choice {
        actor: u32,
        beat: u32,
        accept: bool,
    },
}

impl GameplayCommand {
    pub fn validate(&self) -> io::Result<()> {
        match *self {
            Self::Notify {
                sender, ref group, ..
            } if sender != 0 && crate::groups::Groups::valid_name(group) => {}
            Self::Motion {
                actor,
                state,
                direct,
                reset,
            } if actor != 0
                && match state {
                    Some(id) => id > 0,
                    None => !direct && reset,
                } => {}
            Self::Move { actor, point } if actor != 0 && point.into_iter().all(f64::is_finite) => {}
            Self::Slot {
                actor,
                slot,
                target,
            } if actor != 0 && target != 0 && (slot as usize) < crate::abilities::MAX_SLOTS => {}
            Self::Choice { actor, .. } if actor != 0 => {}
            Self::Buy { actor, item } | Self::Equip { actor, item, .. }
                if actor != 0 && item != 0 => {}
            _ => return Err(io::Error::other("Invalid recorded gameplay command")),
        }
        Ok(())
    }
}

// Keep the exact bit pattern across JSON and replay on another backend.
mod coordinates {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    pub fn serialize<S: Serializer>(p: &[f64; 2], s: S) -> Result<S::Ok, S::Error> {
        p.map(f64::to_bits).serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[f64; 2], D::Error> {
        Ok(<[u64; 2]>::deserialize(d)?.map(f64::from_bits))
    }
}
