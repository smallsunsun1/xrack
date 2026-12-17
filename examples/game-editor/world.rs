//! Editing filters are per-tab view state. They never delete map objects
//! or change gameplay simulation. The player uses its own streaming source.
use super::{
    Editor, Studio, WorldMap, dimensions,
    district::{CellRect, Region},
    invalid,
};
use std::{collections::BTreeMap, io};
use xrack_game::{
    foliage::{Brush, Ground, Species, cell},
    partition::{CELL_METERS, Cell},
};
mod cells;
mod stream;
pub(super) use cells::{Resident, eligible};
pub(super) use stream::{Forest, Frame};

pub(super) struct View {
    pub region: Region,
    pub proxies: bool,
    selection: Option<CellRect>,
    radius: i64,
    trace: Vec<[f64; 2]>,
}
impl Default for View {
    fn default() -> Self {
        Self {
            region: Region::All,
            proxies: true,
            selection: None,
            radius: 1,
            trace: Vec::new(),
        }
    }
}
struct Board {
    max: Cell,
    bins: Cell,
    origin: [f64; 2],
    size: f64,
    stride: i64,
}
impl Board {
    fn new(map: &WorldMap) -> Self {
        let max = cell(map.extent().unwrap_or([1, 1]).map(|v| v - 1));
        let stride = (max[0] / 22 + 1).max(max[1] / 12 + 1);
        let bins = max.map(|v| v / stride + 1);
        let size = (662. / bins[0] as f64).min(342. / bins[1] as f64).min(108.);
        Self {
            max,
            bins,
            size,
            stride,
            origin: [
                360. - size * bins[0] as f64 * 0.5,
                235. - size * bins[1] as f64 * 0.5,
            ],
        }
    }
    fn range(&self, lo: Cell, hi: Cell) -> CellRect {
        CellRect {
            min: lo.map(|v| v * self.stride),
            max: std::array::from_fn(|i| ((hi[i] + 1) * self.stride - 1).min(self.max[i])),
        }
    }
    fn hit(&self, a: [f64; 2], b: [f64; 2]) -> io::Result<CellRect> {
        let bin = |at: [f64; 2]| -> io::Result<Cell> {
            let mut key = [0; 2];
            for i in 0..2 {
                let u = (at[i] - self.origin[i]) / self.size;
                if !(0.0..self.bins[i] as f64).contains(&u) {
                    return Err(invalid("请在网格内选择分区"));
                }
                key[i] = u as i64;
            }
            Ok(key)
        };
        let (a, b) = (bin(a)?, bin(b)?);
        Ok(self.range(
            std::array::from_fn(|i| a[i].min(b[i])),
            std::array::from_fn(|i| a[i].max(b[i])),
        ))
    }
}
impl View {
    pub fn take_path(&mut self,first:[f64;2],last:[f64;2])->Vec<[f64;2]>{
        let mut points=std::mem::take(&mut self.trace);
        if points.first()!=Some(&first){points.clear();points.push(first);}
        points.push(last);
        points
    }
    pub fn cancel_trace(&mut self, ui: &mut Studio) {
        self.trace.clear();
        ui.set_paint_trail(String::new());
    }
    pub fn trace(&mut self, ui: &mut Studio, point: [f64; 2], first: bool) {
        use std::fmt::Write;
        if first {
            self.trace.clear();
        }
        if !point.iter().all(|n| n.is_finite())
            || self
                .trace
                .last()
                .is_some_and(|last| (point[0] - last[0]).hypot(point[1] - last[1]) < 4.)
        {
            return;
        }
        if self.trace.len() >= 254 {
            self.trace = self.trace.iter().step_by(2).copied().collect();
        }
        self.trace.push(point);
        let mut path = String::new();
        for (i, [x, y]) in self.trace.iter().enumerate() {
            let _ = write!(path, "{} {x:.1} {y:.1} ", if i == 0 { "M" } else { "L" });
        }
        ui.set_paint_trail(path);
    }
    pub fn overview(&self, ui: &mut Studio, map: &WorldMap, source: Cell, region: Region) {
        let grid = Board::new(map);
        let mut counts = BTreeMap::<Cell, [usize; 2]>::new();
        let bucket = |key: Cell| key.map(|n| n / grid.stride);
        for p in &map.objects {
            counts.entry(bucket(cell(p.at))).or_default()[0] += 1;
        }
        for p in map.scene.foliage.plants().unwrap_or_default() {
            counts.entry(bucket(cell(p.0))).or_default()[1] += 1;
        }
        let mut cells = Vec::new();
        let mut chosen = [0usize; 2];
        for j in 0..grid.bins[1] {
            for i in 0..grid.bins[0] {
                let key = [i, j];
                let rect = grid.range(key, key);
                let [objects, plants] = counts.get(&key).copied().unwrap_or_default();
                let selected = self.selection.is_some_and(|r| r.contains(rect.min));
                if selected {
                    chosen[0] += objects;
                    chosen[1] += plants;
                }
                let caption = if grid.size >= 56. {
                    format!("{objects} / {plants}")
                } else if objects + plants > 0 {
                    (objects + plants).to_string()
                } else {
                    String::new()
                };
                cells.push(studio_ui::RegionTile {
                    x: grid.origin[0] + i as f64 * grid.size,
                    y: grid.origin[1] + j as f64 * grid.size,
                    side: grid.size,
                    heading: format!("{},{}", rect.min[0], rect.min[1]),
                    caption,
                    active: region.includes(rect.min),
                    selected,
                    origin: rect.contains(source),
                    populated: objects > 0,
                    green: plants > 0,
                });
            }
        }
        ui.set_region_tiles(cells);
        ui.set_world_size(format!(
            "{} × {} 分区    ·    {} 个对象    ·    {} 个植被实例",
            grid.max[0] + 1,
            grid.max[1] + 1,
            map.objects.len(),
            map.scene.foliage.len()
        ));
        ui.set_world_selection(self.selection.map_or_else(
            || "拖动框选或点击单个分区".into(),
            |r| {
                format!(
                    "X {}–{}   Z {}–{}     ·     {} 对象   {} 植被",
                    r.min[0], r.max[0], r.min[1], r.max[1], chosen[0], chosen[1]
                )
            },
        ));
        ui.set_world_stride(grid.stride);
        ui.set_world_radius(self.radius);
        ui.set_world_proxies(self.proxies);
        ui.set_world_filter(match region {
            Region::All => 0,
            Region::Only(_) => 1,
            Region::Except(_) => 2,
            Region::Camera(..) => 3,
            Region::Neighbors(_) => 4,
        });
    }
}
impl Editor {
    pub(super) fn world_action(
        &mut self,
        ui: &mut Studio,
        verb: &str,
        a: [f64; 2],
        b: [f64; 2],
    ) -> io::Result<&'static str> {
        if self.session.is_some()
            || self.peer.is_some()
            || !self.preview
            || (!ui.get_landscape() && verb != "world-all")
            || self.panels.mode != 0
        {
            return Err(invalid("请进入本地地形编辑模式"));
        }
        if verb == "paint-foliage" || verb == "world-erase" {
            if ui.get_ground_mode() != 1 {
                return Err(invalid("请打开植被工具"));
            }
            return self.paint_plants(ui, a, b, verb == "world-erase");
        }
        if verb == "world-preview" && ui.get_ground_mode() == 2 {
            if self.pending_import.is_some() {
                return Err(invalid("请等待当前导入完成"));
            }
            self.inspector.validate(self.doc.current())?;
            let mut session = super::play::Session::partition_preview(
                self.doc.current(),
                self.inspector.registry(),
                self.debug_plan(),
            )?;
            session.runtime.set_profiling(self.panels.detached);
            self.session = Some(session);
            self.selected_set.clear();
            self.multiple = false;
            self.brush = None;
            self.linking = false;
            ui.set_landscape(false);
            return Ok("分区试玩中 · 进度保存在临时目录 · Esc 返回草稿");
        }
        if verb == "world-mode" {
            return Ok("地形、植被和分区共用同一张地图");
        }
        if matches!(verb, "world-model" | "world-default") && ui.get_ground_mode() == 1 {
            let species = *Species::ALL
                .get(ui.get_species() as usize)
                .ok_or_else(|| invalid("无效植被类型"))?;
            let current = self.doc.current().scene.foliage_meshes.get(&species);
            let mut keys = self.assets.keys();
            let next = if verb == "world-default" {
                None
            } else {
                if self.assets.is_empty() {
                    return Err(invalid("请先从内容浏览器导入模型"));
                }
                if let Some(key) = current {
                    keys.find(|k| *k == key);
                }
                keys.next().cloned()
            };
            self.doc.edit(|map| {
                if let Some(key) = next {
                    map.scene.foliage_meshes.insert(species, key);
                } else {
                    map.scene.foliage_meshes.remove(&species);
                }
                map.to_tiled().map(|_| ())
            })?;
            return Ok("本场景该种类的全部近景实例已更新");
        }
        if ui.get_ground_mode() != 2 && verb != "world-all" {
            return Err(invalid("请打开世界分区"));
        }
        let source = self.source_cell();
        let selection = self.world_view.selection;
        let selected = || selection.ok_or_else(|| invalid("请先在地图中选择分区"));
        let view = &mut self.world_view;
        let message = match verb {
            "world-select" => {
                view.selection = Some(Board::new(self.doc.current()).hit(a, b)?);
                return Ok("已选择分区，可独显、排除或聚焦");
            }
            "world-only" => {
                view.region = Region::Only(selected()?);
                "仅展开选中的分区"
            }
            "world-exclude" => {
                view.region = Region::Except(selected()?);
                "已排除所选分区，场景数据保持不变"
            }
            "world-all" => {
                view.region = Region::All;
                view.selection = None;
                "全部分区已展开"
            }
            "world-follow" | "world-radius" => {
                if verb == "world-radius" {
                    view.radius = (view.radius + (a[0] as i64).clamp(-1, 1)).clamp(0, 8);
                }
                view.region = Region::Camera(source, view.radius);
                "视口将随相机移动切换分区"
            }
            "world-focus" => {
                let rect = selected()?;
                let (w, h, k) = dimensions(self.doc.current());
                let [x, z] = std::array::from_fn(|i| {
                    let length = [w, h][i];
                    (rect.min[i] as f64 * CELL_METERS
                        + ((rect.max[i] + 1) as f64 * CELL_METERS).min(length)
                        - length)
                        / (2. * k)
                });
                self.camera.focus([x, 0., z]);
                self.deck.center([x, 0., z]);
                return Ok("已将视角对准选区中心");
            }
            "world-proxies" => {
                view.proxies = !view.proxies;
                return Ok("已切换远景代理");
            }
            _ => return Err(invalid("未知分区操作")),
        };
        self.work.isolate = false;
        self.brush = None;
        self.drag = None;
        Ok(message)
    }
    fn paint_plants(
        &mut self,
        ui: &Studio,
        a: [f64; 2],
        b: [f64; 2],
        erase: bool,
    ) -> io::Result<&'static str> {
        let points = self.world_view.take_path(a,b);
        let map = self.doc.current();
        let extent = map.extent().ok_or_else(|| invalid("无效地图"))?;
        let (w, h, k) = dimensions(map);
        let convert = |p| -> io::Result<[u32; 2]> {
            let [x, z] = self.ground_point(p)?;
            let (x, z) = (x * k + w / 2., z * k + h / 2.);
            if !(0.0..w).contains(&x) || !(0.0..h).contains(&z) {
                return Err(invalid("请在地形范围内落笔"));
            }
            Ok([x as u32, z as u32])
        };
        let path=points.into_iter().map(convert).collect::<io::Result<Vec<_>>>()?;
        let region = self.region();
        let species = *Species::ALL
            .get(ui.get_species() as usize)
            .ok_or_else(|| invalid("无效的植被类型"))?;
        let brush = Brush {
            species,
            radius: ui.get_plant_radius().clamp(8, 320) as u32,
            density: ui.get_density().clamp(1, 100) as u8,
            scale: ui.get_plant_scale().clamp(40, 180) as u8,
            seed: ui.get_plant_seed() as u32,
            max_slope: ui.get_max_slope().clamp(0, 90) as u8,
            mirror: ui.get_mirror_brush(),
            erase: erase || ui.get_erasing(),
        };
        let palette=match ui.get_biome(){
            1=>vec![Species::Fir,Species::Oak,Species::Grass],
            2=>vec![Species::Rock,Species::Grass],
            3=>Species::ALL.to_vec(),
            _=>vec![species],
        };
        let height=[ui.get_low_altitude(),ui.get_high_altitude()].map(|h|h.clamp(-32768,32767) as i32);
        let changed = self.doc.edit(|draft| {
            let ground = Ground {
                extent,
                terrain: draft.scene.terrain.as_ref(),
            };
            let n = draft
                .scene
                .foliage
                .paint_palette(ground,&path,brush,&palette,height, |at| region.contains(at))?;
            if n != 0 {
                draft.to_tiled()?;
            }
            Ok::<_, io::Error>(())
        })?;
        Ok(if !changed {
            "没有匹配的位置，请检查地表、密度和分区"
        } else if brush.erase {
            "已擦除所选组合范围内的植被"
        } else {
            "已绘制植被，撤销可恢复整笔"
        })
    }
}
