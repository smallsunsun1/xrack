//! Only the desktop launcher can authorize an executable. No path to
//! executable code is read from a scene, preference or project manifest.
use super::{EditorPlugin, Registry, WorldMap, invalid};
use crate::plugin_api::Scalar;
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
    extension: Option<crate::plugin_api::Extension>,
    importer: Option<super::super::ModelConverter>,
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
        Ok(Self {
            exe,
            name,
            extension: None,
            importer: None,
        })
    }
    /// Resolve capabilities only on an explicitly authorized process.
    pub fn extension(path: &Path) -> io::Result<Self> {
        let mut tool = Self::new(path)?;
        let info: crate::plugin_api::Extension = tool.exchange(Some("--xrack-describe"), &[])?;
        if info.version != VERSION
            || info.title.trim().is_empty()
            || info.title.len() > 128
            || info.inspectors.len() > 64
            || info
                .inspectors
                .iter()
                .any(|i| i.title.len() > 128 || i.component.len() > 96 || i.path.len() > 128)
        {
            return Err(invalid("Incompatible or oversized editor extension"));
        }
        if !info.imports.is_empty() {
            tool.importer = Some(super::super::ModelConverter::external(
                &tool.exe,
                info.imports.clone(),
            )?);
        }
        tool.name.clone_from(&info.title);
        tool.extension = Some(info);
        Ok(tool)
    }
    pub fn analyze(
        &self,
        data: &crate::plugin_api::ActorSamples,
    ) -> io::Result<Vec<crate::plugin_api::TraceNote>> {
        use crate::plugin_api::Diagnostics;
        if !self.extension.as_ref().is_some_and(|e| e.analyze_trace) {
            return Err(invalid("This extension does not declare a trace analyzer"));
        }
        if data.version != VERSION || data.samples.len() > 4096 || data.fields.len() > 3 {
            return Err(invalid(
                "Incompatible actor trace. Use at most 4096 samples and three watches",
            ));
        }
        let reply: Diagnostics =
            self.exchange(Some("--xrack-analyze"), &serde_json::to_vec(data)?)?;
        let ticks = data.samples.iter().map(|s| s.tick).collect::<BTreeSet<_>>();
        if reply.version != VERSION
            || reply.notes.len() > 128
            || reply.notes.iter().any(|n| {
                !ticks.contains(&n.tick)
                    || n.message.trim().is_empty()
                    || n.message.len() > 512
                    || n.message.chars().any(char::is_control)
            })
        {
            return Err(invalid("Invalid extension trace diagnostics"));
        }
        Ok(reply.notes)
    }
    fn run_process(&self, request: &Request) -> io::Result<Reply> {
        self.exchange(None, &serde_json::to_vec(request)?)
    }
    fn exchange<T: serde::de::DeserializeOwned>(
        &self,
        flag: Option<&str>,
        bytes: &[u8],
    ) -> io::Result<T> {
        if bytes.len() as u64 > MAX_BYTES {
            return Err(invalid("Plugin request exceeds budget"));
        }
        let mut input = tempfile::tempfile()?;
        input.write_all(bytes)?;
        input.rewind()?;
        let mut output = tempfile::tempfile()?;
        let mut child = Command::new(&self.exe)
            .args(flag)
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
fn eligible(name: &str, path: &str, p: &xrack_ecs::Property) -> bool {
    name != xrack_game::scene::TRANSFORM && super::super::balance::editable(name, path, p)
}

fn inspect(map: &WorldMap, id: u32, reg: &Registry, budget: &mut u64) -> io::Result<Vec<Scalar>> {
    let mut fields = Vec::new();
    if let Some(data) = map.scene.components(id) {
        for (name, stored) in data {
            if reg.version(name).is_none() {
                continue;
            }
            let record = reg
                .inspect_fields(name, Some(stored), None)
                .map_err(io::Error::other)?;
            for (path, p, value) in record.iter().filter(|(path, p, _)| eligible(name, path, p)) {
                // Bound intermediate allocations as well as the final JSON message.
                let cost = (name.len() + path.len() + value.len() + p.ty.len() + 64) as u64;
                *budget = budget
                    .checked_sub(cost)
                    .ok_or_else(|| invalid("Plugin selection exceeds the field budget"))?;
                fields.push(Scalar {
                    component: name.clone(),
                    path: path.to_owned(),
                    ty: p.ty.into(),
                    value: value.to_owned(),
                    min: p.min.map(str::to_owned),
                    max: p.max.map(str::to_owned),
                    step: p.step,
                });
            }
        }
    }
    Ok(fields)
}

fn apply(map: &mut WorldMap, selection: &[u32], reply: Reply, reg: &Registry) -> io::Result<()> {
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
    let mut edits = BTreeSet::new();
    let mut structural = BTreeSet::new();
    for change in reply.changes {
        match change {
            Change::Attach {
                id,
                component,
                initial,
            } if allowed.contains(&id) => {
                if !component_allowed(&component)
                    || !structural.insert((id, component.clone()))
                    || initial.len() > 256
                {
                    return Err(invalid("Duplicate or protected component change"));
                }
                let mut data = draft.scene.components(id).cloned().unwrap_or_default();
                if data.contains_key(&component) {
                    return Err(invalid("Component already attached"));
                }
                let prior = data.keys().cloned().collect::<BTreeSet<_>>();
                reg.attach_data(&mut data, &component)
                    .map_err(io::Error::other)?;
                for name in data.keys().filter(|s| !prior.contains(*s)) {
                    if !component_allowed(name) {
                        return Err(invalid("Protected component dependency"));
                    }
                }
                for (path, value) in initial {
                    if value.len() > 128 || !edits.insert((id, component.clone(), path.clone())) {
                        return Err(invalid("Duplicate or oversized initial field"));
                    }
                    let current = reg
                        .inspect_fields(&component, data.get(&component), None)
                        .map_err(io::Error::other)?;
                    if !current
                        .iter()
                        .any(|(key, p, _)| key == path && eligible(&component, key, p))
                    {
                        return Err(invalid("Protected initial field"));
                    }
                    let next = reg
                        .inspect_fields(
                            &component,
                            data.get(&component),
                            Some(xrack_ecs::FieldEdit::Set(&path, &value)),
                        )
                        .map_err(io::Error::other)?;
                    data.insert(component.clone(), next.stored);
                }
                draft.set_components(id, data)?;
            }
            Change::Detach {
                id,
                component,
                version,
            } if allowed.contains(&id) => {
                if !component_allowed(&component)
                    || reg.version(&component) != Some(version)
                    || !structural.insert((id, component.clone()))
                    || edits.iter().any(|(e, c, _)| *e == id && c == &component)
                {
                    return Err(invalid("Stale or protected component removal"));
                }
                let mut data = draft.scene.components(id).cloned().unwrap_or_default();
                if !reg
                    .detach_data(&mut data, &component)
                    .map_err(io::Error::other)?
                {
                    return Err(invalid("Component already absent"));
                }
                draft.set_components(id, data)?;
            }
            Change::SetField {
                id,
                component,
                path,
                expected,
                value,
            } if allowed.contains(&id) => {
                if !edits.insert((id, component.clone(), path.clone())) || value.len() > 128 {
                    return Err(invalid("Duplicate or oversized plugin edit"));
                }
                let mut data = draft
                    .scene
                    .components(id)
                    .cloned()
                    .ok_or_else(|| invalid("Missing selected component"))?;
                let stored = data
                    .get(&component)
                    .ok_or_else(|| invalid("Missing selected component"))?;
                let current = reg
                    .inspect_fields(&component, Some(stored), None)
                    .map_err(io::Error::other)?;
                if !current
                    .iter()
                    .any(|(k, p, v)| k == path && eligible(&component, k, p) && v == expected)
                {
                    return Err(invalid("Stale or protected plugin field"));
                }
                let next = reg
                    .inspect_fields(
                        &component,
                        Some(stored),
                        Some(xrack_ecs::FieldEdit::Set(&path, &value)),
                    )
                    .map_err(io::Error::other)?;
                data.insert(component.clone(), next.stored);
                draft.set_components(id, data)?;
            }
            Change::Reparent { id, parent }
                if allowed.contains(&id) && parent.is_none_or(|p| allowed.contains(&p)) =>
            {
                draft.reparent(id, parent)?;
            }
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
    if !edits.is_empty() || !structural.is_empty() {
        for (id, name, _) in &edits {
            super::super::nodes::validate(&draft, *id, name)?;
        }
        draft.validate_components(reg)?;
        draft.validate_references(reg)?;
        if !structural.is_empty() {
            super::super::play::validate_bodies(&draft, reg)?;
        }
    }
    draft.validate()?;
    *map = draft;
    Ok(())
}
fn component_allowed(name: &str) -> bool {
    name != xrack_game::scene::TRANSFORM
        && name != crate::logic::NAME
        && !name.starts_with("studio.")
}
impl EditorPlugin for ProcessPlugin {
    fn model_converter(&self) -> Option<super::super::ModelConverter> {
        self.importer.clone()
    }
    fn external_inspectors(&self) -> &[crate::plugin_api::Inspector] {
        self.extension
            .as_ref()
            .map_or(&[], |d| d.inspectors.as_slice())
    }
    fn check_export(&self, map: &WorldMap) -> io::Result<()> {
        if !self.extension.as_ref().is_some_and(|d| d.check_export) {
            return Ok(());
        }
        let mut summary = crate::plugin_api::ExportSummary {
            version: VERSION,
            objects: map.objects.len(),
            kinds: Default::default(),
            components: Default::default(),
        };
        for object in &map.objects {
            *summary.kinds.entry(object.kind.clone()).or_default() += 1;
            if let Some(data) = map.scene.components(object.id) {
                for name in data.keys().filter(|name| component_allowed(name)) {
                    *summary.components.entry(name.clone()).or_default() += 1;
                }
            }
        }
        let reply: crate::plugin_api::ExportDecision =
            self.exchange(Some("--xrack-check-export"), &serde_json::to_vec(&summary)?)?;
        if reply.version != VERSION {
            return Err(invalid("Incompatible export response"));
        }
        if let Some(message) = reply.error {
            return Err(io::Error::other(
                message.chars().take(1024).collect::<String>(),
            ));
        }
        Ok(())
    }
    fn title(&self) -> &str {
        &self.name
    }
    fn describe(&self, _: &WorldMap, ids: &[u32]) -> String {
        format!("{} · {} selected", self.name, ids.len())
    }
    fn apply(&self, map: &mut WorldMap, ids: &[u32]) -> io::Result<()> {
        let profile = crate::GameProfile::new()?;
        self.execute(map, ids, &profile)
    }
    fn run_registered(
        &self,
        key: &str,
        args: &std::collections::BTreeMap<String, i32>,
        map: &mut WorldMap,
        ids: &[u32],
        reg: &Registry,
    ) -> io::Result<()> {
        if key != "apply" || !args.is_empty() {
            return Err(invalid("Unknown plugin command or arguments"));
        }
        self.execute(map, ids, reg)
    }
}
impl ProcessPlugin {
    fn execute(&self, map: &mut WorldMap, ids: &[u32], reg: &Registry) -> io::Result<()> {
        if ids.is_empty()
            || ids.len() > 256
            || ids.iter().collect::<BTreeSet<_>>().len() != ids.len()
        {
            return Err(invalid("Select between 1 and 256 objects"));
        }
        let mut selection = Vec::new();
        let mut budget = MAX_BYTES;
        for &id in ids {
            let object = map
                .objects
                .iter()
                .find(|p| p.id == id)
                .ok_or_else(|| invalid("Missing plugin target"))?;
            let p = map.world_pose(id)?.origin();
            selection.push(Selection {
                id,
                components: map
                    .scene
                    .components(id)
                    .into_iter()
                    .flat_map(|c| c.keys())
                    .filter(|name| component_allowed(name))
                    .filter_map(|name| Some((name.clone(), reg.version(name)?)))
                    .collect(),
                fields: inspect(map, id, reg, &mut budget)?,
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
        apply(map, ids, reply, reg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plugin_transform_is_scoped_and_transactional() -> io::Result<()> {
        let profile = crate::GameProfile::new()?;
        let apply =
            |map: &mut WorldMap, ids: &[u32], reply: Reply| apply(map, ids, reply, &profile);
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
        let other = map.place_3d(
            "anchor",
            None,
            SceneTransform {
                x: 5.,
                ..Default::default()
            },
        )?;
        let parent = || Change::Reparent {
            id,
            parent: Some(other),
        };
        assert!(apply(&mut map, &[id], reply(vec![parent()])).is_err());
        let clean = map.clone();
        assert!(
            apply(
                &mut map,
                &[id, other],
                reply(vec![
                    parent(),
                    Change::Reparent {
                        id: other,
                        parent: Some(id)
                    }
                ])
            )
            .is_err()
        );
        assert_eq!(map, clean);
        apply(&mut map, &[id, other], reply(vec![parent()]))?;
        assert_eq!(map.scene.parent_id(id), Some(other));
        assert_eq!(map.world_pose(id)?.origin().x, 2.);
        Ok(())
    }
}

#[test]
fn malformed_field_replies_roll_back_the_entire_operation() -> io::Result<()> {
    use xrack_ecs::Inspection;
    use xrack_game::combat::Attributes;
    let profile = crate::GameProfile::new()?;
    let mut draft = WorldMap::new([4; 2], [16; 2])?;
    let id = draft.place("spawn", [12, 12])?;
    draft.set_components(
        id,
        [(
            "Attributes".into(),
            Inspection::collect(&Attributes::default()).stored,
        )]
        .into(),
    )?;
    let original = draft.clone();
    let edit = |field: &str, expected: &str, value: &str| Change::SetField {
        id,
        component: "Attributes".into(),
        path: field.into(),
        expected: expected.into(),
        value: value.into(),
    };
    for change in [
        edit("mana", "100", "73"),
        edit("health", "10", "200"),
        edit("unknown", "0", "1"),
        edit("health", "100", "100001"),
    ] {
        let reply = Reply {
            version: VERSION,
            changes: vec![edit("mana", "100", "75"), change],
        };
        assert!(apply(&mut draft, &[id], reply, &profile).is_err());
        assert_eq!(draft, original);
    }
    let mut budget = MAX_BYTES;
    let view = inspect(&original, id, &profile, &mut budget)?;
    assert!(
        view.iter()
            .any(|f| f.path == "health" && f.value == "100" && f.max.as_deref() == Some("100000"))
    );
    Ok(())
}

#[test]
fn process_sdk_attaches_dependencies_and_rejects_partial_component_removal() -> io::Result<()> {
    use crate::plugin_api::{Change, Reply, Request, Selection, VERSION, serve_io};
    let reg = crate::GameProfile::new()?;
    let mut map = WorldMap::new([10, 10], [8, 8])?;
    let id = map.place("spawn", [16, 16])?;
    let input = Request {
        version: VERSION,
        selection: vec![Selection {
            id,
            label: "Hero".into(),
            kind: "spawn".into(),
            parent: None,
            position: [0.; 3],
            local: None,
            components: Default::default(),
            fields: vec![],
        }],
    };
    let mut bytes = Vec::new();
    serve_io(
        serde_json::to_vec(&input)?.as_slice(),
        &mut bytes,
        |selected| {
            Ok(vec![selected[0].attach(
                "RigidBody2D",
                [("mass".into(), "3".into())].into(),
            )?])
        },
    )?;
    apply(&mut map, &[id], serde_json::from_slice(&bytes)?, &reg)?;
    let components = map.scene.components(id).unwrap();
    assert!(components.contains_key("Collider2D"));
    assert_eq!(
        crate::play::read::<xrack_game::physics::RigidBody2D>(&map, id, "RigidBody2D")
            .unwrap()
            .mass,
        3.
    );
    let before = map.to_scene()?;
    let detach = |component: &str| Change::Detach {
        id,
        component: component.into(),
        version: reg.version(component).unwrap(),
    };
    let reply = |changes| Reply {
        version: VERSION,
        changes,
    };
    assert!(
        apply(
            &mut map,
            &[id],
            reply(vec![
                Change::Rename {
                    id,
                    label: "Partial".into()
                },
                detach("Collider2D")
            ]),
            &reg
        )
        .is_err()
    );
    assert_eq!(map.to_scene()?, before);
    assert!(
        apply(
            &mut map,
            &[id],
            reply(vec![Change::Attach {
                id,
                component: "XRack".into(),
                initial: Default::default()
            }]),
            &reg
        )
        .is_err()
    );
    assert_eq!(map.to_scene()?, before);
    apply(
        &mut map,
        &[id],
        reply(vec![detach("RigidBody2D"), detach("Collider2D")]),
        &reg,
    )?;
    assert!(
        !map.scene
            .components(id)
            .is_some_and(|d| d.contains_key("RigidBody2D"))
    );
    Ok(())
}
