use super::*;
use art::{Boundary, Debris, Edit, Point, Tile};
use panel::{BLUE, Diagram, MINT, PLUM, WARM};
use xrack_runtime::{PhysicsWorld3D, Point3D, Vector3D};

enum Change {
    Surface(tile_art::Coating),
    Bake(tiled::LightRevision),
    Objects(Vec<art::Landmark>),
    Cells(Vec<Edit>),
    Paths(Vec<art::Strip>),
    Tile(u32, Box<art::TileInfo>),
    Brushes(stamps::Revision),
    Lamp(lamps::Change),
}
pub(super) struct Terrain {
    objects: objects::Board,
    sketch: paths::Sketch,
    pub stamps: stamps::Stamps,
    lamps: lamps::Editor,
    prior_sketch: Option<paths::Sketch>,
    pub source: tiled::Imported,
    original: Option<PathBuf>,
    root: Option<PathBuf>,
    pub stage: Rc<RefCell<view::Stage>>,
    pub binding: String,
    _paint: effects::Binding,
    pub glow: String,
    fx: effects::Player,
    _effects: effects::Binding,
    burst: fx::Event,
    mounted: view::Mounted,
    undo: Vec<Change>,
    redo: Vec<Change>,
    pending: BTreeMap<(i32, art::Cell), Edit>,
    pub tool: usize,
    pub guide: bool,
    pub selected: usize,
    pub brush: u32,
    turns: i32,
    mirror: bool,
    lighting: bool,
    physics: PhysicsWorld3D,
    walls: Option<i64>,
    pub fragments: Vec<Debris>,
    next: u64,
    clock: u64,
    collision: Boundary,
    ledges: Vec<art::Occluder>,
    contour: tile_art::Outline,
    focus: Point,
    zoom: f32,
    // A branch or an evicted undo item can make the saved state unreachable.
    saved_at: Option<usize>,
    refresh_light: bool,
    document: Option<PathBuf>,
    pub hits: usize,
}
fn import(file: &Path, root: Option<&Path>) -> Result<tiled::Imported> {
    if file.extension().is_some_and(|a| a == "xrworld") {
        tiled::Imported::reopen(file)
    } else {
        tiled::Imported::open(root.unwrap_or_else(|| folder(file)), file)
    }
}
impl Terrain {
    pub fn load(path: Option<&Path>, root: Option<&Path>) -> Result<Self> {
        let source = if let Some(file) = path {
            import(file, root)?
        } else {
            demos::island()?
        };
        let brush = if path.is_none() {
            3
        } else {
            *source.map.palette.keys().next().ok_or("No Tiled palette")?
        };
        let mut art = view::Artwork::new([800., 308.]);
        let pack = source.sprites(art::AtlasSettings::default())?;
        let mounted = art.mount(pack.book, pack.atlas)?;
        let (stage, binding, paint) = session::stage(art)?;
        let mut graph = demos::impact();
        graph.emitters[0].collision = Some(fx::Collision {
            radius: 0.013,
            restitution: 0.55,
            ..Default::default()
        });
        let p = graph.compile(fx::Limits::desktop())?;
        let burst = fx::Event::external(&p, &fx::Signal::Channel("break".into()), [0.; 3])?;
        let fx = effects::Player::new(graph, effects::Assets::default(), fx::Limits::desktop())?;
        fx.configure_canvas(Some(80.));
        let glow = registration("hits");
        let effects = fx.register(&glow)?;
        let physics = PhysicsWorld3D::new(Vector3D::new(0., 9.81, 0.), 1. / 60.);
        let mut focus = [400., 154.];
        let mut zoom = 1.;
        let selected = source
            .index
            .layers
            .iter()
            .position(|v| source.map.regions().any(|region| region.layer == v.key))
            .unwrap_or(0);
        if source.index.layers.is_empty() {
            return Err("A world needs at least one map layer".into());
        }
        if path.is_some() {
            let layout = source.map.layout;
            let mut lo = [f32::INFINITY; 2];
            let mut hi = [f32::NEG_INFINITY; 2];
            for region in source.map.regions().take(8192) {
                for i in 0..art::CHUNK_CELLS {
                    let c = region.cell(i);
                    if source.map.get(region.layer, c).is_none() {
                        continue;
                    }
                    let xy = layout.center(c);
                    for j in 0..2 {
                        lo[j] = lo[j].min(xy[j]);
                        hi[j] = hi[j].max(xy[j]);
                    }
                }
            }
            if lo[0].is_finite() {
                focus = scale(translate(lo, hi), 0.5);
                zoom = (730. / (hi[0] - lo[0] + layout.size[0]))
                    .min(270. / (hi[1] - lo[1] + layout.size[1]))
                    .clamp(0.1, 6.);
            }
        }
        if source.partitions.paged()
            && let Some(first) = source.map.regions().next()
        {
            focus = source.map.layout.center(first.cell(528));
            zoom = 1.;
        }
        let stamps = stamps::Stamps::load(path, &source.map)?;
        let mut result = Self {
            objects: Default::default(),
            source,
            original: path.map(Path::to_owned),
            root: root.map(Path::to_owned),
            stage,
            binding,
            _paint: paint,
            glow,
            fx,
            _effects: effects,
            burst,
            mounted,
            sketch: paths::Sketch::default(),
            stamps,
            lamps: lamps::Editor::default(),
            prior_sketch: None,
            undo: vec![],
            redo: vec![],
            pending: BTreeMap::new(),
            tool: if path.is_none() { 2 } else { 0 },
            guide: false,
            selected,
            brush,
            turns: 0,
            mirror: false,
            lighting: true,
            physics,
            walls: None,
            fragments: vec![],
            next: 1 << 40,
            clock: 0,
            collision: Boundary::default(),
            ledges: vec![],
            contour: Default::default(),
            focus,
            zoom,
            saved_at: Some(0),
            refresh_light: false,
            document: None,
            hits: 0,
        };
        result.rebuild()?;
        Ok(result)
    }
    pub fn name(&self) -> String {
        self.document
            .as_ref()
            .or(self.original.as_ref())
            .map_or_else(
                || "breakwater.xrworld".to_owned(),
                |p| name(&p.with_extension("xrworld")),
            )
    }
    pub fn dirty(&self) -> bool {
        self.saved_at != Some(self.undo.len())
            || !self.pending.is_empty()
            || self.sketch.changed
            || !self.objects.samples.is_empty()
            || !self.contour.vertices.is_empty()
    }
    pub fn export(&self, file: &Path) -> Result<()> {
        required(file, "xrworld")?;
        if !self.pending.is_empty() {
            return Err("Finish the current stroke before exporting".into());
        }
        if !self.objects.samples.is_empty() {
            return Err("Finish or cancel the path object before exporting".into());
        }
        if self.sketch.changed {
            return Err("Finish or cancel the active spline before saving".into());
        }
        if !self.contour.vertices.is_empty() {
            return Err("Apply or cancel the tile collision outline".into());
        }
        self.source.write(file, art::AtlasSettings::default())?;
        Ok(())
    }
    pub fn save(&mut self, file: &Path) -> Result<()> {
        self.export(file)?;
        self.stamps.shelf.save(file, &self.source.map)?;
        self.document = Some(file.to_owned());
        self.saved_at = Some(self.undo.len());
        Ok(())
    }
    pub fn reload(&mut self) -> Result<()> {
        let source = self
            .original
            .as_deref()
            .filter(|p| p.extension().is_some_and(|e| e != "xrworld"));
        let from = source
            .or(self.document.as_deref())
            .or(self.original.as_deref());
        let mut next = Self::load(from, self.root.as_deref())?;
        if source.is_some() && self.document.is_some() {
            // Import the Tiled source again while retaining the authored destination.
            next.document = self.document.clone();
            next.stamps = stamps::Stamps::load(next.document.as_deref(), &next.source.map)?;
            next.saved_at = None;
        }
        *self = next;
        Ok(())
    }
    fn layer(&self) -> &art::MapLayer {
        &self.source.index.layers[self.selected]
    }
    pub fn select(&mut self, id: usize) -> Result<()> {
        if id >= self.source.index.layers.len() {
            return Err("Missing tile layer".into());
        }
        self.selected = id;
        self.rebuild()
    }
    fn bounds(&self) -> [Point; 2] {
        let hw = scale([400., 154.], 1. / self.zoom);
        [difference(self.focus, hw), translate(self.focus, hw)]
    }
    fn world(&self, p: Point) -> Point {
        translate(
            self.focus,
            scale(difference(p, [400., 154.]), 1. / self.zoom),
        )
    }
    fn project(&self, p: Point) -> Point {
        translate([400., 154.], scale(difference(p, self.focus), self.zoom))
    }
    fn local(&self, p: Point) -> Point {
        let [x, y] = self.project(p);
        [(x - 400.) / 80., (154. - y) / 80.]
    }
    fn rebuild(&mut self) -> Result<()> {
        let bounds = self.bounds();
        self.source.open_window(bounds)?;
        let frame = self
            .source
            .index
            .contacts(&self.source.map, bounds, self.clock * 1000 / 60)?;
        let edges = frame.occlusion;
        self.ledges = frame.one_way;
        self.collision = frame.collisions;
        let mut stage = self.stage.borrow_mut();
        stage.camera.center = self.focus;
        stage.camera.zoom = self.zoom;
        stage.plane = view::Plane {
            origin: [
                -self.focus[0] * self.zoom / 80.,
                self.focus[1] * self.zoom / 80.,
                0.,
            ],
            x: [self.zoom / 80., 0., 0.],
            y: [0., -self.zoom / 80., 0.],
            ..Default::default()
        };
        stage.art.bounds = bounds;
        stage.art.baked = if self.lighting {
            self.source.preview_pages(bounds)?
        } else {
            None
        };
        self.refresh_light = false;

        stage.art.lighting.edges = edges;
        drop(stage);
        if let Some(id) = self.walls.take() {
            self.physics.remove(id);
        }
        if !self.collision.edges().is_empty() {
            let collider = self.collision.walls(0.01, 1., 10.)?;
            let handle = self.physics.add_body(
                Point3D::new(0., 0., 0.),
                Vector3D::default(),
                collider,
                0.,
                0.62,
                0.35,
            );
            if handle == 0 {
                return Err("Failed to create the tile boundary".into());
            }
            self.physics.set_contact_reports(handle, true, false);
            self.walls = Some(handle);
        }
        let local = Boundary::new(
            self.collision
                .edges()
                .iter()
                .map(|e| (self.local(e.a), self.local(e.b))),
        )?;
        let shapes = if local.edges().is_empty() {
            vec![]
        } else {
            let grid = fx::Grid {
                origin: [-5., -1.95, 0.],
                step: [0.05; 3],
                size: [201, 79, 1],
            };
            vec![fx::Collider::Distance(local.distance_field(grid, 1.)?)]
        };
        self.fx
            .environment(fx::Scene::new(shapes)?, BTreeMap::new())?;
        Ok(())
    }

