//! Length-prefixed sections. No allocation is based on an unchecked archive count.
use super::*;

impl GameSaveBundle {
    pub fn encode(&self) -> Vec<String> {
        let mut out = vec![
            "xrack-game-save-1".to_owned(),
            self.sections.len().to_string(),
        ];
        let mut ids = HashSet::new();
        for s in &self.sections {
            if s.id.is_empty() || !ids.insert(&s.id) {
                return Vec::new();
            }
            out.push(s.id.clone());
            out.push(s.tokens.len().to_string());
            out.extend_from_slice(&s.tokens);
        }
        out
    }
    pub fn decode(tokens: &[String]) -> Option<Self> {
        let [version, n, rest @ ..] = tokens else {
            return None;
        };
        let mut rest = rest;
        if version != "xrack-game-save-1" {
            return None;
        }
        let count = n.parse::<usize>().ok()?;
        if count > rest.len() / 2 {
            return None;
        }
        let mut ids = HashSet::new();
        let mut sections = Vec::new();
        for _ in 0..count {
            let [id, size, data @ ..] = rest else {
                return None;
            };
            if id.is_empty() || !ids.insert(id) {
                return None;
            }
            let (part, left) = data.split_at_checked(size.parse().ok()?)?;
            sections.push(GameSaveSection {
                id: id.clone(),
                tokens: part.to_vec(),
            });
            rest = left;
        }
        rest.is_empty().then_some(Self {
            valid: true,
            sections,
        })
    }
}
fn life(v: WorldLifetime) -> String {
    match v {
        WorldLifetime::Room => "room",
        WorldLifetime::World => "world",
        WorldLifetime::Visit => "visit",
    }
    .into()
}
fn read_life(s: &str) -> Option<WorldLifetime> {
    Some(match s {
        "world" => WorldLifetime::World,
        "room" => WorldLifetime::Room,
        "visit" => WorldLifetime::Visit,
        _ => return None,
    })
}
pub(super) fn scalar(s: &str) -> Option<f64> {
    let n = s.parse::<f64>().ok()?;
    n.is_finite().then_some(n)
}
pub(super) fn write_vector(t: &mut Vec<String>, v: Vector3D) {
    t.extend([v.x, v.y, v.z].map(|x| x.to_string()));
}
pub(super) fn read_vector(t: &[String]) -> Option<Vector3D> {
    let [x, y, z, ..] = t else {
        return None;
    };
    Some(Vector3D::new(scalar(x)?, scalar(y)?, scalar(z)?))
}
pub(super) fn write_pose(t: &mut Vec<String>, p: GameSpawnPose) {
    t.extend([p.center.x.0.to_string(), p.center.y.0.to_string()]);
    write_vector(t, vector(p.position));
    t.extend(p.orientation.components().map(|x| x.to_string()));
}
pub(super) fn read_orientation(t: &[String]) -> Option<Quaternion3D> {
    let [x, y, z, w, ..] = t else {
        return None;
    };
    let (x, y, z, w) = (scalar(x)?, scalar(y)?, scalar(z)?, scalar(w)?);
    if (x.hypot(y).hypot(z.hypot(w)) - 1.).abs() > 1e-6 {
        return None;
    }
    Some(Quaternion3D::new(x, y, z, w))
}
pub(super) fn read_pose(t: &[String]) -> Option<GameSpawnPose> {
    let [u, v, ..] = t else {
        return None;
    };
    Some(GameSpawnPose {
        center: Point2D::new(Length(scalar(u)?), Length(scalar(v)?)),
        position: point(read_vector(&t[2..])?),
        orientation: read_orientation(t.get(5..)?)?,
    })
}
impl WorldSnapshot {
    pub fn encode(&self) -> Vec<String> {
        if self.world.is_empty() || self.room.is_empty() {
            return vec![];
        }
        let mut parts = vec![GameSaveSection {
            id: "world".into(),
            tokens: vec![
                "xrack-world-4".into(),
                self.world.clone(),
                self.room.clone(),
                self.spawned.len().to_string(),
                self.motions.len().to_string(),
                self.targets.len().to_string(),
            ],
        }];
        for (i, p) in self.spawned.iter().enumerate() {
            let mut tokens = vec![
                p.id.clone(),
                p.prefab.clone(),
                p.room.clone(),
                life(p.lifetime),
            ];
            write_pose(&mut tokens, p.pose);
            parts.push(GameSaveSection {
                id: format!("spawn/{i}"),
                tokens,
            });
        }
        for (i, m) in self.motions.iter().enumerate() {
            let mut tokens = vec![m.id.clone()];
            write_vector(&mut tokens, m.velocity);
            write_vector(&mut tokens, m.angular_velocity);
            parts.push(GameSaveSection {
                id: format!("motion/{i}"),
                tokens,
            });
        }
        for (i, t) in self.targets.iter().enumerate() {
            parts.push(GameSaveSection {
                id: format!("motor/{i}"),
                tokens: vec![t.id.clone(), t.target.to_string()],
            });
        }
        for (i, p) in self.items.iter().enumerate() {
            let mut tokens = vec![
                p.id.clone(),
                p.prefab.clone(),
                p.part.clone(),
                p.kind.clone(),
                p.parent.to_string(),
                life(p.lifetime),
                p.room.clone(),
                u8::from(p.removed).to_string(),
                p.value.to_string(),
            ];
            write_pose(&mut tokens, p.pose);
            if p.parent < 0 {
                write_vector(&mut tokens, p.rotation);
                write_vector(&mut tokens, p.scale);
            }
            tokens.extend_from_slice(&p.data);
            parts.push(GameSaveSection {
                id: format!("part/{i}"),
                tokens,
            });
        }
        GameSaveBundle {
            valid: true,
            sections: parts,
        }
        .encode()
    }

