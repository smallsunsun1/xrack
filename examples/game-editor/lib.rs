//! A generic point-scene editor. Mesh paths come only from the host's asset list.
mod district;
mod online;
pub use online::{Authority, join, join_scene, join_with, transfer_asset};
mod inspector;
mod levels;
mod nodes;
mod panels;
mod play;
use xrack_ecs::{FieldEdit, Fields, ListEdit, Registry};
mod project;
pub use project::{cook, create as create_project, install, merge};
mod watch;
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
};
use studio_ui::{Entry, Marker, Studio};
use xrack_game::view::OrbitRig;
use xrack_game::{
    map::{History, MapFile, WorldMap},
    terrain::Surface,
};
use xrack_runtime::{Color, MeshAsset3D, SceneScope};

fn invalid(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, s)
}
fn starter() -> io::Result<WorldMap> {
    let mut map = WorldMap::new([32, 20], [32, 32])?;
    let root = map.place("camp", [292, 270])?;
    let oak = map.place("oak", [356, 242])?;
    let gate = map.place("gate", [368, 338])?;
    map.reparent(oak, Some(root))?;
    map.reparent(gate, Some(root))?;
    for at in [
        [618, 145],
        [659, 172],
        [710, 134],
        [738, 188],
        [564, 429],
        [605, 470],
    ] {
        map.place("oak", at)?;
    }
    map.place("goal", [752, 364])?;
    let spawn = map.place("spawn", [150, 355])?;
    inspector::Inspector::new(play::registry()?)?.update(
        &mut map,
        spawn,
        "Motion",
        Some(FieldEdit::Set("speed", "2")),
    )?;
    Ok(map)
}
struct Editor {
    levels: levels::Levels,
    panels: panels::Panels,
    file: MapFile,
    peer: Option<xrack_game::collaboration::Collaborator>,
    offline: bool,
    asset_cache: Option<tempfile::TempDir>,
    reload: Option<online::Reload>,
    watch: Option<watch::Watch>,
    doc: History<WorldMap>,
    assets: BTreeMap<String, MeshAsset3D>,
    sources: xrack_assets::AssetDatabase,
    palette: Vec<String>,
    selected: Option<u32>,
    brush: Option<usize>,
    linking: bool,
    page: usize,
    asset_page: usize,
    preview: bool,
    confirm: bool,
    session: Option<play::Session>,
    properties: bool,
    catalog: bool,
    result_page: usize,
    multiple: bool,
    selected_set: std::collections::BTreeSet<u32>,
    clipboard: Option<(String, Fields)>,
    placing: bool,
    inspector: inspector::Inspector,
    tool: u8,
    camera: OrbitRig,
    camera_drag: Option<OrbitRig>,
    drag: Option<(u32, WorldMap)>,
    colliders: bool,
    districts: bool,
    road_start: Option<u32>,
}
fn dimensions(map: &WorldMap) -> (f64, f64, f64) {
    let [w, h] = map.extent().unwrap_or([1, 1]).map(f64::from);
    let scale = (w / 36.).max(h / 24.);
    (w, h, scale)
}
fn project(map: &WorldMap, [x, y]: [f64; 2]) -> io::Result<[u32; 2]> {
    let (w, h, scale) = dimensions(map);
    let px = ((x - 360.) / 20. * scale + w / 2.).round();
    let py = ((y - 240.) / 20. * scale + h / 2.).round();
    if !(0.0..w).contains(&px) || !(0.0..h).contains(&py) {
        return Err(invalid("位置超出地图"));
    }
    Ok([px as u32, py as u32])
}
fn terrain_mesh(map: &WorldMap) -> io::Result<MeshAsset3D> {
    if let Some(t) = &map.scene.terrain {
        // Bake a stable albedo at load time. Sample the terrain surface IDs
        // directly so elevation and material edits stay in the same domain.
        let [cols, rows] = t.size();
        let width = (cols * 8).min(1024);
        let height = (rows * 8).min(1024);
        let mut bytes = Vec::with_capacity(width * height * 4);
        let noise = |x: usize, z: usize| {
            let mut seed =
                (x as u32).wrapping_mul(0x7feb352d) ^ (z as u32).wrapping_mul(0x846ca68b);
            seed = (seed ^ (seed >> 16)).wrapping_mul(0x85ebca6b);
            (seed >> 24) as f32 / 255. - 0.5
        };
        for z in 0..height {
            for x in 0..width {
                let col = x * cols / width;
                let row = z * rows / height;
                let material = t.surfaces()[row * cols + col];
                let color: [f32; 3] = match material {
                    Surface::Grass => [42., 73., 65.],
                    Surface::Water => [17., 68., 104.],
                    Surface::Bridge => [157., 128., 74.],
                    Surface::Road => [100., 143., 137.],
                    Surface::Earth => [69., 83., 87.],
                    Surface::Rock => [46., 57., 68.],
                };
                let px = x + if (z / 22).is_multiple_of(2) { 17 } else { 0 };
                let tile = if matches!(material, Surface::Earth | Surface::Rock) {
                    if px % 34 == 0 || z % 22 == 0 {
                        -0.23
                    } else {
                        0.19 * noise(px / 34, z / 22)
                    }
                } else {
                    0.13 * noise(col, row)
                };
                let light = 1. + tile + 0.11 * noise(x, z) + 0.08 * noise(x / 4, z / 4);
                bytes.extend(color.map(|v| (light * v) as u8));
                bytes.push(255);
            }
        }
        t.textured_mesh([width as u32, height as u32], bytes)
    } else {
        Ok(MeshAsset3D::default())
    }
}
fn drag_object(
    inspector: &inspector::Inspector,
    map: &mut WorldMap,
    tool: Option<u8>,
    camera: OrbitRig,
    target: u32,
    a: [f64; 2],
    b: [f64; 2],
) -> io::Result<()> {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    if dx.hypot(dy) < 3. {
        return Ok(());
    }
    if let Some(mode @ (1 | 2)) = tool {
        let current = play::appearance(map, target);
        if mode == 1 && dy.abs() >= 3. {
            let pitch = (current.pitch + (dy / 3.).round() as i32).clamp(-180, 180);
            inspector.update(
                map,
                target,
                "Appearance",
                Some(FieldEdit::Set("pitch", &pitch.to_string())),
            )?;
        }
        let (field, n, old) = if mode == 1 {
            (
                "yaw",
                current
                    .yaw
                    .saturating_add((dx / 3.).round() as i32)
                    .clamp(-360, 360),
                current.yaw,
            )
        } else {
            (
                "scale",
                current
                    .scale
                    .saturating_add((dx / 2.).round() as i32)
                    .clamp(25, 300),
                current.scale,
            )
        };
        if n == old {
            return Ok(());
        }
        return inspector.update(
            map,
            target,
            "Appearance",
            Some(FieldEdit::Set(field, &n.to_string())),
        );
    }
    let delta = if tool.is_some() {
        let k = dimensions(map).2;
        let mut ground = camera.delta([dx, dy]);
        if let Some(axis @ 5..=7) = tool {
            let which = usize::from(axis - 5);
            let n = camera.along_axis(which, [dx, dy]);
            if which == 1 {
                let delta = n.round() as i32;
                if delta == 0 {
                    return Ok(());
                }
                let mut pending = vec![target];
                while let Some(key) = pending.pop() {
                    pending.extend(
                        map.objects
                            .iter()
                            .filter(|p| map.scene.parent_id(p.id) == Some(key))
                            .map(|p| p.id),
                    );
                    inspector.update(
                        map,
                        key,
                        "Motion",
                        Some(FieldEdit::Adjust("height", delta)),
                    )?;
                }
                return Ok(());
            }
            ground = if which == 0 { [n, 0.] } else { [0., n] };
        }
        ground.map(|v| (v * k).round() as i64)
    } else {
        let start = project(map, a)?;
        let end = project(map, b)?;
        std::array::from_fn(|i| i64::from(end[i]) - i64::from(start[i]))
    };
    map.move_subtree(target, delta)
}
fn route_screen(preview: bool, camera: OrbitRig, [x, y, z]: [f64; 3]) -> [f64; 2] {
    if preview {
        camera.project([x, y, z])
    } else {
        [360. + x * 20., 240. + z * 20.]
    }
}
impl Editor {
    /// Use the committed map for picking throughout a drag. Each preview
    /// is relative to the original press, avoiding accumulated rounding.
    fn edit_route(
        &mut self,
        action: &str,
        start: [f64; 2],
        end: [f64; 2],
    ) -> io::Result<Option<&'static str>> {
        let Some(id) = self.selected else {
            return Ok(None);
        };
        let map = self.doc.current();
        let Some(obj) = map.objects.iter().find(|p| p.id == id) else {
            return Ok(None);
        };
        let [x, y, z] = play::position(map, obj);
        let route = play::patrol(map, id);
        let index = if self.placing {
            if action == "drag" {
                return Ok(Some("点击地面添加路径点"));
            }
            route.as_ref().map_or(0, |r| r.points.len())
        } else {
            let Some(route) = route else { return Ok(None) };
            let Some(i) = route.points.iter().enumerate().rev().find_map(|(i, p)| {
                let [sx, sy] = route_screen(
                    self.preview,
                    self.camera,
                    [x + f64::from(p.x), y, z + f64::from(p.z)],
                );
                ((start[0] - sx).hypot(start[1] - sy) <= 11.).then_some(i)
            }) else {
                return Ok(None);
            };
            if (end[0] - start[0]).hypot(end[1] - start[1]) < 3. {
                if action == "canvas" {
                    self.inspector.select_page(i + 1);
                }
                return Ok(Some("已选择路径点"));
            }
            i
        };
        let [sx, sy] = route_screen(self.preview, self.camera, [x, y, z]);
        let delta = [end[0] - sx, end[1] - sy];
        let [dx, dz] = if self.preview {
            self.camera.delta(delta)
        } else {
            delta.map(|v| v / 20.)
        }
        .map(f64::round);
        let (w, h, scale) = dimensions(map);
        if (x + dx).abs() > w / (2. * scale) || (z + dz).abs() > h / (2. * scale) {
            return Err(invalid("路径点超出地图"));
        }
        let keys = [format!("points[{index}].x"), format!("points[{index}].z")];
        let values = [dx.to_string(), dz.to_string()];
        let mut edits = Vec::new();
        if self.placing {
            if index == 0 {
                edits.push(FieldEdit::Set("points.len", "0"));
            }
            edits.push(FieldEdit::List("points", ListEdit::Insert(index)));
        }
        for i in 0..2 {
            edits.push(FieldEdit::Set(&keys[i], &values[i]));
        }
        let apply = |map: &mut WorldMap| self.inspector.edit_many(map, id, "Patrol", &edits);
        if action == "drag" {
            let mut draft = map.clone();
            apply(&mut draft)?;
            self.drag = Some((id, draft));
            return Ok(Some("松开鼠标应用路径点，拖出视图取消"));
        }
        self.doc.edit(apply)?;
        self.inspector.select_page(index + 1);
        Ok(Some(if self.placing {
            "已添加路径点，可继续点击添加，Esc 结束"
        } else {
            "已移动路径点"
        }))
    }

    fn document(
        path: &Path,
        new: bool,
        registry: &Registry,
    ) -> io::Result<(MapFile, History<WorldMap>)> {
        let mut file = MapFile::new(path);
        let doc = match file.load(|_| Ok(())) {
            Ok(mut map) => {
                let upgraded = map.upgrade_components(registry)?;
                let mut h = History::new(map, 64);
                if upgraded == 0 {
                    h.mark_saved();
                }
                h
            }
            Err(e) if new && e.kind() == io::ErrorKind::NotFound => History::new(starter()?, 64),
            Err(e) => return Err(e),
        };
        Ok((file, doc))
    }
    fn new(path: &Path, imports: &[PathBuf]) -> io::Result<Self> {
        let (sources, assets) = project::import(imports)?;
        Self::from_assets(path, sources, assets)
    }
    fn from_assets(
        path: &Path,
        sources: xrack_assets::AssetDatabase,
        assets: BTreeMap<String, MeshAsset3D>,
    ) -> io::Result<Self> {
        Self::with_registry(path, sources, assets, play::registry()?)
    }
    fn with_registry(
        path: &Path,
        sources: xrack_assets::AssetDatabase,
        assets: BTreeMap<String, MeshAsset3D>,
        registry: Registry,
    ) -> io::Result<Self> {
        let (file, doc) = Self::document(path, true, &registry)?;
        Self::from_document(file, doc, sources, assets, registry)
    }
    fn from_document(
        file: MapFile,
        doc: History<WorldMap>,
        sources: xrack_assets::AssetDatabase,
        assets: BTreeMap<String, MeshAsset3D>,
        registry: Registry,
    ) -> io::Result<Self> {
        let mut inspector = inspector::Inspector::new(registry)?;
        inspector.assets(assets.keys().cloned());
        let mut palette: Vec<_> = assets.keys().cloned().collect();
        for class in ["spawn", "goal", "oak", "camp", "gate"]
            .into_iter()
            .chain(doc.current().objects.iter().map(|o| o.kind.as_str()))
        {
            if !palette.iter().any(|k| k == class) {
                palette.push(class.into());
            }
        }
        let selected = doc.current().objects.first().map(|o| o.id);
        Ok(Self {
            levels: Default::default(),
            panels: Default::default(),
            file,
            peer: None,
            offline: false,
            asset_cache: None,
            reload: None,
            watch: None,
            doc,
            assets,
            sources,
            palette,
            selected,
            brush: None,
            linking: false,
            page: 0,
            asset_page: 0,
            preview: false,
            confirm: false,
            properties: false,
            catalog: false,
            result_page: 0,
            multiple: false,
            selected_set: Default::default(),
            clipboard: None,
            placing: false,
            inspector,
            tool: 0,
            camera: Default::default(),
            camera_drag: None,
            drag: None,
            colliders: false,
            road_start: None,
            districts: false,
            session: None,
        })
    }
    fn targets(&self, id: u32) -> Vec<u32> {
        if self.multiple && self.selected_set.contains(&id) {
            self.selected_set.iter().copied().collect()
        } else {
            vec![id]
        }
    }
    fn edit_field(&mut self, id: u32, edit: FieldEdit<'_>) -> io::Result<()> {
        if let Some(session) = &mut self.session {
            return session.edit(&self.inspector, id, edit);
        }
        let ids = self.targets(id);
        self.doc.edit(|map| {
            for id in ids {
                self.inspector
                    .update(map, id, self.inspector.name(), Some(edit))?;
            }
            Ok::<_, io::Error>(())
        })?;
        Ok(())
    }
    fn pick_handle(&self, at: [f64; 2]) -> Option<(u32, u8)> {
        if self.tool != 0 || !self.preview || self.linking {
            return None;
        }
        let id = self.selected?;
        let map = self.doc.current();
        let obj = map.objects.iter().find(|p| p.id == id)?;
        let center = self.camera.project(play::position(map, obj));
        (0..3).find_map(|i| {
            let tip = self.camera.handle(i);
            ((at[0] - center[0] - tip[0]).hypot(at[1] - center[1] - tip[1]) <= 9.)
                .then_some((id, 5 + i as u8))
        })
    }
    fn handle(&mut self, action: &str, a: [f64; 2], b: [f64; 2]) -> io::Result<&'static str> {
        if self.peer.is_some() {
            if action == "save" {
                self.file.save(self.doc.current())?;
                return Ok("已保存本地副本，共享地图由服务端自动保存");
            }
            if matches!(
                action,
                "watch"
                    | "load"
                    | "open-scene"
                    | "new-scene"
                    | "duplicate-scene"
                    | "scene-change"
                    | "restore-game"
                    | "save-game"
            ) {
                return Err(invalid("协作中仅编辑当前共享地图"));
            }
        }
        self.drag = None;
        self.camera_drag = None;
        if !matches!(
            action,
            "select" | "canvas" | "road" | "tick" | "watch" | "drag"
        ) {
            self.road_start = None;
        }
        if self.preview
            && self.session.is_none()
            && matches!(action, "canvas" | "drag")
            && matches!(self.tool, 3 | 4)
            && !self.linking
        {
            let mut camera = self.camera;
            let delta = [b[0] - a[0], b[1] - a[1]];
            if self.tool == 3 {
                camera.orbit(delta);
            } else {
                camera.pan(delta);
            }
            if action == "drag" {
                self.camera_drag = Some(camera);
            } else {
                self.camera = camera;
            }
            return Ok("视角已更新");
        }
        if !matches!(action, "canvas" | "drag" | "waypoint" | "cancel-drag") {
            self.placing = false;
        }
        if matches!(action, "canvas" | "drag")
            && self.session.is_none()
            && !self.linking
            && self.brush.is_none()
            && self.road_start.is_none()
            && self.properties
            && self.inspector.name() == "Patrol"
            && let Some(message) = self.edit_route(action, a, b)?
        {
            return Ok(message);
        }
        if action == "drag" && self.preview && self.session.is_none() && !self.linking {
            let (id, tool) = match self.pick_handle(a) {
                Some(v) => v,
                None => (play::pick(self.doc.current(), a, self.camera)?, self.tool),
            };
            let mut draft = self.doc.current().clone();
            drag_object(
                &self.inspector,
                &mut draft,
                Some(tool),
                self.camera,
                id,
                a,
                b,
            )?;
            self.drag = Some((id, draft));
            return Ok("松开鼠标应用变换，拖出视图取消");
        }
        if matches!(action, "drag" | "cancel-drag") {
            return Ok("草稿未变更");
        }
        let confirm = std::mem::take(&mut self.confirm);
        let key = a[0] as u32;
        if action.starts_with("graph-") {
            return self.graph_action(action, a, b);
        }
        match action {
            "render-graph" | "render-node" | "panel" | "close-panel" | "scene-page"
            | "open-scene" | "browse-asset" | "bind-asset" | "logic-view" | "animation-view"
            | "tune" | "rule" | "condition" | "task" | "enable-rule" | "add-rule"
            | "raise-rule" | "lower-rule" | "remove-rule" => {
                return self.panel_action(action, a);
            }
            "rule-page" => {
                let count = self
                    .selected
                    .and_then(|id| {
                        play::read::<xrack_game::brain::Brain>(self.doc.current(), id, "Brain")
                    })
                    .map_or(0, |b| b.rules.len());
                let pages = count.div_ceil(4).max(1);
                self.panels.rule = ((self.panels.rule / 4) as i64 + a[0] as i64)
                    .rem_euclid(pages as i64) as usize
                    * 4;
                return Ok("已切换规则页");
            }
            "scene-change" => {
                let index = self.levels.catalog.next(self.levels.index, a[0] as i32);
                self.switch_level(index)?;
                return Ok("已切换场景，试玩从新场景的第一帧开始");
            }
            "new-scene" | "duplicate-scene" if self.session.is_none() => {
                self.add_level(action == "duplicate-scene")?;
                return Ok("已新建场景，保存后写入项目或用导出项目保存全部场景");
            }
            "start-scene" if self.session.is_none() => {
                self.levels.catalog.set_entry(self.levels.index)?;
                return Ok("已设置启动场景，保存或导出项目后生效");
            }
            "bundle" if self.session.is_none() => {
                let dest = project::destination(self.file.path(), "desktop")?;
                project::bundle(self, &dest)?;
                return Ok("已在地图旁构建独立桌面播放器");
            }
            "catalog" => {
                self.properties = true;
                self.catalog = !self.catalog;
                self.result_page = 0;
                return Ok("按组件名或属性名搜索，◆ 表示已挂载");
            }
            "search" => {
                self.result_page = 0;
                return Ok("已筛选组件");
            }
            "results-prev" => {
                self.result_page = self.result_page.saturating_sub(1);
                return Ok("上一页");
            }
            "results-next" => {
                self.result_page += 1;
                return Ok("下一页");
            }
            "pick-component" => {
                self.inspector.choose(key as usize)?;
                self.catalog = false;
                self.properties = true;
                return Ok("已选择组件");
            }
            "restore-game" => {
                let restored = play::Session::load(
                    self.doc.current(),
                    self.inspector.registry(),
                    &self.file.path().with_extension("xrsave"),
                )?;
                self.inspector.validate(&restored.scene)?;
                if self.selected.is_none_or(|k| restored.entity(k).is_none()) {
                    self.selected = restored.scene.objects.first().map(|p| p.id);
                    self.page = 0;
                }
                self.session = Some(restored);
                self.panels.mode = 0;
                self.multiple = false;
                self.selected_set.clear();
                self.brush = None;
                self.linking = false;
                return Ok("已恢复存档，暂停中");
            }
            _ => {}
        }
        if let Some(session) = &mut self.session {
            match action {
                "ally" => {
                    let key = session
                        .hero()
                        .and_then(|e| {
                            session
                                .runtime
                                .app
                                .world
                                .get::<xrack_game::map::Placement>(e)
                        })
                        .ok_or_else(|| invalid("缺少玩家角色"))?
                        .id;
                    if session
                        .runtime
                        .app
                        .world
                        .query::<xrack_game::spawn::Spawned>()
                        .filter(|(_, s)| s.prototype == key)
                        .count()
                        >= 63
                    {
                        return Err(invalid("编队已满"));
                    }
                    let id = session.spawn(self.inspector.registry(), key)?;
                    self.selected = Some(id);
                    return Ok("已生成玩家副本，点击地面下达编队移动指令");
                }
                "spawn" => {
                    let source = self.selected.ok_or_else(|| invalid("请选择原型对象"))?;
                    let key = session.spawn(self.inspector.registry(), source)?;
                    self.selected = Some(key);
                    self.page = session
                        .scene
                        .hierarchy()
                        .iter()
                        .position(|r| r.0 == key)
                        .unwrap_or(0)
                        / 15;
                    return Ok("已生成新实例，回收后不再参与模拟");
                }
                "retire" => {
                    let key = self.selected.ok_or_else(|| invalid("请先选择对象"))?;
                    self.selected = Some(session.retire(self.inspector.registry(), key)?);
                    self.page = session
                        .scene
                        .hierarchy()
                        .iter()
                        .position(|r| Some(r.0) == self.selected)
                        .unwrap_or(0)
                        / 15;
                    return Ok("实例已回收");
                }
                "cast" => {
                    session.cast()?;
                    return Ok("技能将在下一模拟步执行");
                }
                "reload-logic" => {
                    if self.doc.dirty() {
                        return Err(invalid("请先保存或撤销草稿修改"));
                    }
                    let (file, doc) =
                        Self::document(self.file.path(), false, self.inspector.registry())?;
                    self.inspector.validate(doc.current())?;
                    session.reload_logic(
                        self.doc.current(),
                        doc.current(),
                        self.inspector.registry(),
                    )?;
                    self.file = file;
                    self.doc = doc;
                    if let Some(watch) = &mut self.watch {
                        watch.saved(self.file.path());
                    }
                    return Ok("已刷新逻辑，保留当前进度和运行实体");
                }
                "save-game" => {
                    session.save(
                        self.doc.current(),
                        &self.file.path().with_extension("xrsave"),
                    )?;
                    return Ok("已在地图旁保存 .xrsave 进度");
                }
                "live" => {
                    session.live = !session.live;
                    self.properties = true;
                    if session.live {
                        session.runtime.app.pause(true);
                    }
                    return Ok(if session.live {
                        "正在调试运行世界，改动不会写回草稿"
                    } else {
                        "已退出实时调试"
                    });
                }
                "adjust" if session.live => {
                    let id = self.selected.ok_or_else(|| invalid("请先选择对象"))?;
                    let path = self.inspector.field(key as usize)?;
                    session.edit(
                        &self.inspector,
                        id,
                        FieldEdit::Adjust(&path, if a[1] < 0. { -1 } else { 1 }),
                    )?;
                    return Ok("已更新运行世界");
                }
                "cancel" | "stop" => {
                    self.session = None;
                    if self
                        .selected
                        .is_some_and(|id| !self.doc.current().objects.iter().any(|p| p.id == id))
                    {
                        self.selected = self.doc.current().objects.first().map(|p| p.id);
                        self.page = 0;
                    }
                    return Ok("试玩已停止，草稿保持不变");
                }
                "canvas" => {
                    session.direct(self.doc.current(), self.preview.then_some(self.camera), b)?;
                    return Ok("已设置移动目标");
                }
                "restart" => {
                    self.session = Some(play::Session::start(
                        self.doc.current(),
                        self.inspector.registry(),
                    )?);
                    self.panels.mode = 0;
                    return Ok("已重新试玩");
                }
                "pause" => {
                    session.runtime.app.pause(!session.runtime.app.paused());
                    if !session.runtime.app.paused() {
                        session.live = false;
                    }
                    return Ok(if session.runtime.app.paused() {
                        "已暂停，可以逐帧检查"
                    } else {
                        "继续运行"
                    });
                }
                "tick" | "step" => {
                    if action == "step" {
                        session.runtime.app.pause(true);
                    } else if session.runtime.app.paused() {
                        return Ok("已暂停");
                    }
                    if let Err(e) = session.step() {
                        session.runtime.app.pause(true);
                        return Err(io::Error::other(e));
                    }
                    return Ok("点击地面移动 spawn  ·  P 暂停  ·  R 重新试玩  ·  Esc 返回草稿");
                }
                "model" | "flat" | "select" | "properties" | "next" | "prev" | "component"
                | "field-page" | "colliders" => {}
                _ => return Err(invalid("停止试玩后可以编辑草稿")),
            }
        }
        match action {
            "multi" => {
                self.multiple = !self.multiple;
                self.selected_set.clear();
                if self.multiple
                    && let Some(id) = self.selected
                {
                    self.selected_set.insert(id);
                }
                return Ok("多选用于批量修改组件，层级与变换操作只影响主选对象");
            }
            "watch" => {
                self.watch = if self.watch.is_some() {
                    None
                } else {
                    Some(watch::Watch::new(self.file.path(), &self.sources))
                };
                return Ok(if self.watch.is_some() {
                    "热重载已开启，地图有未保存修改时将保留草稿"
                } else {
                    "热重载已关闭"
                });
            }
            "refresh-assets" => {
                self.assets = project::models(&self.sources)?;
                return Ok("已重新导入模型和材质，草稿保持不变");
            }
            "play" => {
                self.multiple = false;
                self.selected_set.clear();
                self.inspector.validate(self.doc.current())?;
                self.session = Some(play::Session::start(
                    self.doc.current(),
                    self.inspector.registry(),
                )?);
                if let Some(s) = &mut self.session {
                    s.runtime.set_profiling(self.panels.mode == 3);
                }
                self.brush = None;
                self.linking = false;
                return Ok("点击地面移动 spawn  ·  P 暂停  ·  R 重新试玩  ·  Esc 返回草稿");
            }
            "component" => self.inspector.turn(a[0] as i32),
            "field-page" => self.inspector.turn_page(a[0] as i32),
            "colliders" => {
                self.colliders = !self.colliders;
                self.preview = true;
            }
            "zoom" => {
                self.camera.zoom(if a[0] > 0. { 0.8 } else { 1.25 });
            }
            "camera-reset" => {
                self.camera = Default::default();
                self.tool = 0;
            }
            "camera-focus" => {
                let map = self.doc.current();
                let p = map
                    .objects
                    .iter()
                    .find(|o| Some(o.id) == self.selected)
                    .ok_or_else(|| invalid("请先选择对象"))?;
                self.camera.focus(play::position(map, p));
                self.tool = 0;
            }
            "tool" => {
                self.tool = key.min(7) as u8;
                self.linking = false;
                self.brush = None;
                return Ok(match self.tool {
                    1 => "水平拖动改变朝向，垂直拖动改变俯仰角",
                    3 => "拖动画布环绕目标",
                    4 => "拖动画布平移相机",
                    5..=7 => "在模型上沿所选世界轴拖动",
                    2 => "在模型上水平拖动以缩放，每 2 像素为 1%",
                    _ => "拖动模型以平移子树",
                });
            }
            "properties" => {
                self.properties = !self.properties;
                self.catalog = false;
            }
            "export" => {
                let output = self.file.path().with_extension("xrgame");
                if output.exists() {
                    return Err(invalid(
                        "导出目录已存在，请移走原包或用 --export 指定新目录",
                    ));
                }
                self.export(&output)?;
                return Ok("已在地图旁生成同名 .xrgame 项目目录，可用 --project 打开");
            }
            "save" => {
                self.save_level()?;
                if let Some(watch) = &mut self.watch {
                    watch.saved(self.file.path());
                }
                self.doc.mark_saved();
                return Ok("已保存 Tiled 地图");
            }
            "load" => {
                if self.doc.dirty() && !confirm {
                    self.confirm = true;
                    return Ok("再次点击重新加载，放弃未保存的修改");
                }
                let (file, h) = Self::document(self.file.path(), false, self.inspector.registry())?;
                self.inspector.validate(h.current())?;
                for point in &h.current().objects {
                    if !self.palette.contains(&point.kind) {
                        self.palette.push(point.kind.clone())
                    }
                }
                if let Some(watch) = &mut self.watch {
                    watch.saved(file.path());
                }
                self.file = file;
                self.doc = h;
                self.page = 0;
                self.selected = None;
            }
            "prev" => {
                self.page = self.page.saturating_sub(1);
                return Ok("上一页");
            }
            "next" => {
                self.page += 1;
                return Ok("下一页");
            }
            "asset-prev" => {
                self.asset_page = self.asset_page.saturating_sub(1);
                return Ok("上一页");
            }
            "asset-next" => {
                self.asset_page += 1;
                return Ok("下一页");
            }
            "districts" => {
                self.districts = !self.districts;
                self.road_start = None;
                return Ok(if self.districts {
                    "显示分区与道路方向"
                } else {
                    "隐藏分区与道路"
                });
            }
            "road" => {
                if self.road_start.take().is_some() {
                    return Ok("已取消连路");
                }
                let id = self.selected.ok_or_else(|| invalid("先选择道路起点"))?;
                self.road_start = Some(id);
                self.linking = false;
                self.brush = None;
                self.multiple = false;
                self.districts = true;
                return Ok("选择终点创建单向车道，Esc 取消");
            }
            "flat" | "model" => {
                self.road_start = None;
                self.preview = action == "model";
            }
            "undo" => {
                self.doc.undo();
            }
            "redo" => {
                self.doc.redo();
            }
            "cancel" => {}
            "asset" => {
                self.brush = Some(key as usize);
                self.preview = false;
                self.linking = false;
                return Ok("点击画布放置，Esc 取消");
            }
            "drop" | "canvas" if action == "drop" || self.brush.is_some() => {
                let index = if action == "drop" {
                    key as usize
                } else {
                    self.brush.ok_or_else(|| invalid("请选择资源"))?
                };
                let at = project(self.doc.current(), b)?;
                let mut id = None;
                self.doc.edit(|map| {
                    id = if let Some(name) = self.palette.get(index) {
                        Some(map.place(name, at)?)
                    } else {
                        map.instantiate(index - self.palette.len(), at)?
                            .first()
                            .copied()
                    };
                    map.validate()
                })?;
                self.preview = false;
                self.selected = id;
            }
            "select" | "canvas" => {
                let target = if action == "select" {
                    key
                } else if self.preview {
                    if let Some((key, _)) = self.pick_handle(a) {
                        key
                    } else {
                        play::pick(self.doc.current(), a, self.camera)?
                    }
                } else {
                    let p = project(self.doc.current(), a)?;
                    let (_, _, scale) = dimensions(self.doc.current());
                    let dist = |o: &xrack_game::map::Placement| {
                        f64::from(o.at[0].abs_diff(p[0])).hypot(f64::from(o.at[1].abs_diff(p[1])))
                    };
                    self.doc
                        .current()
                        .objects
                        .iter()
                        .filter(|o| dist(o) < scale * 0.75)
                        .min_by(|a, b| dist(a).total_cmp(&dist(b)))
                        .ok_or_else(|| invalid("请点选标记中心"))?
                        .id
                };
                if let Some(start) = self.road_start.take() {
                    self.doc.edit(|map| district::link(map, start, target))?;
                    self.selected = Some(target);
                    return Ok("已添加单向车道，可在 Junction 属性中编辑");
                }
                if self.multiple && action == "select" {
                    if !self.selected_set.insert(target) {
                        self.selected_set.remove(&target);
                        self.selected = self.selected_set.last().copied();
                    } else {
                        self.selected = Some(target);
                    }
                    return Ok("已更新多选，可批量编辑组件");
                }
                if self.linking {
                    let id = self.selected.ok_or_else(|| invalid("未选择对象"))?;
                    self.doc.edit(|map| map.reparent(id, Some(target)))?;
                } else {
                    if action == "canvas" && (a[0] - b[0]).hypot(a[1] - b[1]) >= 3. {
                        let tool = self
                            .preview
                            .then(|| self.pick_handle(a).map_or(self.tool, |(_, tool)| tool));
                        self.doc.edit(|map| {
                            drag_object(&self.inspector, map, tool, self.camera, target, a, b)
                        })?;
                    }
                    self.selected = Some(target);
                }
            }
            _ => {
                let id = self.selected.ok_or_else(|| invalid("请先选择对象"))?;
                match action {
                    "reset-field" => {
                        let path = self.inspector.field(key as usize)?;
                        self.doc.edit(|map| self.inspector.reset(map, id, &path))?;
                    }
                    "waypoint" if self.properties && self.inspector.name() == "Patrol" => {
                        self.placing = !self.placing;
                        self.brush = None;
                        self.linking = false;
                        return Ok(if self.placing {
                            "点击地面添加路径点，Esc 结束"
                        } else {
                            "路径编辑结束"
                        });
                    }
                    "drop-point" | "earlier" | "later"
                        if self.properties && self.inspector.name() == "Patrol" =>
                    {
                        let i = self
                            .inspector
                            .page()
                            .checked_sub(1)
                            .ok_or_else(|| invalid("请切换到路径点页"))?;
                        let (edit, next) = match action {
                            "drop-point" => (ListEdit::Remove(i), i),
                            "earlier" if i > 0 => (ListEdit::Move { from: i, to: i - 1 }, i - 1),
                            "later" => (ListEdit::Move { from: i, to: i + 1 }, i + 1),
                            _ => return Err(invalid("已经是第一个点")),
                        };
                        self.doc.edit(|map| {
                            self.inspector.update(
                                map,
                                id,
                                "Patrol",
                                Some(FieldEdit::List("points", edit)),
                            )
                        })?;
                        self.inspector.select_page(next + 1);
                    }
                    "adjust" => {
                        let field = self.inspector.field(key as usize)?;
                        self.edit_field(
                            id,
                            FieldEdit::Adjust(&field, if a[1] < 0. { -1 } else { 1 }),
                        )?;
                    }
                    "toggle-component" => {
                        let ids = self.targets(id);
                        let name = self.inspector.name();
                        let remove = self
                            .doc
                            .current()
                            .scene
                            .components(id)
                            .is_some_and(|d| d.contains_key(name));
                        self.doc.edit(|map| {
                            for key in ids {
                                if map
                                    .scene
                                    .components(key)
                                    .is_some_and(|d| d.contains_key(name))
                                    == remove
                                {
                                    self.inspector.toggle(map, key)?;
                                }
                            }
                            Ok::<_, io::Error>(())
                        })?;
                    }
                    "copy-component" => {
                        let name = self.inspector.name();
                        let data = self
                            .doc
                            .current()
                            .scene
                            .components(id)
                            .and_then(|d| d.get(name))
                            .ok_or_else(|| invalid("没有可复制的组件"))?;
                        self.clipboard = Some((name.into(), data.clone()));
                        return Ok("组件已复制，选择目标后粘贴");
                    }
                    "paste-component" => {
                        let (name, data) = self
                            .clipboard
                            .as_ref()
                            .ok_or_else(|| invalid("请先复制组件"))?;
                        let ids = self.targets(id);
                        let registry = self.inspector.registry();
                        self.doc.edit(|map| {
                            for target in ids {
                                let mut record =
                                    map.scene.components(target).cloned().unwrap_or_default();
                                registry
                                    .attach_data(&mut record, name)
                                    .map_err(io::Error::other)?;
                                record.insert(name.clone(), data.clone());
                                map.set_components(target, record)?;
                            }
                            map.validate_references(registry)
                        })?;
                    }
                    "attach" => {
                        self.linking = true;
                        self.brush = None;
                        return Ok("请点选新的父对象。保留原来的世界坐标。");
                    }
                    "detach" => {
                        self.doc.edit(|map| map.reparent(id, None))?;
                    }
                    "move" => {
                        self.doc
                            .edit(|map| map.move_subtree(id, a.map(|v| v as i64)))?;
                    }
                    "delete" => {
                        self.doc.edit(|map| {
                            map.remove(id);
                            map.validate()
                        })?;
                        self.selected = None;
                    }
                    "prefab" => {
                        self.doc.edit(|map| {
                            let rows = map.hierarchy();
                            let index = rows
                                .iter()
                                .position(|v| v.0 == id)
                                .ok_or_else(|| invalid("对象不存在"))?;
                            let ids = std::iter::once(id)
                                .chain(
                                    rows[index + 1..]
                                        .iter()
                                        .take_while(|row| row.1 > rows[index].1)
                                        .map(|row| row.0),
                                )
                                .collect::<Vec<_>>();
                            map.capture_registered(
                                format!("预制体 {:02}", map.scene.prefabs().len() + 1),
                                &ids,
                                self.inspector.registry(),
                            )?;
                            map.validate()
                        })?;
                        self.asset_page =
                            (self.palette.len() + self.doc.current().scene.prefabs().len() - 1) / 7;
                    }
                    "apply" => {
                        self.doc
                            .edit(|m| m.apply_registered(id, self.inspector.registry()))?;
                    }
                    "revert" => {
                        self.doc.edit(|m| m.reset_instance(id))?;
                    }
                    "unlink" => {
                        self.doc.edit(|m| {
                            if !m.scene.detach(id) {
                                return Err(invalid("当前对象没有关联预制体"));
                            }
                            m.validate()
                        })?;
                    }
                    "copy" => {
                        let mut created = None;
                        self.doc.edit(|map| {
                            let src = map
                                .get_mut(id)
                                .ok_or_else(|| invalid("找不到对象"))?
                                .clone();
                            let delta = map.tile_size[0];
                            let x = if src.at[0] >= delta {
                                src.at[0] - delta
                            } else {
                                src.at[0].saturating_add(delta)
                            };
                            let copy = map.place(&src.kind, [x, src.at[1]])?;
                            map.reparent(copy, map.scene.parent_id(id))?;
                            if let Some(data) = map.scene.components(id).cloned() {
                                map.set_components(copy, data)?;
                            }
                            created = Some(copy);
                            map.validate()
                        })?;
                        self.selected = created;
                    }
                    _ => return Err(invalid("未知操作")),
                }
            }
        }
        self.brush = None;
        self.linking = false;
        if let Some(id) = self.selected {
            let rows = self
                .session
                .as_ref()
                .map_or(self.doc.current(), |s| &s.scene)
                .hierarchy();
            if let Some(i) = rows.iter().position(|r| r.0 == id) {
                self.page = i / 15;
            } else {
                self.selected = None;
            }
        }
        Ok("操作完成")
    }
    fn draw(&mut self, ui: &mut Studio, simulation_only: bool) {
        self.draw_panel(ui);
        let camera = self.camera_drag.unwrap_or(self.camera);
        let [ex, ey, ez] = camera.eye();
        let [cx, cy, cz] = camera.center();
        ui.set_eye_x(ex);
        ui.set_eye_y(ey);
        ui.set_eye_z(ez);
        ui.set_aim_x(cx);
        ui.set_aim_y(cy);
        ui.set_aim_z(cz);
        ui.set_view_height(camera.height());
        ui.set_axes(
            (0..3)
                .map(|i| {
                    let [x, y] = camera.handle(i);
                    studio_ui::AxisArrow {
                        dx: x,
                        dy: y,
                        letter: ["X", "Y", "Z"][i].into(),
                        tint: Color([0xff8975ff, 0x7cf5acff, 0x80bcffff][i]),
                        line: format!("M40 40 L{:.2} {:.2}", 40. + x, 40. + y),
                    }
                })
                .collect(),
        );
        let map = self.session.as_ref().map(|s| &s.scene).unwrap_or_else(|| {
            self.drag
                .as_ref()
                .map_or(self.doc.current(), |(_, draft)| draft)
        });
        if !simulation_only {
            self.selected_set
                .retain(|id| map.objects.iter().any(|o| o.id == *id));
            ui.set_file_name(
                self.file
                    .path()
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .chars()
                    .take(18)
                    .collect(),
            );
            ui.set_multi(self.multiple);
            ui.set_selected_count(self.selected_set.len() as i64);
            ui.set_catalog(self.catalog);
            ui.set_watching(self.watch.is_some());
            ui.set_live(self.session.as_ref().is_some_and(|s| s.live));
            if self.catalog {
                self.inspector
                    .catalog(ui, map, self.selected, &mut self.result_page);
            }
        }
        let (w, h, scale) = dimensions(map);
        if !simulation_only {
            let rows = map.hierarchy();
            let lookup: BTreeMap<_, _> = map.objects.iter().map(|o| (o.id, o)).collect();
            let page_count = rows.len().div_ceil(15).max(1);
            self.page = self.page.min(page_count - 1);
            let books = (self.palette.len() + map.scene.prefabs().len())
                .div_ceil(7)
                .max(1);
            self.asset_page = self.asset_page.min(books - 1);
            ui.set_pages(format!("{} / {}", self.page + 1, page_count));
            ui.set_tools_page(format!("{}/{}", self.asset_page + 1, books));
            ui.set_tree(
                rows.iter()
                    .skip(self.page * 15)
                    .take(15)
                    .enumerate()
                    .map(|(i, &(id, depth))| Entry {
                        key: id as i64,
                        slot: i as i64,
                        label: format!(
                            "{}{}  #{}  {}",
                            "  ".repeat(depth.min(6)),
                            if depth == 0 { "◆" } else { "└" },
                            id,
                            lookup[&id].kind
                        ),
                        chosen: self.selected == Some(id) || self.selected_set.contains(&id),
                    })
                    .collect(),
            );
            ui.set_library(
                self.palette
                    .iter()
                    .chain(map.scene.prefabs().iter().map(|p| &p.name))
                    .enumerate()
                    .skip(self.asset_page * 7)
                    .take(7)
                    .map(|(index, k)| Entry {
                        key: index as i64,
                        slot: (index % 7) as i64,
                        label: format!(
                            "{}   {k}",
                            if index >= self.palette.len() {
                                "◆"
                            } else if self.assets.contains_key(k) {
                                "◈"
                            } else {
                                "◇"
                            }
                        ),
                        chosen: self.brush == Some(index),
                    })
                    .collect(),
            );
            ui.set_span_x(w / scale);
            ui.set_span_z(h / scale);
            ui.set_properties(self.properties);
            ui.set_tool(self.tool.into());
            ui.set_colliders(self.colliders);
            ui.set_districts(self.districts);
            ui.set_connecting(self.road_start.is_some());
            let (cells, roads) = if self.districts && !self.preview && self.session.is_none() {
                district::overlay(map)
            } else {
                Default::default()
            };
            ui.set_cell_lines(cells);
            ui.set_lane_lines(roads);
        }
        ui.set_playing(self.session.is_some());
        ui.set_paused(
            self.session
                .as_ref()
                .is_some_and(|s| s.runtime.app.paused()),
        );
        if let Some(session) = &self.session {
            ui.set_status(format!(
                "{}   /   第 {} 帧   /   50 Hz   /   {} 个刚体",
                if session.runtime.app.paused() {
                    "已暂停"
                } else {
                    "试玩中"
                },
                session.runtime.app.time().tick,
                session.runtime.app.host.body_count()
            ));
        } else {
            ui.set_status(format!(
                "{}×{}  ·  对象 {}  ·  模型 {}",
                w,
                h,
                map.objects.len(),
                self.assets.len()
            ));
        }
        if self.properties {
            if !simulation_only || self.session.as_ref().is_some_and(|s| s.live) {
                self.inspector
                    .show(ui, map, self.selected, self.session.as_ref());
            }
        } else {
            ui.set_inspector(
                self.selected
                    .and_then(|id| map.objects.iter().find(|o| o.id == id))
                    .map(|p| {
                        if let Some([x, y, z]) =
                            self.session.as_ref().and_then(|s| s.position(p.id))
                        {
                            return format!(
                                "#{}   {}\nX {x:.2}     Z {z:.2}\nY {y:.2}",
                                p.id, p.kind
                            );
                        }
                        format!(
                            "#{}   {}\nX {}    Z {}\n父级  {}",
                            p.id,
                            p.kind,
                            p.at[0],
                            p.at[1],
                            map.scene
                                .parent_id(p.id)
                                .map_or("根".into(), |v| format!("#{v}"))
                        )
                    })
                    .unwrap_or_else(|| "未选择对象".into()),
            );
        }
        if !simulation_only || self.session.is_none() {
            ui.set_placing(self.placing);
            let mut path = String::new();
            let mut knots = Vec::new();
            if self.properties
                && self.inspector.name() == "Patrol"
                && self.session.is_none()
                && let Some(obj) = self
                    .selected
                    .and_then(|id| map.objects.iter().find(|p| p.id == id))
                && let Some(patrol) = play::patrol(map, obj.id)
            {
                use std::fmt::Write;
                let [x, y, z] = play::position(map, obj);
                let project = |x, z| route_screen(self.preview, self.camera, [x, y, z]);
                let [sx, sy] = project(x, z);
                let _ = write!(path, "M{sx:.2} {sy:.2}");
                for (i, p) in patrol.points.iter().enumerate() {
                    let [px, py] = project(x + f64::from(p.x), z + f64::from(p.z));
                    let _ = write!(path, " L{px:.2} {py:.2}");
                    knots.push(studio_ui::Knot {
                        x: px,
                        y: py,
                        label: (i + 1).to_string(),
                        active: self.inspector.page() == i + 1,
                    });
                }
                if patrol.closed() {
                    path.push_str(" Z");
                }
            }
            ui.set_route_path(path);
            ui.set_knots(knots);
        }
        ui.set_dirty(self.doc.dirty() || self.levels.imported);
        self.sync_label(ui);
        ui.set_linking(self.linking);
        ui.set_preview(self.preview);
        let origin = self
            .selected
            .and_then(|id| map.objects.iter().find(|o| o.id == id))
            .map(|p| camera.project(play::position(map, p)));
        ui.set_axis_visible(
            origin.is_some() && self.preview && self.session.is_none() && self.tool == 0,
        );
        let [ax, ay] = origin.unwrap_or_default();
        ui.set_axis_x(ax);
        ui.set_axis_y(ay);
        ui.set_points(
            map.objects
                .iter()
                .map(|p| {
                    let [x, alt, z] = self
                        .session
                        .as_ref()
                        .and_then(|s| s.position(p.id))
                        .unwrap_or_else(|| play::position(map, p));
                    let chosen =
                        self.drag.as_ref().map(|(key, _)| *key).or(self.selected) == Some(p.id);
                    let appearance = play::appearance(map, p.id);
                    let size_factor = f64::from(appearance.scale) * 0.01;
                    let seconds = self.session.as_ref().map_or(0., |s| {
                        s.runtime.app.time().tick as f64 * s.runtime.app.time().delta.as_secs_f64()
                    });
                    let yaw =
                        (f64::from(appearance.yaw) + seconds * f64::from(appearance.spin)) % 360.;

                    let collider = play::collider(map, p.id);
                    let radius = collider.map_or(0., |c| c.extent());
                    let visual = play::visual(map, p.id);
                    let tint = if let Some(v) = &visual {
                        u32::from_be_bytes([v.tint[0], v.tint[1], v.tint[2], 255])
                    } else if chosen {
                        0xffce74ff
                    } else {
                        match p.kind.as_str() {
                            "oak" | "wood" => 0x58cf9bff,
                            "spawn" => 0x63beffff,
                            "goal" => 0xfe876eff,
                            _ => 0xb59defff,
                        }
                    };
                    let model_key = visual
                        .as_ref()
                        .and_then(|v| v.model.key())
                        .unwrap_or(&p.kind);
                    let model = self.assets.get(model_key).cloned().unwrap_or_default();
                    let actor = self
                        .session
                        .as_ref()
                        .and_then(|s| Some((&s.runtime.app.world, s.entity(p.id)?)));
                    let vitals = actor.and_then(|(w, e)| w.get::<xrack_game::combat::Vitals>(e));
                    let attrs = actor.and_then(|(w, e)| w.get::<xrack_game::combat::Attributes>(e));
                    let health = vitals.zip(attrs).map_or(-1., |(v, a)| {
                        f64::from(v.health) / f64::from(a.health.max(1))
                    });
                    let sample = actor.and_then(|(w, e)| {
                        let player = w.get::<xrack_game::animation::Player>(e)?;
                        let config = w.get::<xrack_game::animation::Animator>(e)?;
                        Some(player.sample_graph(
                            config,
                            w.get::<xrack_game::graph::MotionGraph>(e),
                            std::time::Duration::from_millis(20),
                        ))
                    });
                    let tint = if vitals.is_some_and(|v| v.hurt > 4) {
                        0xff483dff
                    } else {
                        tint
                    };
                    let bounds = model.bounds();
                    let size = bounds.size();
                    let factor = size_factor
                        * if bounds.valid() {
                            1.5 / size.x.max(size.y).max(size.z).max(0.001)
                        } else {
                            0.8
                        };
                    let [px, py] = camera.project([x, alt, z]);
                    let [hx, hy] = camera.project([x, alt + size_factor * 2.08, z]);
                    let [bx, by] = camera.project([x, alt + radius, z]);
                    let extent = |i: usize| {
                        if collider.is_some_and(|c| c.shape == play::Geometry::Sphere) {
                            camera.pixels_per_unit() * radius
                        } else {
                            (0..3).map(|axis| camera.axis(axis)[i].abs() * radius).sum()
                        }
                    };
                    let rotation = xrack_runtime::Quaternion3D::from_euler(
                        xrack_runtime::scene3d::Vector3D::new(
                            appearance.pitch.into(),
                            yaw,
                            appearance.roll.into(),
                        ),
                    );
                    let offset = rotation.rotate(xrack_runtime::scene3d::Vector3D::new(
                        -bounds.center().x * factor,
                        0.,
                        -bounds.center().z * factor,
                    ));
                    Marker {
                        screen_x: px,
                        screen_y: py,
                        hx,
                        hy,
                        bx,
                        by,
                        bw: extent(0),
                        bh: extent(1),
                        pitch: appearance.pitch.into(),
                        roll: appearance.roll.into(),
                        health,
                        guard: vitals.map_or(0, |v| i64::from(v.shield.amount)),
                        clip: sample.as_ref().map_or("", |p| p.source).to_owned(),
                        clip_time: sample.as_ref().map_or(0., |p| p.source_time),
                        looping: sample.as_ref().is_some_and(|p| p.source_loop),
                        target_clip: sample.as_ref().map_or("", |p| p.target).to_owned(),
                        target_time: sample.as_ref().map_or(0., |p| p.target_time),
                        target_loop: sample.as_ref().is_some_and(|p| p.target_loop),
                        blend: sample.as_ref().map_or(0., |p| p.blend),
                        class_id: match p.kind.as_str() {
                            _ if model.is_loaded() => 0,
                            "oak" | "wood" => 1,
                            "spawn" => 2,
                            "goal" => 3,
                            "camp" => 4,
                            _ => 0,
                        },
                        label: if chosen || map.objects.len() < 35 {
                            p.kind.clone()
                        } else {
                            String::new()
                        },
                        x,
                        z,
                        chosen,
                        tint: Color(tint),
                        file: model.is_loaded(),
                        custom_tint: visual.is_some(),
                        scale: factor,
                        yaw,
                        base_y: alt,
                        size_factor,
                        collider_size: 2. * radius,
                        collider_y: alt + radius,
                        round_body: collider.is_some_and(|c| c.shape == play::Geometry::Sphere),
                        ox: offset.x,
                        oz: offset.z,
                        oy: alt
                            + offset.y
                            + if bounds.valid() {
                                -bounds.min().y * factor
                            } else {
                                factor / 2.
                            },
                        model,
                    }
                })
                .collect(),
        );
    }
    fn set_terrain(&self, ui: &mut Studio) -> io::Result<()> {
        let map = self.doc.current();
        let (w, h, scale) = dimensions(map);
        let mesh = terrain_mesh(map)?;
        if let Some(t) = &map.scene.terrain {
            let [nx, nz] = t.size().map(|n| n as f64 * t.spacing());
            ui.set_ground_x(w / scale / nx);
            ui.set_ground_z(h / scale / nz);
        }
        ui.set_has_terrain(mesh.is_loaded());
        ui.set_terrain(mesh);
        Ok(())
    }
}

