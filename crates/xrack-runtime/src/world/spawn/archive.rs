//! Spawn archives store logical slots and local offsets, never runtime tickets
//! or solver IDs. All sizes and offsets are checked before indexing.
use super::*;
use crate::world::archive::{read_orientation, read_pose, read_vector, write_pose, write_vector};

fn valid_motion(pool: &GameSpawnSnapshot, states: &[GameSpawnBodyMotion]) -> bool {
    let mut used = HashSet::new();
    states.len() <= pool.rows.len()
        && states.iter().all(|s| {
            let m = &s.motion;
            used.insert(s.slot)
                && !s.kind.is_empty()
                && pool
                    .rows
                    .get(s.slot as usize)
                    .is_some_and(|r| r.kind == s.kind)
                && physics::fits(vector(m.position))
                && physics::fits(m.velocity)
                && physics::fits(m.angular_velocity)
        })
}
fn physical(p: GameSpawnPose) -> bool {
    physics::fits(vector(p.position))
        && physics::fits(Vector3D::new(p.center.x.0 / 100., p.center.y.0 / 100., 0.))
}

impl GameSpawnSnapshot {
    pub fn encode_pool(&self, key: &str, selected: i64) -> Option<Vec<String>> {
        if key.is_empty() || !self.valid_selection(selected) || !self.is_valid() {
            return None;
        }
        let version = if !self.parents.is_empty() {
            "spawn-pool-3"
        } else if !self.queued.is_empty() {
            "spawn-pool-2"
        } else {
            "spawn-pool-1"
        };
        let mut out = vec![
            version.into(),
            key.into(),
            self.tick.to_string(),
            selected.to_string(),
            self.rows.len().to_string(),
            self.free.len().to_string(),
        ];
        for row in &self.rows {
            if !physical(row.pose) {
                return None;
            }
            out.push(row.kind.clone());
            out.push(row.deadline.to_string());
            write_pose(&mut out, row.pose);
        }
        out.extend(self.free.iter().map(i64::to_string));
        if !self.parents.is_empty() || !self.queued.is_empty() {
            out.push(self.queued.len().to_string());
            out.extend(self.queued.iter().chain(&self.parents).map(i64::to_string));
        }
        Some(out)
    }

    pub fn decode_pool(key: &str, tokens: &[String]) -> Option<(Self, i64)> {
        let [version, id, tick, selected, n, free, rest @ ..] = tokens else {
            return None;
        };
        if key.is_empty() || id != key {
            return None;
        }
        let (n, k) = (n.parse::<usize>().ok()?, free.parse::<usize>().ok()?);
        if n > LIMIT || k > n {
            return None;
        }
        let (rows, rest) = rest.split_at_checked(n * 11)?;
        let (free, rest) = rest.split_at_checked(k)?;
        let (queued, parents) = match (version.as_str(), rest) {
            ("spawn-pool-1", []) => (&[][..], &[][..]),
            ("spawn-pool-2" | "spawn-pool-3", [count, rest @ ..]) => {
                let count = count.parse::<usize>().ok()?;
                if count > n - k {
                    return None;
                }
                let (q, p) = rest.split_at_checked(count)?;
                if version == "spawn-pool-2" {
                    if q.is_empty() || !p.is_empty() {
                        return None;
                    }
                } else if n == 0 || p.len() != n {
                    return None;
                }
                (q, p)
            }
            _ => return None,
        };
        let indices = |values: &[String]| {
            values
                .iter()
                .map(|v| v.parse::<i64>().ok())
                .collect::<Option<Vec<_>>>()
        };
        let mut snapshot = Self {
            tick: tick.parse().ok()?,
            free: indices(free)?,
            queued: indices(queued)?,
            parents: indices(parents)?,
            rows: vec![],
        };
        for row in rows.as_chunks::<11>().0 {
            let pose = read_pose(&row[2..])?;
            if !physical(pose) {
                return None;
            }
            snapshot.rows.push(GameSpawnSnapshotRow {
                kind: row[0].clone(),
                deadline: row[1].parse().ok()?,
                pose,
            });
        }
        let selected = selected.parse().ok()?;
        (snapshot.valid_selection(selected) && snapshot.is_valid()).then_some((snapshot, selected))
    }
}

impl GameSpawnSave {
    pub fn world(&self, id: &str) -> Option<&GameSpawnMotionSection> {
        self.worlds.iter().find(|section| section.id == id)
    }
    pub fn encode(&self, key: &str) -> Vec<String> {
        let Some(header) = self.pool.encode_pool(key, self.selected_slot) else {
            return vec![];
        };
        let mut sections = vec![GameSaveSection {
            id: "pool".into(),
            tokens: header,
        }];
        for section in &self.worlds {
            if !valid_motion(&self.pool, &section.bodies) {
                return vec![];
            }
            let mut tokens = vec!["spawn-motion-1".to_owned()];
            for state in &section.bodies {
                let m = &state.motion;
                tokens.extend([state.slot.to_string(), state.kind.clone()]);
                write_vector(&mut tokens, vector(m.position));
                tokens.extend(m.orientation.components().map(|v| v.to_string()));
                write_vector(&mut tokens, m.velocity);
                write_vector(&mut tokens, m.angular_velocity);
            }
            sections.push(GameSaveSection {
                id: section.id.clone(),
                tokens,
            });
        }
        GameSaveBundle {
            valid: true,
            sections,
        }
        .encode()
    }
    pub fn decode(key: &str, tokens: &[String]) -> Option<Self> {
        let archive = GameSaveBundle::decode(tokens)?;
        let header = archive.sections.iter().find(|s| s.id == "pool")?;
        let (pool, selected_slot) = GameSpawnSnapshot::decode_pool(key, &header.tokens)?;
        let mut worlds = vec![];
        for section in archive.sections.into_iter().filter(|s| s.id != "pool") {
            let (version, values) = section.tokens.split_first()?;
            let (rows, rest) = values.as_chunks::<15>();
            if version != "spawn-motion-1" || !rest.is_empty() || rows.len() > pool.rows.len() {
                return None;
            }
            let mut bodies = vec![];
            for row in rows {
                let motion = RigidBodyMotion3D {
                    body: 0,
                    position: point(read_vector(&row[2..])?),
                    orientation: read_orientation(&row[5..])?,
                    velocity: read_vector(&row[9..])?,
                    angular_velocity: read_vector(&row[12..])?,
                };
                bodies.push(GameSpawnBodyMotion {
                    slot: row[0].parse().ok()?,
                    kind: row[1].clone(),
                    motion,
                });
            }
            if !valid_motion(&pool, &bodies) {
                return None;
            }
            worlds.push(GameSpawnMotionSection {
                id: section.id,
                bodies,
            });
        }
        Some(Self {
            valid: true,
            pool,
            selected_slot,
            worlds,
        })
    }
}