    pub fn decode(tokens: &[String]) -> Option<Self> {
        let bundle = GameSaveBundle::decode(tokens)?;
        let (header, rows) = bundle.sections.split_first()?;
        let [version, world, room, count, counts @ ..] = header.tokens.as_slice() else {
            return None;
        };
        if header.id != "world" || world.is_empty() || room.is_empty() {
            return None;
        }
        let (moving, motors) = match (version.as_str(), counts) {
            ("xrack-world-4", [m, n]) => (m.parse::<usize>().ok()?, n.parse::<usize>().ok()?),
            ("xrack-world-3", [m]) => (m.parse().ok()?, 0),
            ("xrack-world-1" | "xrack-world-2", []) => (0, 0),
            _ => return None,
        };
        let (spawns, rows) = rows.split_at_checked(count.parse().ok()?)?;
        let (motions, rows) = rows.split_at_checked(moving)?;
        let (targets, rows) = rows.split_at_checked(motors)?;
        if spawns.len() > rows.len() || motions.len() > rows.len() {
            return None;
        }
        let mut result = Self {
            world: world.clone(),
            room: room.clone(),
            ..Default::default()
        };
        for (i, s) in spawns.iter().enumerate() {
            let f = &s.tokens;
            if s.id != format!("spawn/{i}") || f.len() != 13 {
                return None;
            }
            result.spawned.push(WorldPlacement {
                id: f[0].clone(),
                prefab: f[1].clone(),
                room: f[2].clone(),
                lifetime: read_life(&f[3])?,
                pose: read_pose(&f[4..])?,
            });
        }
        for (i, s) in motions.iter().enumerate() {
            let f = &s.tokens;
            if s.id != format!("motion/{i}") || f.len() != 7 {
                return None;
            }
            result.motions.push(WorldSavedMotion {
                id: f[0].clone(),
                velocity: read_vector(&f[1..])?,
                angular_velocity: read_vector(&f[4..])?,
            });
        }
        for (i, s) in targets.iter().enumerate() {
            if s.id != format!("motor/{i}") || s.tokens.len() != 2 {
                return None;
            }
            result.targets.push(WorldMotorTarget {
                id: s.tokens[0].clone(),
                target: scalar(&s.tokens[1])?,
            });
        }
        let mut anchor = -1;
        for (i, s) in rows.iter().enumerate() {
            let f = &s.tokens;
            if s.id != format!("part/{i}") || f.len() < 18 {
                return None;
            }
            let parent = f[4].parse::<i64>().ok()?;
            if parent == -1 {
                anchor = i as i64;
            }
            if anchor < 0 || parent < -1 {
                return None;
            }
            let extended = parent < 0 && version != "xrack-world-1";
            let (rotation, scale, begin) = if extended {
                let v = read_vector(f.get(21..)?)?;
                if !valid_scale(v) {
                    return None;
                }
                (read_vector(&f[18..])?, v, 24)
            } else {
                (Vector3D::default(), ONE, 18)
            };
            result.items.push(WorldItem {
                id: f[0].clone(),
                prefab: f[1].clone(),
                part: f[2].clone(),
                kind: f[3].clone(),
                parent,
                anchor,
                lifetime: read_life(&f[5])?,
                room: f[6].clone(),
                removed: match f[7].as_str() {
                    "0" => false,
                    "1" => true,
                    _ => return None,
                },
                value: f[8].parse().ok()?,
                pose: read_pose(&f[9..])?,
                rotation,
                scale,
                data: f[begin..].to_vec(),
            });
        }
        Some(result)
    }
}

impl InventorySavePayload {
    pub fn encode(&self) -> Vec<String> {
        let mut out = vec!["inventory-1".to_owned()];
        for s in &self.stacks {
            out.extend([s.id.clone(), s.count.to_string()]);
        }
        out
    }
    pub fn decode(tokens: &[String]) -> Option<Self> {
        let (v, rows) = tokens.split_first()?;
        let (rows, rest) = rows.as_chunks::<2>();
        if v != "inventory-1" || !rest.is_empty() {
            return None;
        }
        let mut ids = HashSet::new();
        let mut stacks = Vec::new();
        for [id, count] in rows {
            let count = count.parse::<i64>().ok()?;
            if id.is_empty() || !ids.insert(id) || count <= 0 {
                return None;
            }
            stacks.push(InventoryStack {
                id: id.clone(),
                count,
            });
        }
        Some(Self {
            valid: true,
            stacks,
        })
    }
}

impl ObjectiveSavePayload {
    pub fn encode(&self) -> Vec<String> {
        let mut out = vec!["objectives-1".to_owned()];
        for e in &self.events {
            out.extend([e.id.clone(), e.key.clone(), e.amount.to_string()]);
        }
        out
    }
    pub fn decode(tokens: &[String]) -> Option<Self> {
        let (v, rows) = tokens.split_first()?;
        let (rows, rest) = rows.as_chunks::<3>();
        if v != "objectives-1" || !rest.is_empty() {
            return None;
        }
        let mut keys = HashSet::new();
        let mut events = Vec::new();
        for [id, key, amount] in rows {
            let amount = amount.parse::<i64>().ok()?;
            if id.is_empty() || key.is_empty() || !keys.insert(key) || amount <= 0 {
                return None;
            }
            events.push(ObjectiveEvent {
                id: id.clone(),
                key: key.clone(),
                amount,
            });
        }
        Some(Self {
            valid: true,
            events,
        })
    }
}
