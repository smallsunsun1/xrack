use super::*;
use art::{Joint, Point, Skin, Transform};
use panel::{BLUE, Diagram, MINT, PLUM, WARM};
use sprites::{BrushStroke, Project, Recipe};

pub(super) struct SkinDesk {
    work: pose::Work,
    project: Project,
    history: History<Recipe>,
    source: Option<PathBuf>,
    file: Option<PathBuf>,
    pub stage: Rc<RefCell<view::Stage>>,
    pub binding: String,
    _registration: effects::Binding,
    library: view::Mounted,
    layers: Vec<String>,
    pub active: usize,
    pub joint: usize,
    pub tool: usize,
    pub cursor: u64,
    drag: Option<motion::Drag>,
    contour: Vec<Point>,
    brush: f32,
    strength: f32,
    weight: f32,
    shape: String,
    pub guide: bool,
    animate: bool,
    locks: BTreeSet<u16>,
    placement: Transform,
    onion: bool,
    zoom: f32,
    pan: Point,
    frame: usize,
    lighting: bool,
    solo: bool,
}
fn chain([w, h]: [u32; 2]) -> Vec<Joint> {
    let w = w as f32;
    let h = h as f32;
    (0..4)
        .map(|i| {
            let x = if i == 0 { w * 0.08 } else { w * 0.225 };
            let y = if i == 0 { h * 0.5 } else { 0. };
            Joint {
                name: format!("joint-{}", i + 1),
                parent: if i == 0 { None } else { Some(i - 1) },
                rest: Transform::trs([x, y], 0., [1.; 2]),
                tip: [w * 0.225, 0.],
            }
        })
        .collect()
}
fn names(project: &Project) -> Vec<String> {
    project
        .source
        .layers
        .iter()
        .enumerate()
        .filter(|(i, v)| {
            !v.group
                && project
                    .source
                    .frames
                    .iter()
                    .any(|f| f.cels.iter().any(|c| c.layer == *i))
        })
        .map(|(_, v)| v.key.clone())
        .collect()
}
fn place(size: [u32; 2]) -> Transform {
    let [w, h] = size.map(|x| x as f32);
    let zoom = (596. / w).min(201. / h);
    Transform::trs(
        [400. - w * zoom * 0.5, 154. - h * zoom * 0.5],
        0.,
        [zoom; 2],
    )
}
fn sample(project: &Project, key: &str) -> Result<usize> {
    project
        .source
        .frames
        .iter()
        .position(|frame| {
            frame
                .cels
                .iter()
                .any(|c| project.source.layers[c.layer].key == key)
        })
        .ok_or_else(|| format!("Layer '{key}' has no pixels"))
}
fn mounted(project: &Project) -> Result<(view::Artwork, view::Mounted)> {
    let bundle = project.build()?;
    let mut art = view::Artwork::new([800., 308.]);
    art.lighting.ambient = [0.84, 0.9, 1.];
    let mounted = art.mount(bundle.book, bundle.atlas)?;
    Ok((art, mounted))
}

impl SkinDesk {
    pub fn warnings(&self) -> &[String] {
        &self.project.source.warnings
    }