    fn change_objects(&mut self, list: Vec<art::Landmark>) -> Result<()> {
        let saved = std::mem::replace(&mut self.source.index.landmarks, list);
        if let Err(problem) = self.rebuild() {
            self.source.index.landmarks = saved;
            self.rebuild()?;
            return Err(problem);
        }
        self.remember(Change::Objects(saved));
        self.tool = 18;
        self.guide = true;
        Ok(())
    }
    fn set_profile(&mut self, selected: u32, profile: Option<art::AutoTile>) -> Result<()> {
        if let Some(ref r) = profile {
            r.validate()?;
            if r.palette
                .iter()
                .any(|id| !self.source.map.palette.contains_key(id))
            {
                return Err("A variant is missing from the tile palette".into());
            }
        }
        let meta = self
            .source
            .map
            .palette
            .get_mut(&selected)
            .ok_or("Choose a valid tile")?;
        let old = meta.clone();
        meta.terrain = profile;
        self.remember(Change::Tile(selected, Box::new(old)));
        Ok(())
    }
    pub fn tool(&mut self, k: usize) -> Result<()> {
        if !self.contour.vertices.is_empty() && !matches!(k, 27..=29) {
            return Err("Apply the tile shape or restart the outline".into());
        }
        if self.sketch.changed && !(8..13).contains(&k) {
            return Err("Apply the current path or choose Cancel spline".into());
        }
        if !self.objects.samples.is_empty() && !matches!(k, 23 | 24) {
            return Err("Finish the path or discard its points".into());
        }
        self.objects.cancel();
        self.stamps.last = None;
        self.stamps.area = None;
        self.lamps.cancel();
        match k {
            16 => {
                self.guide = true;
                self.lighting = true;
                self.sketch = Default::default();
                self.tool = 16;
            }

            18..=22 | 25 => {
                self.guide = true;
                self.tool = k;
            }
            23 => {
                let layer = self.layer().key;
                let next = self
                    .objects
                    .finish(&self.source.index, layer, self.tool == 21)?;
                self.change_objects(next)?;
            }
            24 => {
                if self.objects.samples.is_empty() {
                    let next = self.objects.replace(&self.source.index, None)?;
                    self.change_objects(next)?;
                } else {
                    self.objects.samples.clear();
                    self.tool = 18;
                }
            }
            27 => {
                self.tool = 27;
                self.guide = true;
                self.contour = Default::default();
            }
            28 => {
                let path = art::Contour {
                    vertices: self.contour.vertices.clone(),
                };
                path.validate()?;
                let id = self.contour.tile;
                let tile = self
                    .source
                    .map
                    .palette
                    .get_mut(&id)
                    .ok_or("The selected tile no longer exists")?;
                let prior = tile.clone();
                tile.outlines = vec![path];
                tile.solid = true;
                self.remember(Change::Tile(id, Box::new(prior)));
                self.tool = 0;
                self.contour = Default::default();
                self.rebuild()?;
            }
            29 => {
                self.contour = Default::default();
                self.tool = 0;
                self.edit("tile-contours", "[]")?;
            }
            26 => self.bake_section()?,
            17 => self.lamp_edit(self.lamps.delete())?,
            13 => {
                self.sketch = Default::default();
                self.turns = 0;
                self.mirror = false;
                self.tool = 13;
                self.guide = true;
            }
            14 => {
                self.stamps.selected()?;
                self.tool = 14;
            }
            15 => {
                let i = self.stamps.selected()?;
                let undo = self.stamps.inverse(&stamps::Revision::Delete(i))?;
                self.remember(Change::Brushes(undo));
                self.tool = 0;
            }
            0..=4 => {
                self.sketch = Default::default();
                self.tool = k;
            }
            7 => {
                self.sketch = paths::Sketch::new(
                    self.layer().key,
                    self.brush,
                    self.source.map.layout.size[0],
                );
                self.tool = 7;
                self.guide = true;
            }
            8 | 9 => self.finish(k == 9)?,
            10 => self.sketch.remove(),
            11 => {
                self.sketch = Default::default();
                self.tool = 0;
            }
            12 => {
                let i = self.sketch.original.ok_or("Choose a saved spline")?;
                let old = self.source.index.strips.clone();
                self.source.index.strips.remove(i);
                self.remember(Change::Paths(old));
                self.sketch = Default::default();
                self.tool = 0;
                self.rebuild()?;
            }
            5 => self.turns = (self.turns + 1) % if self.source.map.layout.hex() { 6 } else { 4 },
            6 => self.mirror = !self.mirror,
            _ => return Err("Unknown terrain brush".into()),
        }
        Ok(())
    }
    pub fn reset_brush(&mut self) {
        self.turns = 0;
        self.mirror = false;
        self.tool = 0;
    }
    fn lamp_edit(&mut self, edit: lamps::Change) -> Result<()> {
        let inverse = self.lamps.commit(
            &mut self.source.index.lights,
            &edit,
            self.mounted.atlas.pages.len(),
        )?;
        self.remember(Change::Lamp(inverse));
        self.guide = true;
        self.lighting = true;
        self.tool = 16;
        Ok(())
    }
    pub fn sample_light(&self) -> Result<art::LightMap> {
        let mut source = self.stage.borrow().art.clone();
        source.baked = None;
        self.source.index.lights.apply(
            &mut source.lighting,
            self.mounted.first,
            self.mounted.atlas.pages.len(),
        )?;
        // Keep short-lived physics pieces out of the static receivers.
        source.draws.retain(|draw| draw.id < (1 << 40));
        source.bake([100, 39], 6)?;
        source.baked.ok_or_else(|| "Empty region map".into())
    }
    fn publish_lighting(&mut self, change: Option<(art::LightMap, bool)>) -> Result<()> {
        let mut previous = self.source.light_revision();
        let bounds = self.bounds();
        match change {
            Some((map, true)) => self.source.freeze_region(map)?,
            Some((map, false)) => self.source.freeze_base(map)?,
            None => self.source.clear_bakes(bounds),
        }
        let page = match self.source.preview_pages(bounds) {
            Ok(p) => p,
            Err(e) => {
                self.source.exchange_lighting(&mut previous);
                return Err(e);
            }
        };
        self.lighting = true;
        self.stage.borrow_mut().art.baked = page;
        self.refresh_light = false;
        self.remember(Change::Bake(previous));
        Ok(())
    }
    /// In a paged document a normal bake replaces just the view. A base
    /// remains available outside the new section.
    pub fn bake_light(&mut self) -> Result<()> {
        self.publish_lighting(Some((self.sample_light()?, self.source.page_count() != 0)))
    }
    pub fn bake_section(&mut self) -> Result<()> {
        self.pose(self.clock, &mut AtelierDesk::new())?;
        self.publish_lighting(Some((self.sample_light()?, true)))
    }
    pub fn clear_lighting(&mut self) -> Result<()> {
        self.publish_lighting(None)
    }
    pub fn lights(&mut self) -> Result<()> {
        self.lighting = !self.lighting;
        self.stage.borrow_mut().art.baked = if self.lighting {
            self.source.preview_pages(self.bounds())?
        } else {
            None
        };
        Ok(())
    }
    pub fn paint_with(&mut self, id: u32) -> Result<()> {
        if let Some(raw) = id.checked_sub(stamps::CARD) {
            if self.sketch.changed {
                return Err("Apply or cancel your spline".into());
            }
            if raw as usize >= self.stamps.shelf.entries.len() {
                return Err("No such pattern".into());
            }
            self.stamps.current = Some(raw as usize);
            self.tool = 14;
            self.stamps.last = None;
            self.sketch = Default::default();
            return Ok(());
        }
        if let Some(raw) = id.checked_sub(paths::PATH_ID) {
            if self.sketch.changed {
                return Err("Apply or discard this path first".into());
            }
            let path = self
                .source
                .index
                .strips
                .get(raw as usize)
                .ok_or("Path no longer exists")?;
            self.selected = self
                .source
                .index
                .layers
                .iter()
                .position(|l| l.key == path.layer)
                .ok_or("Missing path layer")?;
            self.brush = path.border;
            self.guide = true;
            self.tool = 7;
            self.sketch = paths::Sketch::edit(raw as usize, path);
            return Ok(());
        }
        if !self.source.map.palette.contains_key(&id) {
            return Err("Unknown tile".into());
        }
        self.brush = id;
        if let Some(draft) = &mut self.sketch.draft {
            draft.border = id;
            self.sketch.changed = true;
        } else {
            self.tool = 0;
        }
        Ok(())
    }
    fn remember(&mut self, change: Change) {
        if !matches!(&change, Change::Brushes(_) | Change::Bake(_)) {
            self.refresh_light = true;
            self.stage.borrow_mut().art.baked = None;
        }
        if self.saved_at.is_some_and(|n| n > self.undo.len()) {
            self.saved_at = None;
        }
        if self.undo.len() == 128 {
            self.undo.remove(0);
            self.saved_at = self.saved_at.and_then(|n| n.checked_sub(1));
        }
        self.undo.push(change);
        self.redo.clear();
    }
    fn finish(&mut self, closed: bool) -> Result<()> {
        let mut draft = self
            .sketch
            .draft
            .clone()
            .ok_or("Place at least two spline points")?;
        draft.path.closed = closed;
        draft.fill = closed.then_some(self.brush);
        draft.validate(&self.source.map.palette)?;
        let old = self.source.index.strips.clone();
        if let Some(i) = self.sketch.original {
            self.source.index.strips[i] = draft;
        } else {
            self.source.index.strips.push(draft);
        }
        if let Err(e) = self.rebuild() {
            self.source.index.strips = old;
            self.rebuild()?;
            return Err(e);
        }
        self.remember(Change::Paths(old));
        self.sketch = Default::default();
        self.tool = 0;
        Ok(())
    }
    pub fn history(&mut self, back: bool) -> Result<()> {
        if self.sketch.changed {
            return Err("Apply or cancel the active spline first".into());
        }
        let (from, to) = if back {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let Some(change) = from.last_mut() else {
            return Ok(());
        };
        // Transfer whole lists between undo and redo. A rejected operation
        // must retain both the previous entry and its baked lighting.
        match change {
            Change::Surface(surface) => surface.apply(
                &mut self.source,
                &mut self.mounted,
                &mut self.stage.borrow_mut(),
                false,
            )?,
            Change::Bake(revision) => self.source.exchange_lighting(revision),
            Change::Objects(items) => std::mem::swap(&mut self.source.index.landmarks, items),
            Change::Paths(items) => std::mem::swap(&mut self.source.index.strips, items),
            Change::Lamp(lamp) => {
                *lamp = self.lamps.commit(
                    &mut self.source.index.lights,
                    lamp,
                    self.mounted.atlas.pages.len(),
                )?
            }
            Change::Brushes(record) => *record = self.stamps.inverse(record)?,
            Change::Cells(edits) => *edits = self.source.apply_history(edits)?,
            Change::Tile(id, previous) => {
                let current = self
                    .source
                    .map
                    .palette
                    .get_mut(id)
                    .ok_or("Tile no longer exists")?;
                std::mem::swap(current, previous.as_mut());
            }
        }
        if !matches!(change, Change::Brushes(_)) {
            self.stage.borrow_mut().art.baked = None;
        }
        to.push(from.pop().ok_or("Missing map history entry")?);
        self.sketch = Default::default();
        if self.tool == 7 || (self.tool == 14 && self.stamps.current.is_none()) {
            self.tool = 0;
        }
        self.fragments.clear();
        self.rebuild()
    }
    fn record(&mut self, changes: Vec<Edit>) {
        for edit in changes {
            self.pending.entry((edit.layer, edit.at)).or_insert(edit);
        }
    }
    pub fn stroke(&mut self, phase: &str, point: Point, delta: Point) -> Result<()> {
        if self.tool == 27 {
            if phase == "begin" {
                let p = difference(self.world(point), self.layer().translation(self.focus));
                self.brush = self.contour.append(
                    &self.source.map,
                    self.layer().key,
                    p,
                    self.clock * 1000 / 60,
                )?;
            } else if phase == "cancel" {
                self.contour = Default::default();
            }
            return Ok(());
        }
        if phase == "cancel" {
            self.lamps.cancel();
            self.objects.cancel();
            self.stamps.area = None;
            self.stamps.last = None;
            if let Some(saved) = self.prior_sketch.take() {
                self.sketch = saved;
            }
            if !self.pending.is_empty() {
                self.source
                    .map
                    .transaction(self.pending.values().copied())?;
                self.pending.clear();
                self.fragments.clear();
                self.fx.reset();
                self.rebuild()?;
            }
            return Ok(());
        }
        if (18..=22).contains(&self.tool) {
            let layer = self.layer().key;
            let at = difference(self.world(point), self.layer().translation(self.focus));
            if let Some(next) =
                self.objects
                    .stroke(&self.source.index, layer, self.tool, at, self.brush, phase)?
            {
                self.change_objects(next)?;
            }
            return Ok(());
        }
        if self.tool == 25 {
            if phase == "begin" {
                let at = difference(self.world(point), self.layer().translation(self.focus));
                let p = self
                    .source
                    .map
                    .layout
                    .pick(at)
                    .ok_or("Choose a valid map cell")?;
                let layer = self.layer().key;
                let tile = self
                    .source
                    .map
                    .get(layer, p)
                    .ok_or("Choose an existing tile")?;
                let (mask, _) = self.source.map.neighborhood(layer, p, tile);
                self.objects.mask = mask;
                let mut profile = self.source.map.palette[&tile.id]
                    .terrain
                    .clone()
                    .unwrap_or_else(|| {
                        art::AutoTile::single(tile.id, xrack::game::terrain::Surface::Grass)
                    });
                profile.assign(mask, self.brush)?;
                self.set_profile(tile.id, Some(profile))?;
                self.brush = tile.id;
            }
            return Ok(());
        }
        if self.tool == 16 {
            if let Some(edit) = self.lamps.stroke(
                phase,
                self.world(point),
                self.zoom,
                &self.source.index.lights,
            )? {
                self.lamp_edit(edit)?;
            }
            return Ok(());
        }
        if self.tool == 7 {
            if phase == "begin" {
                self.prior_sketch = Some(self.sketch.clone());
            }
            if phase == "end" {
                self.prior_sketch = None;
            }
            let at = difference(self.world(point), self.layer().translation(self.focus));
            return self
                .sketch
                .point(phase, at, self.zoom, self.source.map.layout.size[1] * 0.52);
        }
        if self.tool == 13 || matches!(self.tool, 0 | 1 | 14) {
            let layer = self.layer().key;
            let cell = self
                .source
                .map
                .layout
                .pick(difference(
                    self.world(point),
                    self.layer().translation(self.focus),
                ))
                .ok_or("Position outside map")?;
            if self.tool == 13 {
                if let Some(undo) = self.stamps.capture(phase, cell, &self.source.map, layer)? {
                    self.remember(Change::Brushes(undo));
                    self.tool = 14;
                }
                return Ok(());
            }
            if phase == "begin" {
                self.stamps.last = None;
            }
            let edits = self.stamps.paint(
                &self.source.map,
                layer,
                self.tool,
                self.brush,
                cell,
                (self.turns, self.mirror),
            )?;
            let patch = self.source.map.transaction(edits)?;
            self.stamps.last = Some(cell);
            if !patch.previous.is_empty() {
                self.record(patch.previous);
                self.rebuild()?;
            }
            if phase != "end" {
                return Ok(());
            }
        }
        if phase == "end" {
            self.stamps.last = None;
            if !self.pending.is_empty() {
                let previous = std::mem::take(&mut self.pending).into_values().collect();
                self.remember(Change::Cells(previous));
            }
            return Ok(());
        }
        if self.tool == 4 {
            if phase == "move" {
                self.focus = difference(self.focus, scale(delta, 1. / self.zoom));
                self.rebuild()?;
            }
            return Ok(());
        }
        let layer = self.layer().key;
        let world = difference(self.world(point), self.layer().translation(self.focus));
        let layout = self.source.map.layout;
        let cell = layout.pick(world).ok_or("Position outside map")?;
        if self.pending.contains_key(&(layer, cell)) {
            return Ok(());
        }
        if self.tool == 2 {
            let before = self.source.map.get(layer, cell);
            if let Some(hit) =
                self.source
                    .map
                    .damage_at(layer, cell, u16::MAX, self.clock * 1000 / 60)?
            {
                self.record(vec![Edit {
                    layer,
                    at: cell,
                    value: before,
                }]);
                self.rebuild()?;
                self.fracture(hit)?;
            }
        } else if self.tool == 3 && phase == "begin" {
            let bounds = layout.window(self.bounds())?;
            let patch = self
                .source
                .map
                .fill(layer, cell, Some(Tile::new(self.brush)), bounds)?;
            self.record(patch.previous);
            self.rebuild()?;
        }
        Ok(())
    }

    fn fracture(&mut self, mut hit: art::Shatter) -> Result<()> {
        let shift = self.layer().translation(self.focus);
        let key = &self.source.map.palette[&hit.tile.id].frame;
        let frame = &self.mounted.atlas.frames[key];
        let size = self.mounted.atlas.pages[frame.page as usize].pixels.size();
        hit.position = translate(hit.position, shift);
        for shape in &mut hit.shapes {
            for v in &mut shape.vertices {
                *v = translate(*v, shift);
            }
        }
        let burst = art::Burst {
            origin: hit.position,
            inherited: [0., -116.],
            seed: self.next as u32 + 27,
            speed: 115.,
            pieces: 7,
            ..Default::default()
        };
        let mut parts = hit.split(&burst)?;
        for p in &mut parts {
            for uv in &mut p.mesh.uv {
                *uv = frame.uv(
                    [uv[0] * frame.size[0] as f32, uv[1] * frame.size[1] as f32],
                    size,
                );
            }
        }
        let sheet = self.mounted.first + frame.page;
        let mut settings = art::DebrisSettings {
            ttl: 1.75,
            ..Default::default()
        };
        settings.layer = 2;
        settings.mask = 1;
        let debris = Debris::attach(
            &self.physics,
            parts,
            settings,
            self.next,
            art::Material {
                sheet: Some(sheet),
                ..Default::default()
            },
        )?;
        self.next += 128;
        self.fragments.push(debris);
        let [x, y] = self.local(hit.position);
        let mut e = self.burst;
        e.particle.data[fx::POS] = [x, y, 0., 0.];
        e.particle.data[fx::CONTACT] = [x, y, 0., 1.];
        self.fx.send(e)?;
        self.fx.seek(self.fx.target() + 1)?;
        Ok(())
    }
    pub fn advance(&mut self, count: u32) -> Result<()> {
        for _ in 0..count {
            if !self.physics.step() {
                return Err("Terrain physics failed".into());
            }
            for pieces in &mut self.fragments {
                self.hits += pieces.collect(1. / 60., 0.001)?.len();
            }
            self.fragments.retain(|v| !v.draws().is_empty());
            self.clock += 1;
        }
        self.fx.seek(self.fx.target() + u64::from(count))?;
        if self.clock % 480 < u64::from(count) {
            self.fx.compact();
        }
        Ok(())
    }
    pub fn rewind(&mut self, tick: u64) -> Result<()> {
        self.fragments.clear();
        self.fx.reset();
        self.hits = 0;
        self.clock = tick;
        self.rebuild()
    }
    pub fn pose(&mut self, tick: u64, ui: &mut AtelierDesk) -> Result<()> {
        if self
            .source
            .map
            .palette
            .values()
            .any(|v| v.platform.is_some_and(|p| p.travel != [0.; 2]))
        {
            self.clock = tick;
            self.rebuild()?;
        }
        if self.refresh_light {
            self.stage.borrow_mut().art.baked = if self.lighting {
                self.source.preview_pages(self.bounds())?
            } else {
                None
            };
            self.refresh_light = false;
        }
        let mut stage = self.stage.borrow_mut();
        let art = &mut stage.art;
        art.clear_draws();
        let count = self.mounted.map(
            art,
            &self.source.index,
            &self.source.map,
            1,
            tick * 1000 / 60,
        )?;
        for batch in &self.fragments {
            art.draws.extend(batch.draws().iter().cloned().map(|mut d| {
                d.key.plane = i32::MAX - 1;
                d
            }));
        }
        let lights = &mut art.lighting;
        if self.lighting {
            self.source.index.lights.apply(
                lights,
                self.mounted.first,
                self.mounted.atlas.pages.len(),
            )?;
            if self.tool == 16 {
                self.lamps.preview(&mut lights.lights);
            }
        } else {
            lights.lights.clear();
            lights.ambient = [1.; 3];
        }
        let mut outline = String::new();
        if self.guide && self.tool != 16 {
            for edge in self.collision.edges().iter().take(8192) {
                line(&mut outline, self.project(edge.a), self.project(edge.b));
            }
            for edge in self.ledges.iter().take(4096) {
                let a = self.project(edge.a);
                let b = self.project(edge.b);
                line(&mut outline, a, b);
                let [x, y] = scale(translate(a, b), 0.5);
                line(&mut outline, [x, y], [x, y - 10.]);
                line(&mut outline, [x - 3., y - 6.], [x, y - 10.]);
                line(&mut outline, [x + 3., y - 6.], [x, y - 10.]);
            }
        }
        let n = self
            .fragments
            .iter()
            .map(|d| d.draws().len())
            .sum::<usize>();
        let offset = self.layer().translation(self.focus);
        self.stamps.edges(
            self.source.map.layout,
            |p| self.project(translate(p, offset)),
            &mut outline,
        );
        let mut dots = self
            .sketch
            .commands(|p| self.project(translate(p, offset)), &mut outline);
        if self.tool == 27 {
            let project = |p| self.project(translate(self.contour.transform.map(p), offset));
            for pair in self.contour.vertices.windows(2) {
                line(&mut outline, project(pair[0]), project(pair[1]));
            }
            for &p in &self.contour.vertices {
                let [x, y] = project(p);
                dots.push(StrokeDot {
                    x: x.into(),
                    y: y.into(),
                    radius: 4.,
                    tone: Color(WARM),
                });
            }
        }
        if self.tool == 16 {
            self.lamps
                .overlay(&lights.lights, |p| self.project(p), &mut dots, &mut outline);
        }
        if (18..=24).contains(&self.tool) {
            self.objects.overlay(
                &self.source.index,
                self.layer(),
                |p| self.project(translate(p, offset)),
                &mut dots,
                &mut outline,
            );
        }
        ui.set_mesh_path(outline);
        ui.set_dots(dots);
        ui.set_rate_info(metric(
            "world",
            count,
            self.source.map.regions().count(),
            "",
        ));
        let brush = if self.tool == 14 {
            self.stamps.shelf.entries[self.stamps.selected()?].0.clone()
        } else {
            format!("#{}", self.brush)
        };
        ui.set_legend(metric(
            "stamp",
            &self.layer().name,
            brush,
            (self.zoom * 100.).round() * 0.01,
        ));
        ui.set_usage(metric("pieces", n, self.hits, ""));
        ui.set_made(metric(
            "lamps",
            lights.lights.len(),
            self.collision.edges().len(),
            "",
        ));
        Ok(())
    }
    pub fn edit(&mut self, key: &str, value: &str) -> Result<()> {
        if key == "tile-material" {
            let file = (!value.trim().is_empty()).then(|| {
                let dir = self
                    .document
                    .as_deref()
                    .or(self.original.as_deref())
                    .map(folder)
                    .unwrap_or(Path::new("."));
                dir.join(value.trim())
            });
            let mut edit = tile_art::Coating::for_tile(&self.source, self.brush, file.as_deref())?;
            edit.apply(
                &mut self.source,
                &mut self.mounted,
                &mut self.stage.borrow_mut(),
                true,
            )?;
            self.remember(Change::Surface(edit));
            self.fragments.clear();
            return self.rebuild();
        }
        if key == "live-weight" {
            let w = fields::number(value, 0., 1.)?;
            let mut stage = self.stage.borrow_mut();
            stage.art.live_weight = w;
            if w > 0. {
                stage.art.indirect = Some(view::Indirect {
                    size: [100, 39],
                    ..Default::default()
                });
            }
            return Ok(());
        }
        if key.starts_with("object-") {
            if let Some(next) = self.objects.change(&self.source.index, key, value)? {
                self.change_objects(next)?;
            }
            return Ok(());
        }
        if key == "tile-rules" {
            let profile = serde_json::from_str(value).map_err(err)?;
            return self.set_profile(self.brush, profile);
        }
        if key == "tile-group" {
            let mut profile = self.source.map.palette[&self.brush]
                .terrain
                .clone()
                .unwrap_or_else(|| {
                    art::AutoTile::single(self.brush, xrack::game::terrain::Surface::Grass)
                });
            profile.rules.terrain_set = value.parse().map_err(err)?;
            return self.set_profile(self.brush, Some(profile));
        }
        if key.starts_with("light-") {
            let change = self.lamps.edit(&self.source.index.lights, key, value)?;
            return self.lamp_edit(change);
        }
        if key.starts_with("path-") {
            return self.sketch.property(key, value);
        }
        match key {
            "stamp-name" => {
                let undo = self.stamps.rename(value)?;
                self.remember(Change::Brushes(undo));
            }
            "stamp-holes" => self.stamps.holes = value.parse().map_err(err)?,
            "zoom" => self.zoom = fields::number(value, 0.1, 12.)?,
            "center" => {
                let p: Point = serde_json::from_str(value).map_err(err)?;
                self.source
                    .map
                    .layout
                    .pick(p)
                    .ok_or("Invalid view center")?;
                self.focus = p;
            }
            "brush" => self.paint_with(value.parse().map_err(err)?)?,
            _ => {
                let meta = self
                    .source
                    .map
                    .palette
                    .get_mut(&self.brush)
                    .ok_or("Select a tile")?;
                let prior = meta.clone();
                match key {
                    "platform-one-way" | "platform-travel" | "platform-period"
                    | "platform-conveyor" => {
                        let mut platform = meta.platform.unwrap_or_default();
                        match key {
                            "platform-one-way" => platform.one_way = value.parse().map_err(err)?,
                            "platform-travel" => {
                                platform.travel = serde_json::from_str(value).map_err(err)?
                            }
                            "platform-period" => platform.period_ms = value.parse().map_err(err)?,
                            _ => platform.conveyor = fields::number(value, -1e5, 1e5)?,
                        }
                        platform.validate()?;
                        meta.platform = Some(platform);
                        meta.solid = true;
                    }
                    "tile-contours" => {
                        let shapes: Vec<art::Contour> = serde_json::from_str(value).map_err(err)?;
                        if shapes.len() > 256 {
                            return Err("Too many tile colliders".into());
                        }
                        for shape in &shapes {
                            shape.validate()?;
                        }
                        meta.outlines = shapes;
                    }
                    "hp" => meta.hit_points = value.parse().map_err(err)?,
                    "solid" => meta.solid = value.parse().map_err(err)?,
                    "occlude" => meta.occludes = value.parse().map_err(err)?,
                    "action" => meta.action = (!value.is_empty()).then(|| value.to_string()),
                    "sound" => meta.sound = (!value.is_empty()).then(|| value.to_string()),
                    _ => return Err("Unknown tile property".into()),
                }
                self.remember(Change::Tile(self.brush, Box::new(prior)));
            }
        }
        self.rebuild()
    }
    pub fn panels(&self, ui: &mut AtelierDesk, debug: bool) {
        let mut diagram = Diagram::default();
        for (i, (&id, t)) in self.source.map.palette.iter().take(2048).enumerate() {
            diagram.block(
                id as usize,
                t.material.as_deref().unwrap_or(&t.frame),
                &format!("#{id}   ·   {} HP", t.hit_points),
                [16. + (i % 4) as f32 * 194., 18. + (i / 4) as f32 * 68.],
                self.tool != 14 && id == self.brush,
                if t.occludes {
                    PLUM
                } else if t.hit_points > 0 {
                    WARM
                } else {
                    BLUE
                },
            );
        }
        for (i, path) in self.source.index.strips.iter().enumerate() {
            let n = self.source.map.palette.len().min(2048) + i;
            diagram.block(
                paths::PATH_ID as usize + i,
                &format!("Spline {}", i + 1),
                &format!("{} keys", path.path.keys.len()),
                [16. + (n % 4) as f32 * 194., 18. + (n / 4) as f32 * 68.],
                self.sketch.original == Some(i),
                MINT,
            );
        }
        self.stamps.cards(
            &mut diagram,
            self.source.map.palette.len().min(2048) + self.source.index.strips.len(),
            self.tool == 14,
        );
        ui.set_copying(self.tool == 13);
        ui.set_lamp_mode(self.tool == 16);
        diagram.publish(ui);
        ui.set_sections(
            self.source
                .index
                .layers
                .iter()
                .enumerate()
                .map(|(i, layer)| {
                    item(
                        i,
                        &layer.name,
                        format!(
                            "Layer {}   /   {:?}",
                            layer.key, self.source.map.layout.kind
                        ),
                        i == self.selected,
                        MINT,
                    )
                })
                .collect(),
        );
        ui.set_tools(
            [
                "map-stamp",
                "map-erase",
                "map-split",
                "map-fill",
                "map-pan",
                "map-rotate",
                "map-mirror",
                "map-new",
                "map-apply",
                "map-close",
                "map-remove",
                "map-cancel",
                "map-delete",
                "map-copy",
                "map-paste",
                "map-discard",
                "map-lamp",
                "map-unlight",
                "obj-move",
                "obj-box",
                "obj-line",
                "obj-trigger",
                "obj-tile",
                "obj-save",
                "obj-delete",
                "auto-match",
                "map-bake-region",
                "map-collider",
                "map-apply-collider",
                "map-reset-collider",
            ]
            .into_iter()
            .enumerate()
            .map(|(i, topic)| {
                tool(
                    i,
                    topic,
                    i == self.tool || (i == 6 && self.mirror),
                    if i == 2 { WARM } else { BLUE },
                )
            })
            .collect(),
        );
        let meta = &self.source.map.palette[&self.brush];
        let mut entries = vec![
            field(
                "live-weight",
                "Dynamic lighting",
                self.stage.borrow().art.live_weight,
            ),
            field("brush", "Tile ID", self.brush),
            field("tile-material", "Import .xrm2d", ""),
            field("zoom", "Zoom", self.zoom),
            field("center", "View center", fields::point(self.focus)),
            field("hp", "Hit points", meta.hit_points),
            field("solid", "Solid", meta.solid),
            field("occlude", "Cast shadows", meta.occludes),
            field(
                "platform-one-way",
                "One way",
                meta.platform.unwrap_or_default().one_way,
            ),
            field(
                "platform-travel",
                "Moving platform",
                pose::json(&meta.platform.unwrap_or_default().travel),
            ),
            field(
                "platform-period",
                "Period / ms",
                meta.platform.unwrap_or_default().period_ms,
            ),
            field(
                "platform-conveyor",
                "Conveyor / px per second",
                meta.platform.unwrap_or_default().conveyor,
            ),
            field(
                "tile-contours",
                "Contact contours",
                pose::json(&meta.outlines),
            ),
            field("action", "On break", meta.action.as_deref().unwrap_or("")),
            field("sound", "Break sound", meta.sound.as_deref().unwrap_or("")),
        ];
        if self.tool == 16 {
            self.lamps.controls(&self.source.index.lights, &mut entries);
        }
        if self.tool == 13 {
            entries.insert(
                0,
                field("stamp-holes", "Copy empty cells", self.stamps.holes),
            );
        }
        if self.tool == 14
            && let Some(i) = self.stamps.current
        {
            entries.insert(
                0,
                field("stamp-name", "Brush name", &self.stamps.shelf.entries[i].0),
            );
        }
        if debug {
            entries.push(field(
                "",
                "Resident chunks",
                self.source.map.regions().count(),
            ));
            entries.push(field("", "Landmarks", self.source.index.landmarks.len()));
            entries.push(field("", "Boundary segments", self.collision.edges().len()));
            for (name, value) in &meta.properties {
                entries.push(field("", name, value));
            }
        }
        if (18..=24).contains(&self.tool) {
            let mut props = self.objects.fields(&self.source.index);
            props.extend(entries);
            entries = props;
        }
        let group = meta.terrain.as_ref().map_or(0, |v| v.rules.terrain_set);
        let mut rules = vec![
            field("tile-group", "Terrain set", group),
            field("tile-rules", "Terrain rules", pose::json(&meta.terrain)),
        ];
        if self.tool == 25 {
            rules.push(field("", "Neighbor mask", self.objects.mask));
            rules.append(&mut entries);
            entries = rules;
        } else {
            entries.extend(rules);
        }
        let mut path = self.sketch.properties();
        path.extend(entries);
        ui.set_fields(path);
        if self.tool == 16 {
            let (number, label) = self.lamps.subject(&self.source.index.lights);
            ui.set_subject(label.into());
            ui.set_selection(number);
        } else {
            ui.set_subject(meta.frame.clone());
            ui.set_selection(self.brush as i64);
        }
        ui.set_turns(i64::from(self.turns) * if self.source.map.layout.hex() { 60 } else { 90 });
        ui.set_heading(self.name());
        ui.set_telemetry(metric("warnings", self.source.warnings.len(), "", ""));
        ui.set_guide(self.guide);
    }
}
