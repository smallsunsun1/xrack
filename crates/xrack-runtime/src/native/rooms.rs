//! Stage a detached snapshot. Only publish the returned room table after
//! the destination was accepted by the host.
use crate::world::*;
use std::collections::HashSet;

pub fn prepare(input: RoomSwitch) -> RoomWrite {
    let rooms = if input.incoming.valid {
        input.incoming.rooms
    } else {
        let mut rooms = input.cached;
        if !input.source.is_empty() && input.departure.valid {
            let section = GameSaveSection {
                id: input.source,
                tokens: input.departure.tokens,
            };
            if let Some(old) = rooms.iter_mut().find(|s| s.id == section.id) {
                *old = section
            } else {
                rooms.push(section)
            }
        }
        rooms
    };
    let cached = rooms.iter().find(|r| r.id == input.target);
    let entry = GameRoomEntry {
        room: input.target,
        entrance: input.entrance,
        saved: cached.is_some(),
        tokens: cached.map(|s| s.tokens.clone()).unwrap_or_default(),
    };
    RoomWrite { entry, rooms }
}
const VERSION: &str = "xrack-room-travel-1";
pub fn encode(world: String, archive: GameRoomArchive) -> Vec<String> {
    if !archive.valid
        || world.is_empty()
        || archive.room.is_empty()
        || !archive.rooms.iter().any(|s| s.id == archive.room)
    {
        return vec![];
    }
    let rooms = GameSaveBundle {
        valid: true,
        sections: archive.rooms,
    }
    .encode();
    if rooms.is_empty() {
        return vec![];
    }
    GameSaveBundle {
        valid: true,
        sections: vec![
            GameSaveSection {
                id: "world".into(),
                tokens: vec![VERSION.into(), world, archive.room, archive.entrance],
            },
            GameSaveSection {
                id: "rooms".into(),
                tokens: rooms,
            },
        ],
    }
    .encode()
}
pub fn decode(world: String, tokens: Vec<String>, known: RoomList) -> GameRoomArchive {
    fn parse(world: &str, tokens: &[String], known: RoomList) -> Option<GameRoomArchive> {
        let outer = GameSaveBundle::decode(tokens)?;
        if world.is_empty() || outer.sections.len() != 2 {
            return None;
        }
        let section = |name: &str| {
            outer
                .sections
                .iter()
                .find(|s| s.id == name)
                .map(|s| s.tokens.as_slice())
        };
        let [version, id, room, entrance] = section("world")? else {
            return None;
        };
        if version != VERSION || id != world || room.is_empty() {
            return None;
        }
        let rooms = GameSaveBundle::decode(section("rooms")?)?.sections;
        let ids: HashSet<_> = known.rooms.into_iter().map(|r| r.id).collect();
        if !rooms.iter().any(|s| s.id == *room) || rooms.iter().any(|s| !ids.contains(&s.id)) {
            return None;
        }
        Some(GameRoomArchive {
            valid: true,
            room: room.clone(),
            entrance: entrance.clone(),
            rooms,
        })
    }
    parse(&world, &tokens, known).unwrap_or_default()
}