    pub fn load(path: Option<&Path>) -> Result<Self> {
        let (mut project, source, file) = if let Some(path) = path {
            if path.extension().is_some_and(|v| v == "xrsprite") {
                let (project, image) = Project::open_document(path)?;
                (project, Some(image), Some(path.to_owned()))
            } else {
                (
                    Project::open(path, Recipe::default())?,
                    Some(path.to_owned()),
                    None,
                )
            }
        } else {
            (
                Project::import(&demos::koi()?, Recipe::default())?,
                None,
                None,
            )
        };
        let layers = names(&project);
        let key = layers.first().ok_or("Import contains no sprite pixels")?;
        let index = sample(&project, key)?;
        if source.is_none() {
            let size = project.cel(index, key)?.size;
            project.bind(index, key, Some([24, 10]), chain(size), 3.)?;
            let edits = project.edit(index, key)?;
            motion::swim(edits.skin.as_mut().ok_or("Missing sample rig")?);
            edits.sockets.insert(
                "fin".into(),
                art::Attachment {
                    at: [151., 38.],
                    rotation: 0.,
                },
            );
            for layer in &layers[1..] {
                project.edit(0, layer)?.sockets.insert(
                    "tie".into(),
                    art::Attachment {
                        at: [14., 10.],
                        rotation: 0.,
                    },
                );
            }
            project.wardrobe(
                key,
                "joint-3",
                "fin",
                &[
                    ("Pearl".into(), layers[1].clone()),
                    ("Ribbon".into(), layers[2].clone()),
                ],
                Some("tie".into()),
                100,
            )?;
        }
        let history = History::new(project.recipe.clone())?;
        let placement = place(project.source.size);
        let (art, library) = mounted(&project)?;
        let (stage, binding, registration) = session::stage(art)?;
        Ok(Self {
            source,
            work: Default::default(),
            file,
            project,
            history,
            stage,
            binding,
            _registration: registration,
            library,
            layers,
            placement,
            onion: false,
            zoom: 1.,
            pan: [0.; 2],
            active: 0,
            joint: 0,
            tool: 0,
            cursor: 0,
            drag: None,
            contour: vec![],
            brush: 44.,
            strength: 0.28,
            weight: 1.,
            shape: "wave".into(),
            guide: true,
            animate: true,
            locks: BTreeSet::new(),
            frame: 0,
            lighting: false,
            solo: false,
        })
    }
    pub fn name(&self) -> String {
        self.file
            .clone()
            .or_else(|| self.source.as_ref().map(|p| p.with_extension("xrsprite")))
            .map_or_else(|| "koi.xrsprite".into(), |p| name(&p))
    }
    pub fn layers(&self) -> usize {
        self.layers.len()
    }
    pub fn dirty(&self) -> bool {
        !self.contour.is_empty() || self.history.dirty()
    }
    fn require_closed_outline(&self) -> Result<()> {
        if self.contour.is_empty() {
            Ok(())
        } else {
            Err("Finish the shadow outline or undo its points first".into())
        }
    }
    fn key(&self) -> &str {
        &self.layers[self.active]
    }
    pub(super) fn selected(&self) -> Option<&Skin> {
        self.project
            .recipe
            .layers
            .get(self.key())
            .and_then(|o| o.skin.as_ref())
    }
    fn install(&mut self, mut art: view::Artwork, library: view::Mounted) {
        self.work.reset();
        let mut stage = self.stage.borrow_mut();
        // A new rig invalidates a fixed light bake, but does not change the
        // user's choice to preview dynamic indirect lighting.
        art.indirect = stage.art.indirect;
        stage.art = art;
        self.library = library;
    }
    fn commit(&mut self) -> Result<()> {
        let before = self.history.get().clone();
        let result = (|| {
            let (art, library) = mounted(&self.project)?;
            self.history.edit(|r| {
                *r = self.project.recipe.clone();
                Ok(())
            })?;
            self.install(art, library);
            Ok(())
        })();
        if result.is_err() {
            self.project.recipe = before;
        }
        result
    }
    pub fn history(&mut self, back: bool) -> Result<()> {
        if back && self.contour.pop().is_some() {
            return Ok(());
        }
        self.require_closed_outline()?;
        if if back {
            self.history.undo()?
        } else {
            self.history.redo()?
        } {
            self.project.recipe = self.history.get().clone();
            let (art, library) = mounted(&self.project)?;
            self.install(art, library);
            self.joint = 0;
            self.locks.clear();
        }
        Ok(())
    }
    pub fn reimport(&mut self) -> Result<Metric> {
        self.require_closed_outline()?;
        let data = if let Some(file) = self.source.as_ref() {
            atelier::read(file, 256 << 20)?
        } else {
            demos::koi()?
        };
        let mut next = self.project.clone();
        let changes = next.reimport(&data)?;
        let layers = names(&next);
        if layers.is_empty() {
            return Err("Reimport has no raster layers".into());
        }
        let (art, library) = mounted(&next)?;
        self.active = layers.iter().position(|k| k == self.key()).unwrap_or(0);
        self.placement = place(next.source.size);
        self.layers = layers;
        self.project = next;
        self.install(art, library);
        self.joint = 0;
        self.locks.clear();
        Ok(metric(
            "reload",
            changes.retained,
            changes.resized.len(),
            changes.removed.len(),
        ))
    }
    pub fn select(&mut self, index: usize) -> Result<()> {
        if index >= self.layers.len() {
            return Err("Layer not found".into());
        }
        self.require_closed_outline()?;
        self.active = index;
        self.drag = None;
        self.work = Default::default();
        if self.tool >= 11 && self.selected().is_none() {
            self.tool = 0;
        }
        self.joint = 0;
        self.locks.clear();
        Ok(())
    }
    pub fn save(&mut self, target: &Path) -> Result<()> {
        self.require_closed_outline()?;
        required(target, "xrsprite")?;
        let dir = folder(target);
        let source = if let Some(src) = self.source.as_deref() {
            if folder(src).canonicalize().ok() == dir.canonicalize().ok() && dir.exists() {
                name(src)
            } else {
                let extension = src
                    .extension()
                    .and_then(|v| v.to_str())
                    .ok_or("Source needs an extension")?;
                atelier::blob(dir, extension, &atelier::read(src, 256 << 20)?)?
            }
        } else {
            atelier::blob(dir, "aseprite", &demos::koi()?)?
        };
        self.project.save_document(target, &source)?;
        self.source = Some(dir.join(source));
        self.file = Some(target.to_owned());
        self.history.mark_saved()
    }
    pub fn export(&self, target: &Path) -> Result<()> {
        self.require_closed_outline()?;
        required(target, "xratlas")?;
        self.project.build()?.write(target)?;
        Ok(())
    }
    fn view_transform(&self) -> Transform {
        let zoom = self.zoom * if self.posing() { 0.76 } else { 1. };
        self.placement.then(Transform::trs(
            [
                400. * (1. - zoom) + self.pan[0],
                154. * (1. - zoom) + self.pan[1],
            ],
            0.,
            [zoom; 2],
        ))
    }
    pub fn posing(&self) -> bool {
        matches!(self.tool, 11 | 21) && self.selected().is_some()
    }
    pub fn period(&self) -> u64 {
        self.selected()
            .and_then(|r| r.motion.current())
            .map_or(60, motion::ticks)
    }
    pub fn motion(&mut self, id: usize) -> Result<()> {
        self.drag = None;
        if id == 5 {
            self.onion = !self.onion;
            return Ok(());
        }
        if id == 0 {
            if self.selected().is_none() {
                return Err("Bind this layer before animating it".into());
            }
            self.tool = if self.posing() { 0 } else { 11 };
            self.animate = true;
            return Ok(());
        }
        let op = match id {
            1 => "motion-key",
            2 => "motion-drop",
            3 => "motion-new",
            4 => "motion-delete",
            _ => return Err("Unknown motion command".into()),
        };
        self.edit_motion(op, "")
    }
    fn edit_motion(&mut self, op: &str, text: &str) -> Result<()> {
        let key = self.key().to_owned();
        let skin = self
            .project
            .recipe
            .layers
            .get_mut(&key)
            .and_then(|layer| layer.skin.as_mut())
            .ok_or("Select a rigged layer")?;
        motion::modify(skin, self.joint, &self.shape, self.cursor, op, text)?;
        self.commit()?;
        self.tool = 11;
        self.animate = true;
        Ok(())
    }
    fn rotate(&mut self, phase: &str, p: Point) -> Result<()> {
        if phase == "begin" {
            self.drag = None;
            let id = self.library.part_id(1, self.key()).ok_or("Missing layer")?;
            self.drag = Some(motion::Drag::begin(
                &self.stage.borrow().art,
                id,
                self.joint,
                p,
                self.cursor,
            )?);
        } else if phase == "cancel" {
            self.drag = None;
        } else if let Some(drag) = &mut self.drag {
            drag.update(p);
            if phase == "end" {
                let value = drag.degrees();
                self.drag = None;
                self.edit_motion("motion-angle", &value)?;
            }
        }
        Ok(())
    }

