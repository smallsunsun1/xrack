//! Typed archive entry points. The section envelope and checkpoint format are
//! shared with ordinary game saves and replays.
use super::replay::{decode_checkpoint, encode_checkpoint};
use crate::world::*;

pub fn encode_spawn(key: String, save: GameSpawnSave) -> Vec<String> {
    save.encode(&key)
}

pub fn decode_spawn(key: String, tokens: Vec<String>) -> GameSpawnSave {
    GameSpawnSave::decode(&key, &tokens).unwrap_or_else(|| GameSpawnSave {
        selected_slot: -1,
        ..Default::default()
    })
}

const HEADER: &str = "chunk-world-1";
const PREFIX: &str = "chunk:";
const MAX_FIELDS: usize = 64;

impl ChunkWorldSave {
    pub fn encode(self, world: &str) -> Vec<String> {
        if !self.valid || self.spawn == CheckpointSpawn::Unset || world.is_empty() {
            return vec![];
        }
        let header = encode_checkpoint(CheckpointSnapshot {
            id: world.into(),
            spawn: self.spawn,
            fields: vec![],
        });
        if header.is_empty() {
            return vec![];
        }
        let mut sections = vec![GameSaveSection {
            id: HEADER.into(),
            tokens: header,
        }];
        for checkpoint in self.checkpoints {
            if checkpoint.fields.len() > MAX_FIELDS {
                return vec![];
            }
            let id = format!("{PREFIX}{}", checkpoint.id);
            let tokens = encode_checkpoint(checkpoint);
            if tokens.is_empty() {
                return vec![];
            }
            sections.push(GameSaveSection { id, tokens });
        }
        // GameSaveBundle enforces unique section ids on both paths.
        GameSaveBundle {
            valid: true,
            sections,
        }
        .encode()
    }

    pub fn decode(world: &str, tokens: &[String]) -> Option<Self> {
        if world.is_empty() {
            return None;
        }
        let bundle = GameSaveBundle::decode(tokens)?;
        let mut spawn = None;
        let mut checkpoints = Vec::new();
        for section in bundle.sections {
            let record = decode_checkpoint(section.tokens);
            if section.id == HEADER {
                if record.id != world
                    || record.spawn == CheckpointSpawn::Unset
                    || !record.fields.is_empty()
                {
                    return None;
                }
                spawn = Some(record.spawn);
            } else {
                if record.id.is_empty()
                    || record.fields.len() > MAX_FIELDS
                    || section.id.strip_prefix(PREFIX)? != record.id
                {
                    return None;
                }
                checkpoints.push(record);
            }
        }
        Some(Self {
            valid: true,
            spawn: spawn?,
            checkpoints,
        })
    }
}

pub fn encode_chunks(world: String, save: ChunkWorldSave) -> Vec<String> {
    save.encode(&world)
}
pub fn decode_chunks(world: String, tokens: Vec<String>) -> ChunkWorldSave {
    ChunkWorldSave::decode(&world, &tokens).unwrap_or_default()
}