pub fn open(path: &Path, imports: &[PathBuf]) -> io::Result<(Studio, SceneScope)> {
    mount(Editor::new(path, imports)?, false)
}

/// Extend the built-in catalog with Rust component types chosen by the host.
pub fn open_with(
    path: &Path,
    imports: &[PathBuf],
    register: impl FnOnce(&mut Registry) -> Result<(), xrack_ecs::EditError>,
) -> io::Result<(Studio, SceneScope)> {
    let mut registry = play::registry()?;
    register(&mut registry).map_err(io::Error::other)?;
    let (sources, assets) = project::import(imports)?;
    mount(
        Editor::with_registry(path, sources, assets, registry)?,
        false,
    )
}
pub fn export(path: &Path, imports: &[PathBuf], output: &Path) -> io::Result<()> {
    Editor::new(path, imports)?.export(output)
}
pub fn build_project(path: &Path, output: &Path, bundle: bool) -> io::Result<()> {
    let editor = project::read(path)?;
    if bundle {
        project::bundle(&editor, output)
    } else {
        editor.export(output)
    }
}
pub fn check_project(directory: &Path, steps: u32) -> io::Result<u64> {
    let editor = project::read(directory)?;
    editor.inspector.validate(editor.doc.current())?;
    for (_, map) in editor.documents() {
        editor.inspector.validate(map)?;
        let mut session = play::Session::start(map, editor.inspector.registry())?;
        for _ in 0..steps {
            session.step().map_err(io::Error::other)?;
        }
    }
    Ok(u64::from(steps))
}