    pub fn select_card(&mut self, id: usize) -> Result<()> {
        let rig = self.selected().ok_or("Choose a rigged layer")?;
        if self.tool == 20 {
            if id >= rig.motion.graph.states.len() {
                return Err("Unknown state".into());
            }
            self.work.state = id;
            self.work.point = 0;
            self.work.moving = None;
        } else {
            if id >= rig.joints.len() {
                return Err("Unknown joint".into());
            }
            self.joint = id;
        }
        self.work.reset();
        Ok(())
    }
    pub(super) fn rig_edit(&mut self, edit: impl FnOnce(&mut Skin) -> Result<()>) -> Result<()> {
        let name = self.key().to_owned();
        let mut rig = self.selected().ok_or("Bind a skeleton first")?.clone();
        edit(&mut rig)?;
        rig.validate()?;
        let n = rig.joints.len();
        self.project
            .recipe
            .layers
            .get_mut(&name)
            .ok_or("No source layer")?
            .skin = Some(rig);
        self.commit()?;
        self.joint = self.joint.min(n - 1);
        Ok(())
    }
    fn rig_command(&mut self, id: usize) -> Result<()> {
        let j = self.joint;
        let name = self.key().to_owned();
        self.work.reset();
        match id {
            11 => self.motion(0)?,
            12..=15 | 18 => {
                if id != 13 && self.selected().is_none() {
                    return Err("Bind this sprite or draw a root first".into());
                }
                self.tool = id;
                self.guide = true;
                if id == 18 {
                    self.animate = true;
                } else if id < 14 {
                    self.animate = false;
                }
            }
            16 => {
                let axis =
                    self.project.cel(sample(&self.project, &name)?, &name)?.size[0] as f32 * 0.5;
                let mut next = 0;
                self.rig_edit(|rig| {
                    next = rig.mirror_branch(j as u16, axis, ".R")?;
                    Ok(())
                })?;
                self.joint = next as usize;
            }
            17 => {
                self.rig_edit(|rig| rig.remove_bone(j as u16))?;
                self.locks.clear();
            }
            19 => {
                self.rig_edit(|rig| {
                    pose::toggle_spring(rig, j);
                    Ok(())
                })?;
                self.animate = true;
                self.tool = 19;
            }
            20 => {
                self.rig_edit(pose::create_graph)?;
                self.tool = 20;
                self.work.state = 0;
                self.animate = true;
            }
            21 => {
                if self.selected().and_then(|r| r.motion.current()).is_none() {
                    self.edit_motion("motion-new", "")?;
                }
                self.tool = 21;
                self.animate = true;
            }
            _ => return Err("Unknown rig command".into()),
        }
        Ok(())
    }
    fn bone_stroke(&mut self, phase: &str, p: Point) -> Result<()> {
        let name = self.key().to_owned();
        let frame = sample(&self.project, &name)?;
        let cel = self.project.cel(frame, &name)?;
        let at = cel.at.map(|x| x as f32);
        let inverse = self
            .view_transform()
            .inverse()
            .ok_or("Invalid pose scale")?;
        let local = difference(inverse.map(p), at);
        if phase == "begin" {
            self.work.start = Some(local);
            self.work.end = Some(local);
        }
        if self.work.start.is_none() {
            return Ok(());
        }
        self.work.end = Some(local);
        if phase != "end" {
            return Ok(());
        }
        let start = self.work.start.take().ok_or("Missing root point")?;
        self.work.end = None;
        let j = self.joint;
        if self.tool == 18 {
            return self.rig_edit(|s| pose::goal(s, j, local));
        }
        let parent = (self.tool == 12).then_some(j as u16);
        if self.selected().is_none() {
            let tip = difference(local, start);
            if tip[0].hypot(tip[1]) < 0.1 {
                return Err("Draw a longer bone".into());
            }
            self.project.bind(
                frame,
                &name,
                Some([24, 10]),
                vec![Joint {
                    name: "root".into(),
                    parent: None,
                    rest: Transform::trs(start, 0., [1.; 2]),
                    tip,
                }],
                3.,
            )?;
            self.commit()?;
            self.joint = 0;
        } else {
            let mut added = 0;
            self.rig_edit(|s| {
                let name = (1..=1024)
                    .map(|n| format!("bone-{n}"))
                    .find(|n| s.joints.iter().all(|j| &j.name != n))
                    .ok_or("Joint limit reached")?;
                added = s.append_bone(name, parent, start, local)?;
                s.refine(
                    local,
                    (local[0] - start[0]).hypot(local[1] - start[1]).max(1.) * 1.4,
                    1.,
                    &Default::default(),
                    true,
                )?;
                Ok(())
            })?;
            self.joint = added as usize;
        }
        self.tool = 12;
        Ok(())
    }

    pub fn tool(&mut self, id: usize) -> Result<()> {
        if !(23..=25).contains(&id) {
            self.require_closed_outline()?;
        }
        match id {
            0..=3 => self.tool = id,
            4 | 5 => {
                let key = self.key().to_owned();
                let frame = sample(&self.project, &key)?;
                let size = self.project.cel(frame, &key)?.size;
                let bones = self
                    .selected()
                    .map_or_else(|| chain(size), |s| s.joints.clone());
                self.project
                    .bind(frame, &key, (id == 4).then_some([24, 10]), bones, 3.)?;
                self.tool = 0;
                self.commit()?;
            }
            6 => {
                if self.posing() {
                    self.tool = 0;
                }
                self.animate = !self.animate;
            }
            7 => self.solo = !self.solo,
            8 => {
                if !self.locks.remove(&(self.joint as u16)) {
                    self.locks.insert(self.joint as u16);
                }
            }
            9 => self.cycle_outfit()?,
            10 => self.attach()?,
            11..=21 => self.rig_command(id)?,
            22 => {
                self.tool = 22;
                self.lighting = true;
            }
            23 => {
                self.tool = 23;
                self.guide = true;
                self.animate = false;
                self.lighting = true;
            }
            24 => {
                let path = art::Contour {
                    vertices: self.contour.clone(),
                };
                path.validate()?;
                self.material("mat-outline", &pose::json(&vec![path]))?;
                self.contour.clear();
                self.tool = 22;
            }
            25 => {
                self.contour.clear();
                self.material("mat-outline", "[]")?;
                self.tool = 22;
            }
            _ => return Err("Unknown sprite tool".into()),
        }
        Ok(())
    }
    fn attach(&mut self) -> Result<()> {
        let key = self.key().to_owned();
        let bone = self
            .selected()
            .and_then(|s| s.joints.get(self.joint))
            .ok_or("Select a bound layer and joint")?
            .name
            .clone();
        let variants: Vec<_> = self
            .project
            .source
            .layers
            .iter()
            .filter(|l| {
                !l.group
                    && l.key != key
                    && self
                        .project
                        .recipe
                        .layers
                        .get(&l.key)
                        .is_none_or(|o| o.skin.is_none())
                    && self.layers.contains(&l.key)
            })
            .map(|l| (l.name.clone(), l.key.clone()))
            .collect();
        self.project
            .wardrobe(&key, &bone, "accessory", &variants, None, 100)?;
        self.commit()
    }
    fn cycle_outfit(&mut self) -> Result<()> {
        let key = self.key().to_owned();
        let book = self
            .project
            .recipe
            .wardrobes
            .get_mut(&key)
            .ok_or("Select a body with a wardrobe")?;
        let names = book.looks.keys().cloned().collect::<Vec<_>>();
        if names.is_empty() {
            return Err("Create an outfit first".into());
        }
        let at = names
            .iter()
            .position(|k| Some(k) == book.active.as_ref())
            .map_or(0, |i| (i + 1) % names.len());
        book.active = Some(names[at].clone());
        self.commit()
    }
    pub fn lights(&mut self) {
        self.lighting = !self.lighting;
        self.stage.borrow_mut().art.baked = None;
    }
    pub fn reset_brush(&mut self) {
        self.zoom = 1.;
        self.pan = [0.; 2];
        self.brush = 44.;
        self.strength = 0.28;
        self.weight = 1.;
        self.locks.clear();
    }
    fn brush_space(&self, key: &str, p: Point) -> Result<Option<Transform>> {
        let Some(frame) = self.library.book.exposures.get(self.frame) else {
            return Ok(None);
        };
        let Some(part) = frame.parts.iter().find(|p| p.layer == key) else {
            return Ok(None);
        };
        let id = self
            .library
            .part_id(1, key)
            .ok_or("Missing layer identity")?;
        let stage = self.stage.borrow();
        let Some(node) = stage.art.draws.iter().find(|n| n.id == id) else {
            return Ok(None);
        };
        let Some(b) = stage.art.skins.get(&id) else {
            return Ok(None);
        };
        let posed = b.rig.deform(&b.pose, &b.shapes)?;
        let pivot = self.library.book.sprites[&part.sprite].pivot;
        Ok(b.rig
            .mesh
            .bind_transform(&posed.positions, node.transform, p)?
            .map(|inverse| inverse.then(Transform::trs(pivot, 0., [1.; 2]))))
    }
    pub fn stroke(&mut self, phase: &str, p: Point, d: Point) -> Result<()> {
        if self.tool == 23 {
            if phase == "begin" {
                let cel = self.project.cel(self.frame, self.key())?;
                let local = self
                    .view_transform()
                    .inverse()
                    .ok_or("Invalid outline transform")?
                    .map(p);
                let point =
                    std::array::from_fn(|i| (local[i] - cel.at[i] as f32) / cel.size[i] as f32);
                if self.contour.len() >= 2048 || !point.iter().all(|v| (0.0..=1.).contains(v)) {
                    return Err("Place the outline inside this sprite".into());
                }
                self.contour.push(point);
            } else if phase == "cancel" {
                self.contour.clear();
            }
            return Ok(());
        }
        if phase == "cancel" {
            self.project.recipe = self.history.get().clone();
            self.work.reset();
            self.drag = None;
            return Ok(());
        }
        if matches!(self.tool, 12 | 13 | 18) {
            return self.bone_stroke(phase, p);
        }
        if self.posing() {
            return self.rotate(phase, p);
        }
        if phase == "end" {
            return self.commit();
        }
        let key = self.key().to_owned();
        let i = self.frame;
        let at = self.project.cel(i, &key)?.at.map(|v| v as f32);
        let bind = self.brush_space(&key, p)?.unwrap_or_else(|| {
            Transform::trs(at, 0., [1.; 2])
                .then(self.view_transform())
                .inverse()
                .unwrap_or_default()
        });
        let center = bind.map(p);
        let radius = self.brush * (bind.x[0] * bind.y[1] - bind.x[1] * bind.y[0]).abs().sqrt();
        match self.tool {
            0 | 1 => {
                self.project.paint(
                    i,
                    &key,
                    &BrushStroke::Weight {
                        joint: self.joint as u16,
                        center,
                        radius,
                        amount: if self.tool == 0 {
                            self.strength
                        } else {
                            -self.strength
                        },
                        locked: self.locks.clone(),
                    },
                )?;
            }
            2 => {
                if phase != "begin" {
                    self.project.paint(
                        i,
                        &key,
                        &BrushStroke::Shape {
                            name: self.shape.clone(),
                            center,
                            radius,
                            offset: bind.vector(d),
                        },
                    )?;
                }
            }
            3 => {
                self.project.edit(i, &key)?.pivot = Some(center);
            }
            14 | 15 => {
                self.project
                    .edit(i, &key)?
                    .skin
                    .as_mut()
                    .ok_or("Missing skin")?
                    .refine(center, radius, self.strength, &self.locks, self.tool == 15)?;
            }
            _ => return Err("Select a paint tool".into()),
        }
        Ok(())
    }

