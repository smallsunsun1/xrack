//! Only the desktop launcher can authorize an executable. No path to
//! executable code is read from a scene, preference or project manifest.
use super::{EditorPlugin, WorldMap, invalid};
use crate::plugin_api::{Change, MAX_BYTES, Reply, Request, Selection, Transform, VERSION};
use std::{
    collections::BTreeSet,
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub struct ProcessPlugin {
    exe: PathBuf,
    name: String,
}
impl ProcessPlugin {
    pub fn new(path: &Path) -> io::Result<Self> {
        let exe = path.canonicalize()?;
        if !exe.is_file() || exe == std::env::current_exe()?.canonicalize()? {
            return Err(invalid("Choose a plugin executable"));
        }
        let name = exe
            .file_stem()
            .and_then(|n| n.to_str())
            .ok_or_else(|| invalid("Invalid plugin name"))?
            .to_owned();
        Ok(Self { exe, name })
    }
    fn run_process(&self, request: &Request) -> io::Result<Reply> {
        let bytes = serde_json::to_vec(request)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(invalid("Plugin request exceeds budget"));
        }
        let mut input = tempfile::tempfile()?;
        input.write_all(&bytes)?;
        input.rewind()?;
        let mut output = tempfile::tempfile()?;
        let mut child = Command::new(&self.exe)
            .stdin(input)
            .stdout(output.try_clone()?)
            .stderr(Stdio::null())
            .spawn()?;
        let start = Instant::now();
        let result = (|| -> io::Result<()> {
            loop {
                if output.metadata()?.len() > MAX_BYTES {
                    return Err(invalid("Plugin response exceeds budget"));
                }
                if let Some(status) = child.try_wait()? {
                    if !status.success() {
                        return Err(invalid("Plugin failed. Draft unchanged"));
                    }
                    return Ok(());
                }
                if start.elapsed() > Duration::from_secs(3) {
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "Plugin timed out"));
                }
                std::thread::sleep(Duration::from_millis(8));
            }
        })();
        if let Err(error) = result {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        output.rewind()?;
        let mut bytes = vec![];
        output.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(invalid("Plugin response exceeds budget"));
        }
        Ok(serde_json::from_slice(&bytes)?)
    }
}
use xrack_game::scene::SceneTransform;

fn pose(t: Transform) -> SceneTransform {
    let [x, y, z] = t.translation;
    let [pitch, yaw, roll] = t.rotation;
    let [scale_x, scale_y, scale_z] = t.scale;
    SceneTransform {
        x,
        y,
        z,
        pitch,
        yaw,
        roll,
        scale_x,
        scale_y,
        scale_z,
    }
}
fn apply(map: &mut WorldMap, selection: &[u32], reply: Reply) -> io::Result<()> {
    if reply.version != VERSION || reply.changes.len() > 256 {
        return Err(invalid("Unsupported plugin response"));
    }
    let allowed: BTreeSet<_> = selection.iter().copied().collect();
    let valid = |ids: &[u32]| {
        !ids.is_empty()
            && ids.len() <= allowed.len()
            && ids.iter().all(|id| allowed.contains(id))
            && ids.iter().collect::<BTreeSet<_>>().len() == ids.len()
    };
    let mut draft = map.clone();
    for change in reply.changes {
        match change {
            Change::Rename { id, label } if allowed.contains(&id) => draft.set_label(id, &label)?,
            Change::Translate { ids, delta } if valid(&ids) => {
                draft.translate_3d(&ids, delta)?;
            }
            Change::SetLocal { id, pose: t }
                if allowed.contains(&id) && draft.transform3d(id)?.is_some() =>
            {
                draft.set_transform3d(id, pose(t))?;
            }
            Change::TransformAbout { ids, pivot, change } if valid(&ids) => {
                draft.transform_about_3d(&ids, pivot, pose(change))?;
            }
            _ => return Err(invalid("Plugin operation outside the selected objects")),
        }
    }
    draft.validate()?;
    *map = draft;
    Ok(())
}
impl EditorPlugin for ProcessPlugin {
    fn title(&self) -> &str {
        &self.name
    }
    fn describe(&self, _: &WorldMap, ids: &[u32]) -> String {
        format!("{} · {} selected", self.name, ids.len())
    }
    fn apply(&self, map: &mut WorldMap, ids: &[u32]) -> io::Result<()> {
        if ids.is_empty() || ids.len() > 256 {
            return Err(invalid("Select between 1 and 256 objects"));
        }
        let mut selection = Vec::new();
        for &id in ids {
            let object = map
                .objects
                .iter()
                .find(|p| p.id == id)
                .ok_or_else(|| invalid("Missing plugin target"))?;
            let p = map.world_pose(id)?.origin();
            selection.push(Selection {
                id,
                kind: object.kind.clone(),
                label: map.label(id).unwrap_or_default().into(),
                parent: map.scene.parent_id(id),
                position: [p.x, p.y, p.z],
                local: map.transform3d(id)?.map(|p| Transform {
                    translation: [p.x, p.y, p.z],
                    rotation: [p.pitch, p.yaw, p.roll],
                    scale: [p.scale_x, p.scale_y, p.scale_z],
                }),
            });
        }
        let reply = self.run_process(&Request {
            version: VERSION,
            selection,
        })?;
        apply(map, ids, reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plugin_transform_is_scoped_and_transactional() -> io::Result<()> {
        let mut map = WorldMap::new_scene()?;
        let id = map.place_3d("post", None, SceneTransform::default())?;
        let t = Transform {
            translation: [1., 0., 0.],
            rotation: [0.; 3],
            scale: [1.; 3],
        };
        let set = || Change::SetLocal { id, pose: t };
        let scale = |ids| Change::TransformAbout {
            ids,
            pivot: [0.; 3],
            change: Transform {
                translation: [0.; 3],
                scale: [2.; 3],
                ..t
            },
        };
        let reply = |changes| Reply {
            version: VERSION,
            changes,
        };
        let before = map.clone();
        for invalid in [vec![id, id], vec![id + 1], vec![]] {
            assert!(apply(&mut map, &[id], reply(vec![set(), scale(invalid)])).is_err());
            assert_eq!(map, before);
        }
        apply(&mut map, &[id], reply(vec![set(), scale(vec![id])]))?;
        assert_eq!(map.world_pose(id)?.origin().x, 2.);
        Ok(())
    }
}
