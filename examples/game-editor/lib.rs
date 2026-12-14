//! A generic point-scene editor. Mesh paths come only from the host's asset list.
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
};
use studio_ui::{Entry, Marker, Studio};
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
    map.place("spawn", [150, 355])?;
    Ok(map)
}
struct Editor {
    file: MapFile,
    doc: History<WorldMap>,
    assets: BTreeMap<String, MeshAsset3D>,
    palette: Vec<String>,
    selected: Option<u32>,
    brush: Option<usize>,
    linking: bool,
    page: usize,
    asset_page: usize,
    preview: bool,
    confirm: bool,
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
        t.mesh(|_, mat| match mat {
            Surface::Grass => [0.15, 0.35, 0.20],
            Surface::Water => [0.04, 0.20, 0.43],
            Surface::Bridge => [0.55, 0.30, 0.09],
            Surface::Earth => [0.38, 0.16, 0.07],
            Surface::Road => [0.56, 0.40, 0.20],
            Surface::Rock => [0.3, 0.3, 0.38],
        })
    } else {
        Ok(MeshAsset3D::default())
    }
}
impl Editor {
    fn new(path: &Path, imports: &[PathBuf]) -> io::Result<Self> {
        let mut file = MapFile::new(path);
        let doc = match file.load(|_| Ok(())) {
            Ok(map) => {
                let mut h = History::new(map, 64);
                h.mark_saved();
                h
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => History::new(starter()?, 64),
            Err(e) => return Err(e),
        };
        let mut assets = BTreeMap::new();
        for path in imports {
            let key = path
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or_else(|| invalid("无效资源名"))?;
            if key.len() > 96 || assets.contains_key(key) {
                return Err(invalid("模型文件名过长或重复"));
            }
            let loaded = xrack_scene_import::load_mesh_file(path, Default::default())
                .map_err(io::Error::other)?;
            assets.insert(key.to_owned(), loaded.asset);
        }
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
            file,
            doc,
            assets,
            palette,
            selected,
            brush: None,
            linking: false,
            page: 0,
            asset_page: 0,
            preview: false,
            confirm: false,
        })
    }
    fn handle(&mut self, action: &str, a: [f64; 2], b: [f64; 2]) -> io::Result<&'static str> {
        let confirm = std::mem::take(&mut self.confirm);
        let key = a[0] as u32;
        match action {
            "save" => {
                self.file.save(self.doc.current())?;
                self.doc.mark_saved();
                return Ok("已保存 Tiled 地图");
            }
            "load" => {
                if self.doc.dirty() && !confirm {
                    self.confirm = true;
                    return Ok("再次点击重新加载，放弃未保存的修改");
                }
                let mut h = History::new(self.file.load(|_| Ok(()))?, 64);
                for point in &h.current().objects {
                    if !self.palette.contains(&point.kind) {
                        self.palette.push(point.kind.clone())
                    }
                }
                h.mark_saved();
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
            "flat" | "model" => {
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
                if self.linking {
                    let id = self.selected.ok_or_else(|| invalid("未选择对象"))?;
                    self.doc.edit(|map| map.reparent(id, Some(target)))?;
                } else {
                    if action == "canvas" && (a[0] - b[0]).hypot(a[1] - b[1]) >= 3. {
                        let start = project(self.doc.current(), a)?;
                        let end = project(self.doc.current(), b)?;
                        self.doc.edit(|map| {
                            map.move_subtree(
                                target,
                                std::array::from_fn(|i| i64::from(end[i]) - i64::from(start[i])),
                            )
                        })?;
                    }
                    self.selected = Some(target);
                }
            }
            _ => {
                let id = self.selected.ok_or_else(|| invalid("请先选择对象"))?;
                match action {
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
                            map.capture_prefab(
                                format!("预制体 {:02}", map.scene.prefabs().len() + 1),
                                &ids,
                            )?;
                            map.validate()
                        })?;
                        self.asset_page =
                            (self.palette.len() + self.doc.current().scene.prefabs().len() - 1) / 7;
                    }
                    "apply" => {
                        self.doc.edit(|m| m.apply_prefab(id))?;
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
            let rows = self.doc.current().hierarchy();
            if let Some(i) = rows.iter().position(|r| r.0 == id) {
                self.page = i / 15;
            } else {
                self.selected = None;
            }
        }
        Ok("操作完成")
    }
    fn draw(&mut self, ui: &mut Studio) {
        let map = self.doc.current();
        let (w, h, scale) = dimensions(map);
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
                    chosen: self.selected == Some(id),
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
        ui.set_status(format!(
            "{} × {} px    /    {} 个对象    /    {} 个模型",
            w,
            h,
            map.objects.len(),
            self.assets.len()
        ));
        ui.set_inspector(
            self.selected
                .and_then(|id| lookup.get(&id))
                .map(|p| {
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
        ui.set_dirty(self.doc.dirty());
        ui.set_linking(self.linking);
        ui.set_preview(self.preview);
        ui.set_points(
            map.objects
                .iter()
                .map(|p| {
                    let [px, pz] = p.at.map(f64::from);
                    let (x, z) = ((px - w / 2.) / scale, (pz - h / 2.) / scale);
                    let (alt, _, _) = map.scene.terrain.as_ref().map_or((0., 0., 0.), |t| {
                        let [nx, nz] = t.size().map(|n| n as f64 * t.spacing());
                        (
                            t.elevation([(px / w - 0.5) * nx, (pz / h - 0.5) * nz]),
                            nx,
                            nz,
                        )
                    });
                    let chosen = self.selected == Some(p.id);
                    let tint = if chosen {
                        0xffce74ff
                    } else {
                        match p.kind.as_str() {
                            "oak" | "wood" => 0x58cf9bff,
                            "spawn" => 0x63beffff,
                            "goal" => 0xfe876eff,
                            _ => 0xb59defff,
                        }
                    };
                    let model = self.assets.get(&p.kind).cloned().unwrap_or_default();
                    let bounds = model.bounds();
                    let size = bounds.size();
                    let factor = if bounds.valid() {
                        1.5 / size.x.max(size.y).max(size.z).max(0.001)
                    } else {
                        0.8
                    };
                    Marker {
                        class_id: match p.kind.as_str() {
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
                        scale: factor,
                        ox: -bounds.center().x * factor,
                        oz: -bounds.center().z * factor,
                        oy: alt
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
    let mut editor = Editor::new(path, imports)?;
    let mut ui = Studio::new();
    let mut scope = SceneScope::new();
    ui.set_file_name(
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    );
    ui.set_notice("选择资源放置，或打开 3D 预览检查布局".into());
    editor.set_terrain(&mut ui)?;
    editor.draw(&mut ui);
    let editor = std::cell::RefCell::new(editor);
    scope.keep(
        ui.issue()
            .connect_component(ui.as_weak(), move |ui, (action, a, b, c, d)| {
                let mut editor = editor.borrow_mut();
                let result = editor
                    .handle(action, [*a, *b], [*c, *d])
                    .and_then(|message| {
                        if action == "load" {
                            editor.set_terrain(ui)?;
                        }
                        Ok(message)
                    });
                editor.draw(ui);
                ui.set_failed(result.is_err());
                ui.set_notice(result.map(String::from).unwrap_or_else(|e| e.to_string()));
            }),
    );
    Ok((ui, scope))
}