    fn actor_at(
        &self,
        library: &view::Mounted,
        work: &mut pose::Work,
        tick: u64,
    ) -> Result<(u32, Option<u64>, view::Actor)> {
        let ms = tick * 1000 / 60;
        let mut actor = view::Actor::new(1, self.view_transform());
        let (index, frame) = library
            .book
            .sample("default", ms)
            .ok_or("Empty sprite animation")?;

        let mut active = None;
        for part in &frame.parts {
            if part.layer == self.key() {
                active = library.part_id(1, &part.layer);
            }
            let mut style = view::Appearance {
                hidden: self.solo && part.layer != self.key(),
                opacity: (self.solo && part.layer == self.key()).then_some(1.),
                ..Default::default()
            };
            if let Some(rig) = library.rigs.get(&part.sprite) {
                style.motion.enabled = self.animate;
                if part.layer == self.key()
                    && self.tool == 20
                    && !rig.motion.graph.states.is_empty()
                {
                    style.motion = work.controller(rig, tick)?;
                }
                if part.layer == self.key()
                    && self.tool == 18
                    && let Some(goal) = work.end
                    && let Some(c) = rig
                        .motion
                        .constraints
                        .iter()
                        .find(|c| c.end as usize == self.joint)
                {
                    let pivot = library.book.sprites[&part.sprite].pivot;
                    style.targets.insert(
                        c.name.clone(),
                        art::Target {
                            point: difference(goal, pivot),
                            influence: None,
                        },
                    );
                }
                if part.layer == self.key()
                    && let Some(drag) = &self.drag
                    && let Some(joint) = rig.joints.get(self.joint)
                {
                    style.joints.insert(
                        joint.name.clone(),
                        Transform::trs([0.; 2], drag.delta, [1.; 2]),
                    );
                }
                let driven = self.animate
                    && rig
                        .motion
                        .current()
                        .is_some_and(|c| c.morphs.contains_key(&self.shape));
                if !driven && rig.shapes.iter().any(|s| s.name == self.shape) {
                    style.shapes.insert(self.shape.clone(), self.weight);
                }
                if part.layer == self.key() {
                    work.constrain(
                        &mut style,
                        rig,
                        tick,
                        self.tool == 20 && !rig.motion.graph.states.is_empty(),
                    )?;
                }
            }
            actor.layers.insert(part.layer.clone(), style);
        }

        Ok((index, active, actor))
    }
    fn light(&self, art: &mut view::Artwork, tick: u64) {
        let time = tick as f32 / 60.;
        art.lighting.lights.clear();
        if self.lighting {
            art.lighting.ambient = [0.28, 0.34, 0.47];
            art.lighting.lights = vec![
                art::Lamp::point([280. + 90. * time.sin(), 96.], 265., [1.6, 1.14, 0.67]),
                art::Lamp::point([572., 202.], 290., [0.45, 0.94, 1.8]),
            ];
        } else {
            art.lighting.ambient = [1.; 3];
        }
    }
    pub(super) fn preview(&self, recipe: Recipe, tick: u64) -> Result<(String, effects::Binding)> {
        self.require_closed_outline()?;
        let mut copy = self.project.clone();
        copy.recipe = recipe;
        let (mut art, library) = mounted(&copy)?;
        let mut work = pose::Work::default();
        work.replay.replace(self.recording().clone())?;
        work.end = self.work.end;
        let (_, _, actor) = self.actor_at(&library, &mut work, tick)?;
        library.play(&mut art, &actor, "default", tick * 1000 / 60)?;
        self.light(&mut art, tick);
        let (_, name, binding) = session::stage(art)?;
        Ok((name, binding))
    }
    pub fn pose(&mut self, tick: u64, ui: &mut AtelierDesk) -> Result<f32> {
        let ms = tick * 1000 / 60;
        let mut work = std::mem::take(&mut self.work);
        let result = self.actor_at(&self.library, &mut work, tick);
        self.work = work;
        let (index, active, actor) = result?;
        self.frame = index as usize;
        let mut stage = self.stage.borrow_mut();
        let art = &mut stage.art;
        art.clear_draws();
        self.library.play(art, &actor, "default", ms)?;
        if self.onion && self.posing() {
            motion::neighbors(
                art,
                &self.library,
                &actor,
                self.selected().and_then(|s| s.motion.current()),
                self.joint as u16,
                ms,
            )?;
        }
        self.light(art, tick);
        let mut paths = String::new();
        let mut dots = vec![];
        let mut excursion = 0f32;
        if self.tool < 22
            && let Some(active) = active
            && let Some(r) = art.skins.get(&active)
            && let Some(body) = art.draws.iter().find(|d| d.id == active)
        {
            let positions = r.rig.deform(&r.pose, &r.shapes)?.positions;
            let points: Vec<_> = positions.iter().map(|p| body.transform.map(*p)).collect();
            for (&pos, &rest) in positions.iter().zip(&r.rig.mesh.points) {
                let [x, y] = body.transform.vector(difference(pos, rest));
                excursion = excursion.max(x.hypot(y));
            }
            if !self.posing() && self.tool != 20 {
                for &[a, b, c] in r.rig.mesh.indices.as_chunks::<3>().0.iter().take(5000) {
                    let [a, b, c] = [a, b, c].map(|id| points[id as usize]);
                    line(&mut paths, a, b);
                    line(&mut paths, b, c);
                    line(&mut paths, c, a);
                }
                for (p, weights) in points.iter().zip(&r.rig.weights).take(3500) {
                    let t = weights.influence(self.joint as u16);
                    if t < 0.035 {
                        continue;
                    }
                    dots.push(StrokeDot {
                        x: p[0].into(),
                        y: p[1].into(),
                        radius: 1.7 + f64::from(t) * 2.1,
                        tone: Color(u32::from_be_bytes([255, (95. + 134. * t) as u8, 92, 222])),
                    });
                }
            }
            for (i, (bone, matrix)) in r.rig.joints.iter().zip(&r.pose.world).enumerate() {
                let origin = body.transform.map(matrix.offset);
                let end = body.transform.map(matrix.map(bone.tip));
                line(&mut paths, origin, end);
                dots.push(StrokeDot {
                    x: origin[0].into(),
                    y: origin[1].into(),
                    radius: if i == self.joint { 7. } else { 5. },
                    tone: Color(if i == self.joint { WARM } else { MINT }),
                });
            }
            for c in &r.rig.motion.constraints {
                let target = body.transform.map(c.target);
                if let Some(m) = r.pose.world.get(c.end as usize) {
                    line(
                        &mut paths,
                        body.transform.map(m.map(r.rig.joints[c.end as usize].tip)),
                        target,
                    );
                }
                dots.push(StrokeDot {
                    x: target[0].into(),
                    y: target[1].into(),
                    radius: 6.,
                    tone: Color(PLUM),
                });
            }
            ui.set_usage(metric("joints", r.rig.joints.len(), points.len(), ""));
            ui.set_made(metric(
                "skin",
                r.rig.shapes.len(),
                r.rig.mesh.indices.len() / 3,
                "",
            ));
        } else {
            ui.set_usage(metric(
                "layers",
                self.layers.len(),
                self.library.book.sprites.len(),
                "",
            ));
            ui.set_made(note("bind"));
        }
        ui.set_rate_info(metric(
            "frame",
            index + 1,
            self.project.source.frames.len(),
            "",
        ));
        if let (Some(a), Some(b)) = (self.work.start, self.work.end) {
            let cel = self
                .project
                .cel(sample(&self.project, self.key())?, self.key())?;
            let tr =
                Transform::trs(cel.at.map(|v| v as f32), 0., [1.; 2]).then(self.view_transform());
            line(&mut paths, tr.map(a), tr.map(b));
        }
        ui.set_legend(match self.tool {
            20 if !self.work.active.is_empty() => metric(
                "state-time",
                &self.work.active,
                self.work.elapsed,
                if self.work.last_cue.is_empty() {
                    "—"
                } else {
                    &self.work.last_cue
                },
            ),
            23 => metric("contour-points", self.contour.len(), "", ""),
            22 => {
                if let Some(draw) = active.and_then(|id| art.draws.iter().find(|d| d.id == id)) {
                    let m = draw.material;
                    metric("shadow-mode", format!("{:?}", m.shadow), m.lights, m.cast)
                } else {
                    note("bind")
                }
            }
            _ => metric(
                "brush",
                self.brush.round(),
                (self.strength * 100.).round(),
                &self.shape,
            ),
        });
        if self.guide && self.tool == 22 {
            for edge in &art.lighting_for_pose()?.edges {
                line(&mut paths, edge.a, edge.b);
            }
        }
        if self.tool == 23 {
            let cel = self.project.cel(self.frame, self.key())?;
            let to_world = |p: Point| {
                self.view_transform().map(std::array::from_fn(|i| {
                    cel.at[i] as f32 + cel.size[i] as f32 * p[i]
                }))
            };
            for p in self.contour.windows(2) {
                line(&mut paths, to_world(p[0]), to_world(p[1]));
            }
            for p in &self.contour {
                let [x, y] = to_world(*p);
                dots.push(StrokeDot {
                    x: x.into(),
                    y: y.into(),
                    radius: 4.,
                    tone: Color(panel::WARM),
                });
            }
        }
        ui.set_mesh_path(paths);
        ui.set_dots(dots);
        Ok((excursion / 154.).min(1.))
    }
    pub fn properties(&self, debug: bool) -> Vec<FormValue> {
        let mut rows = vec![
            field("radius", "Brush radius  /  px", self.brush),
            field("strength", "Strength", self.strength),
            field("name", "Morph target", &self.shape),
            field("weight", "Morph weight", self.weight),
        ];
        for warning in self.warnings() {
            rows.push(field("", "Import", warning));
        }
        if let Some(rig) = self.selected()
            && let Some(bone) = rig.joints.get(self.joint)
        {
            rows.push(field("joint-name", "Joint", &bone.name));
            rows.push(field(
                "joint-rest",
                "Rest offset",
                fields::point(bone.rest.offset),
            ));
            rows.push(field("tip", "Tip", fields::point(bone.tip)));
            rows.push(field(
                "parent",
                "Parent index or null",
                serde_json::to_string(&bone.parent).unwrap_or_default(),
            ));
            if debug {
                rows.push(field(
                    "",
                    "Weights on selected bone",
                    rig.weights
                        .iter()
                        .filter(|w| w.influence(self.joint as u16) > 0.)
                        .count(),
                ));
                for shape in &rig.shapes {
                    rows.push(field(
                        "",
                        format!("Morph · {}", shape.name),
                        shape.delta.iter().filter(|p| **p != [0.; 2]).count(),
                    ));
                }
            }
        }
        if let Some(w) = self.project.recipe.wardrobes.get(self.key()) {
            rows.insert(
                0,
                field("outfit", "Outfit", w.active.as_deref().unwrap_or("")),
            );
            rows.push(field(
                "wardrobe",
                "Named slots and outfits",
                serde_json::to_string(w).unwrap_or_default(),
            ));
        }
        if let Some(layer) = self.project.recipe.layers.get(self.key()) {
            rows.push(field(
                "pivot",
                "Pivot or null",
                serde_json::to_string(&layer.pivot).unwrap_or_default(),
            ));
            rows.push(field(
                "sockets",
                "Socket map",
                serde_json::to_string(&layer.sockets).unwrap_or_default(),
            ));
        }
        rows.push(field(
            "collision",
            "Automatic alpha outline",
            self.project.recipe.automatic_collision,
        ));
        rows.push(field(
            "atlas",
            "Page edge  /  px",
            self.project.recipe.settings.side,
        ));
        rows
    }