pub fn open_project_with(
    directory: &Path,
    play: bool,
    register: impl FnOnce(&mut Registry) -> Result<(), xrack_ecs::EditError>,
) -> io::Result<(Studio, SceneScope)> {
    let mut registry = play::registry()?;
    register(&mut registry).map_err(io::Error::other)?;
    mount(project::read_with(directory, registry)?, play)
}
pub fn open_project(directory: &Path, play: bool) -> io::Result<(Studio, SceneScope)> {
    mount(project::read(directory)?, play)
}
fn mount(mut editor: Editor, play: bool) -> io::Result<(Studio, SceneScope)> {
    if play {
        editor.preview = true;
        editor.handle("play", [0.; 2], [0.; 2])?;
    }
    let path = editor.file.path();
    let mut ui = Studio::new();
    editor.inspector.bind(&mut ui);
    let mut scope = SceneScope::new();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    ui.set_file_name(if name.chars().count() > 17 {
        format!("{}…", name.chars().take(16).collect::<String>())
    } else {
        name.into_owned()
    });
    ui.set_notice(
        if play {
            "点击地面移动 spawn  ·  P 暂停  ·  R 重新试玩  ·  Esc 返回草稿"
        } else {
            "选择资源放置，或在 3D 视图拖动模型。在组件面板中调整运动、外观和碰撞体。"
        }
        .into(),
    );
    editor.set_terrain(&mut ui)?;
    editor.draw(&mut ui, false);
    let editor = std::rc::Rc::new(std::cell::RefCell::new(editor));
    let importer = editor.clone();
    scope.keep(
        ui.import_models()
            .connect_component(ui.as_weak(), move |ui, paths| {
                if ui.get_player() {
                    return;
                }
                let mut state = importer.borrow_mut();
                let result = state.import_files(paths.iter().map(PathBuf::from).collect());
                state.draw(ui, false);
                ui.set_failed(result.is_err());
                ui.set_notice(
                    result
                        .map(|_| {
                            "已导入模型。保存项目或从独立地图导出项目后保留资源依赖".to_string()
                        })
                        .unwrap_or_else(|e| e.to_string()),
                );
            }),
    );
    let editing = editor.clone();
    scope.keep(ui.commit_field().connect_component(
        ui.as_weak(),
        move |ui, (object, component, key, text)| {
            let mut state = editing.borrow_mut();
            let id = *object as u32;
            if ui.get_player()
                || state.session.as_ref().is_some_and(|s| !s.live)
                || state.selected != Some(id)
                || state.inspector.name() != component
            {
                return;
            }
            let result = state.edit_field(id, FieldEdit::Set(key, text));
            state.draw(ui, false);
            ui.set_failed(result.is_err());
            ui.set_notice(
                result
                    .map(|_| "属性已更新".to_string())
                    .unwrap_or_else(|e| e.to_string()),
            );
        },
    ));
    scope.keep(
        ui.issue()
            .connect_component(ui.as_weak(), move |ui, (action, a, b, c, d)| {
                if ui.get_player()
                    && !matches!(
                        action.as_str(),
                        "tick"
                            | "pause"
                            | "restart"
                            | "canvas"
                            | "save-game"
                            | "restore-game"
                            | "scene-change"
                            | "ally"
                            | "cast"
                    )
                {
                    return;
                }
                let mut editor = editor.borrow_mut();
                if action == "sync-tick" || action == "accept-remote" {
                    if action == "sync-tick" {
                        if let Err(e) = editor.cursor([*a, *b], *c > 0.) {
                            editor.offline = true;
                            editor.sync_label(ui);
                            ui.set_failed(true);
                            ui.set_notice(e.to_string());
                            return;
                        }
                    }
                    let event = editor.sync_tick(ui, action == "accept-remote");
                    editor.show_peers(ui);
                    match event {
                        Ok(None) => return,
                        Ok(Some(message)) => {
                            editor.draw(ui, false);
                            ui.set_notice(message);
                            ui.set_failed(false);
                        }
                        Err(e) => {
                            editor.sync_label(ui);
                            ui.set_failed(true);
                            ui.set_notice(e.to_string());
                        }
                    }
                    return;
                }
                if action == "watch-tick" {
                    match editor.changed_files() {
                        Ok(None) => return,
                        Ok(Some(message)) => {
                            editor.draw(ui, false);
                            let outcome = editor.set_terrain(ui);
                            ui.set_failed(outcome.is_err());
                            ui.set_notice(
                                outcome
                                    .map(|_| message.to_string())
                                    .unwrap_or_else(|e| e.to_string()),
                            );
                        }
                        Err(e) => {
                            ui.set_failed(true);
                            ui.set_notice(format!("热重载失败 · {e}"));
                        }
                    }
                    return;
                }
                let result = editor
                    .handle(action, [*a, *b], [*c, *d])
                    .and_then(|message| {
                        if matches!(
                            action.as_str(),
                            "load"
                                | "open-scene"
                                | "scene-change"
                                | "new-scene"
                                | "duplicate-scene"
                        ) {
                            editor.set_terrain(ui)?;
                        }
                        Ok(message)
                    });
                editor.draw(
                    ui,
                    matches!(action.as_str(), "tick" | "step" | "drag" | "cancel-drag"),
                );
                if action != "tick" || result.is_err() || !ui.get_failed() {
                    ui.set_failed(result.is_err());
                    ui.set_notice(result.map(String::from).unwrap_or_else(|e| e.to_string()));
                }
            }),
    );
    Ok((ui, scope))
}
