//! Standalone typed assets use the same reflected records as a scene.
//! Edits and validation happen before history or the disk revision changes.
pub mod material;
pub mod timeline;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use xrack_ecs::{FieldEdit, Fields, Inspection, Reflect, Registry};
use xrack_game::{
    animation::Animator,
    effects::{Emitter, ParticleEffect},
    graph::MaterialGraph,
    map::History,
};
const LIMIT: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Audio,
    Material,
    Animation,
    Particles,
}
fn invalid(msg: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}
impl Kind {
    pub fn from_path(path: &Path) -> io::Result<Self> {
        match path.extension().and_then(|s| s.to_str()) {
            Some("xrmix") => Ok(Self::Audio),
            Some("xrmaterial") => Ok(Self::Material),
            Some("xranim") => Ok(Self::Animation),
            Some("xreffect") => Ok(Self::Particles),
            _ => Err(invalid(
                "Expected .xrmaterial, .xranim, .xreffect or .xrmix",
            )),
        }
    }
    pub fn component(self) -> &'static str {
        match self {
            Self::Audio => "AudioMix",
            Self::Material => "MaterialGraph",
            Self::Animation => "Animator",
            Self::Particles => "ParticleEffect",
        }
    }
    fn defaults(self) -> Fields {
        match self {
            Self::Material => {
                use xrack_game::graph::{Node, NodeKind, Wire};
                let mut material = MaterialGraph::default();
                material.graph.nodes[0].x = 365;
                material.graph.nodes[0].y = 140;
                material.graph.nodes[0].kind = NodeKind::Finish {
                    roughness: 84,
                    metal: 55,
                    glow: 0,
                };
                material.graph.nodes.push(Node {
                    id: 2,
                    x: 48,
                    y: 140,
                    kind: NodeKind::Color([98, 166, 204]),
                });
                material.graph.wires.push(Wire {
                    from: 1,
                    to: 2,
                    ..Default::default()
                });
                Inspection::collect(&material).stored
            }
            Self::Audio => Inspection::collect(&xrack_game::audio::AudioMix::default()).stored,
            Self::Animation => Inspection::collect(&Animator::default()).stored,
            Self::Particles => {
                Inspection::collect(&ParticleEffect {
                    layers: vec![Emitter::mist()],
                })
                .stored
            }
        }
    }
    pub fn validate(self, fields: &Fields) -> io::Result<()> {
        match self {
            Self::Material => {
                MaterialGraph::from_fields(fields)
                    .map_err(invalid)?
                    .surface_program()
                    .map_err(invalid)?;
            }
            Self::Animation => {
                let a = Animator::from_fields(fields).map_err(invalid)?;
                if [&a.idle, &a.travel, &a.hurt, &a.cast, &a.fallen]
                    .iter()
                    .any(|name| name.len() > 256 || name.chars().any(char::is_control))
                {
                    return Err(invalid("Invalid clip name"));
                }
            }
            Self::Audio => xrack_game::audio::AudioMix::from_fields(fields)
                .map_err(invalid)?
                .validate()
                .map_err(invalid)?,
            Self::Particles => ParticleEffect::from_fields(fields)
                .map_err(invalid)?
                .validate()
                .map_err(invalid)?,
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileData {
    version: u32,
    kind: Kind,
    fields: Fields,
    #[serde(default, skip_serializing_if = "Fields::is_empty")]
    clip_edits: Fields,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct AssetState {
    fields: Fields,
    clip_edits: Fields,
}
pub fn decode(kind: Kind, bytes: &[u8]) -> io::Result<Fields> {
    Ok(decode_state(kind, bytes)?.fields)
}
fn decode_state(kind: Kind, bytes: &[u8]) -> io::Result<AssetState> {
    if bytes.len() > LIMIT {
        return Err(invalid("Asset exceeds 4 MiB"));
    }
    let data: FileData = serde_json::from_slice(bytes)?;
    if data.version != 1 || data.kind != kind {
        return Err(invalid("Unexpected asset type or version"));
    }
    kind.validate(&data.fields)?;
    if !data.clip_edits.is_empty() {
        if kind != Kind::Animation {
            return Err(invalid("Only animation resources can contain keyframes"));
        }
        crate::motion::Edits::from_fields(&data.clip_edits)
            .map_err(invalid)?
            .unpack()?;
    }
    Ok(AssetState {
        fields: data.fields,
        clip_edits: data.clip_edits,
    })
}
fn read(path: &Path) -> io::Result<Vec<u8>> {
    let file = fs::File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(invalid("Expected a regular asset file"));
    }
    let mut bytes = vec![];
    file.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > LIMIT {
        return Err(invalid("Asset exceeds 4 MiB"));
    }
    Ok(bytes)
}
pub struct AssetDocument {
    pub kind: Kind,
    pub path: PathBuf,
    original: Option<Vec<u8>>,
    history: History<AssetState>,
}
impl AssetDocument {
    pub fn open(path: &Path, create: bool) -> io::Result<Self> {
        let kind = Kind::from_path(path)?;
        let original = if create {
            if path.try_exists()? {
                return Err(invalid("Choose a new asset filename"));
            }
            None
        } else {
            Some(read(path)?)
        };
        let fields = match &original {
            Some(bytes) => decode_state(kind, bytes)?,
            None => AssetState {
                fields: kind.defaults(),
                ..Default::default()
            },
        };
        let mut doc = Self {
            kind,
            path: path.to_owned(),
            original,
            history: History::new(fields, 64),
        };
        if create {
            doc.save()?;
        } else {
            doc.history.mark_saved();
        }
        Ok(doc)
    }
    pub fn dirty(&self) -> bool {
        self.history.dirty()
    }
    pub fn fields(&self) -> &Fields {
        &self.history.current().fields
    }
    pub fn edit(&mut self, registry: &Registry, key: &str, value: &str) -> io::Result<()> {
        let fields = registry
            .edit_fields(
                self.kind.component(),
                Some(self.fields()),
                &[FieldEdit::Set(key, value)],
            )
            .map_err(invalid)?
            .stored;
        self.replace(fields)
    }
    pub fn replace(&mut self, fields: Fields) -> io::Result<()> {
        self.kind.validate(&fields)?;
        self.history.edit(|draft| {
            draft.fields = fields;
            Ok::<_, io::Error>(())
        })?;
        Ok(())
    }
    pub fn command(&mut self, op: &str) -> io::Result<()> {
        match op {
            "undo" => {
                self.history.undo();
            }
            "redo" => {
                self.history.redo();
            }
            "reset" => {
                let fields = self.kind.defaults();
                self.history.transaction("Reset resource", |draft| {
                    *draft = AssetState {
                        fields,
                        ..Default::default()
                    };
                    Ok::<_, io::Error>(())
                })?;
            }
            "reload" => {
                if self.dirty() {
                    return Err(invalid("Save or undo changes before reloading"));
                }
                *self = Self::open(&self.path, false)?;
            }
            "save" => self.save()?,
            _ => return Err(invalid("Unknown resource command")),
        }
        Ok(())
    }
    pub fn save(&mut self) -> io::Result<()> {
        self.kind.validate(self.fields())?;
        let bytes = serde_json::to_vec_pretty(&FileData {
            version: 1,
            kind: self.kind,
            fields: self.fields().clone(),
            clip_edits: self.history.current().clip_edits.clone(),
        })?;
        if bytes.len() > LIMIT {
            return Err(invalid("Asset exceeds 4 MiB"));
        }
        let dir = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(&bytes)?;
        temp.as_file().sync_all()?;
        if let Some(old) = &self.original {
            if read(&self.path)? != *old {
                return Err(invalid("Asset changed on disk. Reload before saving"));
            }
            temp.persist(&self.path).map_err(|e| e.error)?;
        } else {
            temp.persist_noclobber(&self.path).map_err(|e| e.error)?;
        }
        self.original = Some(bytes);
        self.history.mark_saved();
        Ok(())
    }
}

/// Peak-preserving envelope for the mixer and sound asset inspector.
/// Path coordinates use a 530 by 40 view box.
pub fn waveform(signal: &[[f32; 2]], columns: usize) -> String {
    use std::fmt::Write as _;
    let mut trace = String::new();
    let columns = columns.clamp(1, 176).min(signal.len());
    for i in 0..columns {
        let block = &signal[i * signal.len() / columns..(i + 1) * signal.len() / columns];
        let peak = block
            .as_flattened()
            .iter()
            .fold(0f32, |p, v| p.max(v.abs()));
        let h = (peak * 19.).clamp(0.35, 19.);
        let x = 1 + 528 * i / columns;
        let _ = write!(trace, "M{x} {:.1}V{:.1}", 20. - h, 20. + h);
    }
    trace
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_assets_validate_history_and_external_revisions() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let reg = crate::GameProfile::new()?;
        for (name, field, value) in [
            ("water.xrmaterial", "graph.nodes[0].x", "78"),
            ("walk.xranim", "idle", "Walk"),
            ("mist.xreffect", "layers[0].rate", "55"),
        ] {
            let p = temp.path().join(name);
            let mut doc = AssetDocument::open(&p, true)?;
            assert!(AssetDocument::open(&p, true).is_err());
            let old = doc.fields().clone();
            assert!(doc.edit(&reg, "missing", value).is_err());
            doc.edit(&reg, field, value)?;
            assert!(doc.dirty());
            doc.command("undo")?;
            assert_eq!(doc.fields(), &old);
            doc.command("redo")?;
            assert_eq!(doc.fields()[field], value);
            doc.save()?;
            assert_eq!(AssetDocument::open(&p, false)?.fields(), doc.fields());
            fs::write(&p, "foreign change")?;
            assert!(doc.save().is_err());
            assert_eq!(fs::read(&p)?, b"foreign change");
        }
        Ok(())
    }
}