    fn material_rows(&self) -> Vec<FormValue> {
        let layer = self.project.recipe.layers.get(self.key());
        let file = layer
            .and_then(|v| v.material_file.as_deref())
            .unwrap_or_default();
        let paint = layer
            .and_then(|v| v.surface(&self.project.base).ok().flatten())
            .unwrap_or_default();
        let m = paint.settings;
        vec![
            field("mat-asset", "Shared material", file),
            field("mat-smooth", "Smooth sampling", m.smooth),
            field("mat-source", "Caster source", format!("{:?}", m.shadow)),
            field(
                "mat-outline",
                "Normalized shadow polygons",
                pose::json(&paint.silhouette),
            ),
            field("mat-dissolve", "Dissolve", m.dissolve),
            field("mat-rim", "Dissolve edge", m.rim),
            field("mat-blend", "Blend", format!("{:?}", m.blend)),
            field(
                "mat-water",
                "Reflection and transmission",
                pose::json(&m.water),
            ),
            field("mat-normal", "Normal", paint.normal.unwrap_or_default()),
            field("mat-orm", "Surface", paint.packed.unwrap_or_default()),
            field(
                "mat-emission",
                "Emission",
                paint.emission.unwrap_or_default(),
            ),
            field("mat-opacity", "Cutout", paint.opacity.unwrap_or_default()),
            field("mat-tint", "Tint", pose::json(&m.tint)),
            field("mat-radiance", "Emission color", pose::json(&m.emission)),
            field("mat-roughness", "Roughness", m.roughness),
            field("mat-metal", "Metalness", m.metalness),
            field("mat-depth", "Parallax", pose::json(&m.relief)),
            field("mat-receive", "Light mask", m.lights),
            field("mat-cast", "Shadow mask", m.cast),
            field("mat-shadow", "Opacity", m.shadow_opacity),
            field("mat-cutoff", "Cutoff", m.cutoff),
        ]
    }
    fn material(&mut self, key: &str, value: &str) -> Result<()> {
        let layer = self.key().to_owned();
        let frame = sample(&self.project, &layer)?;
        let base = self.project.base.clone();
        let mut edit = self
            .project
            .recipe
            .layers
            .get(&layer)
            .cloned()
            .unwrap_or_default()
            .resized(self.project.cel(frame, &layer)?.size)?;
        let reference = (!value.trim().is_empty()).then(|| value.trim().to_owned());
        if key == "mat-asset" {
            edit.material_file = reference;
            edit.material = None;
        } else {
            let mut spec = edit.surface(&base)?.unwrap_or_default();
            let m = &mut spec.settings;
            match key {
                "mat-smooth" => m.smooth = value.parse().map_err(err)?,
                "mat-source" => {
                    m.shadow = match value.to_ascii_lowercase().as_str() {
                        "alpha" => art::ShadowSource::Alpha,
                        "outline" => art::ShadowSource::Outline,
                        "mesh" => art::ShadowSource::Mesh,
                        _ => return Err("Choose Mesh, Alpha or Outline".into()),
                    }
                }
                "mat-outline" => {
                    spec.silhouette = serde_json::from_str(value).map_err(err)?;
                    if spec.silhouette.is_empty() {
                        m.shadow = art::ShadowSource::Mesh;
                    } else {
                        m.shadow = art::ShadowSource::Outline;
                        if m.cast == 0 {
                            m.cast = 1;
                        }
                    }
                }
                "mat-dissolve" => m.dissolve = fields::number(value, 0., 1.)?,
                "mat-rim" => m.rim = fields::number(value, 0., 1.)?,
                "mat-blend" => {
                    m.blend = serde_json::from_value(serde_json::Value::String(value.into()))
                        .map_err(err)?
                }
                "mat-water" => m.water = serde_json::from_str(value).map_err(err)?,
                "mat-normal" => spec.normal = reference,
                "mat-orm" => spec.packed = reference,
                "mat-emission" => spec.emission = reference,
                "mat-opacity" => spec.opacity = reference,
                "mat-roughness" => m.roughness = fields::number(value, 0., 1.)?,
                "mat-metal" => m.metalness = fields::number(value, 0., 1.)?,
                "mat-cutoff" => m.cutoff = fields::number(value, 0., 1.)?,
                "mat-shadow" => m.shadow_opacity = fields::number(value, 0., 1.)?,
                "mat-depth" => m.relief = serde_json::from_str(value).map_err(err)?,
                "mat-tint" => m.tint = serde_json::from_str(value).map_err(err)?,
                "mat-radiance" => m.emission = serde_json::from_str(value).map_err(err)?,
                "mat-receive" => m.lights = value.parse().map_err(err)?,
                "mat-cast" => m.cast = value.parse().map_err(err)?,
                _ => return Err("Unknown sprite material property".into()),
            }
            edit.material_file = None;
            edit.material = Some(spec);
        }
        self.project.recipe.layers.insert(layer, edit);
        self.commit()?;
        self.lighting = true;
        Ok(())
    }
    pub fn save_material(&self, file: &Path) -> Result<()> {
        self.require_closed_outline()?;
        required(file, "xrm2d")?;
        let spec = self
            .project
            .recipe
            .layers
            .get(self.key())
            .ok_or("Select a material layer")?
            .surface(&self.project.base)?
            .ok_or("Set material properties before export")?;
        spec.write(&self.project.base, file)
    }
    pub fn edit(&mut self, key: &str, value: &str) -> Result<()> {
        if key.starts_with("mat-") {
            self.material(key, value)?;
            if self.contour.is_empty() && matches!(key, "mat-source" | "mat-outline") {
                self.tool = 22;
            }
            return Ok(());
        }
        if key == "states-clip" {
            let (state, i) = (self.work.state, self.work.point);
            return self.rig_edit(|rig| {
                let point = rig
                    .motion
                    .graph
                    .states
                    .values_mut()
                    .nth(state)
                    .and_then(|s| s.points.get_mut(i))
                    .ok_or("Choose a blend point")?;
                point.clip = value.to_owned();
                Ok(())
            });
        }
        if key == "states-parameters" {
            self.work
                .record(self.cursor, serde_json::from_str(value).map_err(err)?)?;
            return Ok(());
        }
        if key == "chain-transfer" {
            let source = Project::open_document(Path::new(value))?.0;
            let rig = source
                .recipe
                .layers
                .values()
                .find_map(|v| v.skin.as_ref())
                .ok_or("Source has no skeleton")?;
            return self.rig_edit(|target| target.retarget(rig));
        }
        if ["states-", "chain-", "cue-"]
            .iter()
            .any(|p| key.starts_with(p))
        {
            let (j, state, tick) = (self.joint, self.work.state, self.cursor);
            self.rig_edit(|rig| pose::edit(rig, j, state, tick, key, value))?;
            if key.starts_with("cue-") {
                self.tool = 21;
            } else if key.starts_with("states-") {
                self.tool = 20;
            }
            return Ok(());
        }
        if key.starts_with("motion-") {
            return self.edit_motion(key, value);
        }
        match key {
            "outfit" | "wardrobe" => {
                let name = self.key().to_owned();
                let table = self
                    .project
                    .recipe
                    .wardrobes
                    .get_mut(&name)
                    .ok_or("Attach an outfit first")?;
                if key == "outfit" {
                    table.active = (!value.is_empty()).then(|| value.to_owned());
                } else {
                    *table = serde_json::from_str(value).map_err(err)?;
                }
                self.commit()?;
            }
            "onion" => self.onion = value.parse().map_err(err)?,
            "view-scale" => self.zoom = fields::number(value, 0.05, 32.)?,
            "view-pan" => {
                let offset: Point = serde_json::from_str(value).map_err(err)?;
                if !offset.iter().all(|x| x.is_finite() && x.abs() < 1e6) {
                    return Err("Invalid preview offset".into());
                }
                self.pan = offset;
            }
            "radius" => self.brush = fields::number(value, 1., 300.)?,
            "strength" => self.strength = fields::number(value, 0., 1.)?,
            "name" => {
                if value.is_empty() || value.len() > 80 {
                    return Err("Enter a short shape name".into());
                }
                self.shape = value.to_owned();
            }
            "weight" => self.weight = fields::number(value, -4., 4.)?,
            _ => {
                let name = self.key().to_string();
                let index = sample(&self.project, &name)?;
                let layer = self.project.edit(index, &name)?;
                match key {
                    "pivot" => layer.pivot = serde_json::from_str(value).map_err(err)?,
                    "sockets" => layer.sockets = serde_json::from_str(value).map_err(err)?,
                    "collision" => {
                        self.project.recipe.automatic_collision = value.parse().map_err(err)?
                    }
                    "atlas" => self.project.recipe.settings.side = value.parse().map_err(err)?,
                    _ => {
                        let rig = layer.skin.as_mut().ok_or("Bind a skeleton first")?;
                        let bone = rig.joints.get_mut(self.joint).ok_or("Select a joint")?;
                        match key {
                            "joint-name" => {
                                let old = std::mem::replace(&mut bone.name, value.into());
                                if let Some(closet) = self.project.recipe.wardrobes.get_mut(&name) {
                                    for slot in closet.library.slots.values_mut() {
                                        if slot.bone == old {
                                            slot.bone = value.into();
                                        }
                                    }
                                }
                            }
                            "joint-rest" => {
                                bone.rest.offset = serde_json::from_str(value).map_err(err)?
                            }
                            "tip" => bone.tip = serde_json::from_str(value).map_err(err)?,
                            "parent" => bone.parent = serde_json::from_str(value).map_err(err)?,
                            _ => return Err("Unknown bone property".into()),
                        }
                    }
                }
                self.commit()?;
            }
        }
        Ok(())
    }
    pub fn blend(&mut self, phase: &str, at: Point) -> Result<()> {
        if self.tool != 20 {
            return Err("Choose the state controller".into());
        }
        let index = self.work.state;
        let s = self
            .selected()
            .and_then(|r| r.motion.graph.states.values().nth(index))
            .ok_or("Choose a state")?
            .clone();
        let x = ((at[0] - 108.) / 92.).clamp(-1., 1.);
        let y = if s.vertical.is_empty() {
            0.
        } else {
            ((108. - at[1]) / 92.).clamp(-1., 1.)
        };
        match phase {
            "blend-grid" => {
                self.work.point = 0;
                return self.rig_edit(|rig| {
                    let names = rig.motion.clips.keys().cloned().collect::<Vec<_>>();
                    let state = rig
                        .motion
                        .graph
                        .states
                        .values_mut()
                        .nth(index)
                        .ok_or("Choose a state")?;
                    let first = state.points[0].clip.clone();
                    state.parameter = "x".into();
                    state.vertical = "y".into();
                    state.sync = Some(first.clone());
                    let xy = [
                        [0., 0.],
                        [1., 0.],
                        [0.71, 0.71],
                        [0., 1.],
                        [-0.71, 0.71],
                        [-1., 0.],
                        [-0.71, -0.71],
                        [0., -1.],
                        [0.71, -0.71],
                    ];
                    state.points = xy
                        .into_iter()
                        .enumerate()
                        .map(|(i, [at, y])| art::BlendPoint {
                            at,
                            y,
                            clip: if i == 0 {
                                first.clone()
                            } else {
                                names[i % names.len()].clone()
                            },
                        })
                        .collect();
                    Ok(())
                });
            }
            "blend-start" => {
                self.work.moving = s
                    .points
                    .iter()
                    .position(|p| (p.at - x).hypot(p.y - y) < 0.095);
                if let Some(i) = self.work.moving {
                    self.work.point = i;
                    return Ok(());
                }
            }
            "blend-end" => {
                if let Some(i) = self.work.moving.take() {
                    let p = &s.points[i];
                    if (p.at - x).hypot(p.y - y) < 0.035 {
                        return Ok(());
                    }
                    return self.rig_edit(|rig| {
                        let state = rig
                            .motion
                            .graph
                            .states
                            .values_mut()
                            .nth(index)
                            .ok_or("Missing motion state")?;
                        state.points[i].at = (100. * x).round() / 100.;
                        state.points[i].y = (100. * y).round() / 100.;
                        Ok(())
                    });
                }
            }
            "blend-cancel" => {
                self.work.moving = None;
                return Ok(());
            }
            "blend-move" if self.work.moving.is_some() => return Ok(()),
            "blend-move" => {}
            _ => return Err("Unknown blend operation".into()),
        }
        let mut next = self.work.replay.values().clone();
        if !s.parameter.is_empty() {
            next.insert(s.parameter, x);
        }
        if !s.vertical.is_empty() {
            next.insert(s.vertical, y);
        }
        self.work.record(self.cursor, next)
    }
    pub fn recording(&self) -> &art::MotionInputs {
        self.work.replay.inputs()
    }
    pub fn update_graph(&self, ui: &mut AtelierDesk) {
        if self.tool == 20
            && let Some(rig) = self.selected()
        {
            let mut diagram = Diagram::default();
            self.work.diagram(&rig.motion.graph, &mut diagram);
            self.work.plot(&rig.motion.graph, ui);
            diagram.publish(ui);
        }
    }
    pub fn panels(&self, ui: &mut AtelierDesk, debug: bool) {
        let mut diagram = Diagram::default();
        let key = self.key();
        let names = self
            .layers
            .iter()
            .enumerate()
            .map(|(i, k)| {
                let layer = self.project.source.layers.iter().find(|l| &l.key == k);
                let name = layer.map_or(k.as_str(), |l| &l.name);
                let skinned = self
                    .project
                    .recipe
                    .layers
                    .get(k)
                    .is_some_and(|l| l.skin.is_some());
                PanelItem {
                    title: name.into(),
                    ..tool(i, if skinned { "rig" } else { "pixels" }, k == key, MINT)
                }
            })
            .collect();
        ui.set_sections(names);
        ui.set_tools(
            [
                "skin-paint",
                "skin-subtract",
                "skin-sculpt",
                "skin-pivot",
                "skin-grid",
                "skin-alpha",
                "skin-motion",
                "skin-solo",
                "skin-lock",
                "skin-wear",
                "skin-fit",
                "skin-pose",
                "skin-child",
                "skin-root",
                "skin-smooth",
                "skin-bind-area",
                "skin-mirror",
                "skin-remove",
                "skin-goal",
                "skin-spring",
                "skin-states",
                "skin-cues",
                "skin-material",
                "skin-contour",
                "skin-finish",
                "skin-reset-outline",
            ]
            .into_iter()
            .enumerate()
            .map(|(i, topic)| {
                tool(
                    i,
                    topic,
                    if i == 6 {
                        self.animate
                    } else if i == 7 {
                        self.solo
                    } else if i == 8 {
                        self.locks.contains(&(self.joint as u16))
                    } else {
                        i == self.tool
                    },
                    if i < 2 {
                        WARM
                    } else if i == 2 {
                        PLUM
                    } else {
                        BLUE
                    },
                )
            })
            .collect(),
        );
        ui.set_controller_view(self.tool == 20 && self.selected().is_some());
        if let Some(rig) = self.selected()
            && self.tool == 20
        {
            self.work.plot(&rig.motion.graph, ui);
            self.work.diagram(&rig.motion.graph, &mut diagram);
        } else if let Some(rig) = self.selected() {
            for (i, bone) in rig.joints.iter().enumerate() {
                let info = if self.locks.contains(&(i as u16)) {
                    "Locked".into()
                } else {
                    format!(
                        "Joint {}   ·   {} pts",
                        i + 1,
                        rig.weights
                            .iter()
                            .filter(|w| w.influence(i as u16) > 0.01)
                            .count()
                    )
                };
                diagram.block(
                    i,
                    &bone.name,
                    &info,
                    [22. + i as f32 * 193., 54. + (i % 2) as f32 * 46.],
                    i == self.joint,
                    MINT,
                );
                if let Some(parent) = bone.parent {
                    diagram.link(parent as usize, i);
                }
            }
        }
        diagram.publish(ui);
        let rig = self.selected();
        let label = rig
            .and_then(|r| r.motion.active.clone())
            .unwrap_or_else(|| "Clip 1".into());
        ui.set_clip_label(label.clone());
        let marks = rig
            .and_then(|r| r.motion.current())
            .map_or_else(Vec::new, |clip| {
                motion::marks(clip, self.joint as u16, &self.shape)
            });
        ui.set_marks(marks);
        ui.set_motion(self.posing());
        ui.set_onion(self.onion);
        ui.set_rig_zoom((self.zoom * 100.).round() as i64);
        let mut rows = if self.posing()
            && let Some(rig) = rig
        {
            ui.set_subject(label);
            motion::properties(rig, self.joint, self.cursor, &self.shape)
        } else {
            ui.set_subject(self.shape.clone());
            self.properties(debug)
        };
        if let Some(rig) = rig {
            let mut extra = pose::fields_for(rig, self.joint, self.cursor, self.tool, &self.work);
            if matches!(self.tool, 18..=21) {
                extra.append(&mut rows);
                rows = extra;
            } else {
                rows.extend(extra);
            }
        }
        rows.extend([
            field("view-scale", "View zoom", self.zoom),
            field("view-pan", "View offset / px", fields::point(self.pan)),
        ]);
        let mut material = self.material_rows();
        if self.tool == 22 {
            material.append(&mut rows);
            rows = material;
        } else {
            rows.append(&mut material);
        }
        ui.set_fields(rows);
        ui.set_selection(self.joint as i64 + 1);
        ui.set_heading(self.name());
        ui.set_telemetry(metric(
            "warnings",
            self.project.source.warnings.len(),
            "",
            "",
        ));
        ui.set_guide(self.guide);
    }
}

impl SkinDesk {
    pub(super) fn probe_targets(&self) -> Vec<super::workshop::Probe> {
        super::workshop::targets(&self.library.book, "Sprite", Some(self.key()), "default")
    }
    pub(super) fn begin_probe(&mut self) -> Result<()> {
        self.require_closed_outline()?;
        let rig = self
            .selected()
            .ok_or("Bind the selected layer before debugging animation")?;
        self.tool = if !rig.motion.graph.states.is_empty() {
            20
        } else {
            11
        };
        self.animate = true;
        self.drag = None;
        self.work.reset();
        Ok(())
    }
    pub(super) fn debug_motion(
        &self,
    ) -> Result<(&art::Book, art::Transform, bool, Option<String>)> {
        let rig = self.selected().ok_or("No rig on this layer")?;
        let controller = self.tool == 20 && !rig.motion.graph.states.is_empty();
        let clip = if controller {
            None
        } else {
            rig.motion.active.clone()
        };
        Ok((&self.library.book, self.view_transform(), controller, clip))
    }
    pub(super) fn batch_source(&self) -> (&Project, &str, u64) {
        (&self.project, self.key(), self.history.revision())
    }
    pub(super) fn apply_layers(&mut self, recipe: Recipe) -> Result<()> {
        self.require_closed_outline()?;
        self.project.recipe = recipe;
        self.commit()
    }
}
