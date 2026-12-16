//! Local editing UI. Drafts never mutate an active battle, input tape or spectator.
mod studio;
use crate::{
    Ironwood, atlas,
    battle::{Battle, Pos},
    maps::{self, Scenario},
    skirmish::Arena,
};
use std::{io, path::PathBuf};
use xrack_game::map::{History, MapFile, ObjectLayer, Placement, WorldMap};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Tool {
    #[default]
    Move,
    Wood,
    Mine,
    Camp,
    Chest,
    Erase,
    Route,
}
impl Tool {
    fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Move => (
                "选择 / 移动",
                "拖动单位、营地或据点。点击查看详情，主堡位置固定。",
            ),
            Self::Wood => ("林地笔刷", "点击种树，或拖出一排树。林木会遮挡视线和移动。"),
            Self::Mine => ("赤金矿场", "点击放置成对的金矿。双方工匠都能采集。"),
            Self::Camp => ("野怪营地", "点击营地切换一至三级。等级决定守卫和掉落。"),
            Self::Chest => ("补给宝箱", "放置治疗药剂。英雄到达后可用 G 拾取。"),
            Self::Route => (
                "路径检查",
                "点选目标从守望者出发，或拖出起点和终点。按英雄半径检查静态通路。",
            ),
            Self::Erase => ("擦除资源", "拖动移除林木、矿场或宝箱。右键也可擦除。"),
        }
    }
}
fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg)
}
fn location(p: Pos) -> Pos {
    Pos(p.0 / 15. - 30., p.1 / 15. - 18.)
}
fn snap(p: Pos) -> Pos {
    maps::west(Pos((p.0 * 10.).round() / 10., (p.1 * 10.).round() / 10.))
}
fn nearest(map: &WorldMap, p: Pos) -> Option<&Placement> {
    let p = maps::west(p);
    map.objects
        .iter()
        .filter(|o| maps::position(o).dist(p) <= 1.05)
        .min_by(|a, b| {
            maps::position(a)
                .dist(p)
                .total_cmp(&maps::position(b).dist(p))
        })
}

fn edit(map: &mut WorldMap, tool: Tool, start: Pos, end: Pos) -> io::Result<()> {
    let p = snap(end);
    match tool {
        Tool::Route => return Ok(()),
        Tool::Move | Tool::Camp => {
            let id = nearest(map, start)
                .ok_or_else(|| invalid("请选择已有对象"))?
                .id;
            let item = map.get_mut(id).ok_or_else(|| invalid("未选中对象"))?;
            if tool == Tool::Camp {
                let current = maps::tier(&item.kind).ok_or_else(|| invalid("请选择彩色营地点"))?;
                item.kind = maps::CAMPS[(usize::from(current) + 1) % 3].into();
            } else {
                if item.kind == "keep" {
                    return Err(invalid("两座主堡是战场锚点，位置固定"));
                }
                item.at = maps::pixel(p);
            }
        }
        Tool::Wood | Tool::Erase => {
            let n = (start.dist(end) / 1.15).floor() as usize;
            for i in 0..=n {
                let t = if n == 0 { 1. } else { i as f64 / n as f64 };
                let q = snap(Pos(
                    start.0 + (end.0 - start.0) * t,
                    start.1 + (end.1 - start.1) * t,
                ));
                if tool == Tool::Wood {
                    if !map
                        .objects
                        .iter()
                        .any(|o| o.kind == "wood" && maps::position(o).dist(q) < 0.92)
                    {
                        map.place("wood", maps::pixel(q))?;
                    }
                } else {
                    let erased: Vec<_> = map
                        .objects
                        .iter()
                        .filter(|o| {
                            matches!(o.kind.as_str(), "wood" | "mine" | "chest")
                                && maps::position(o).dist(q) <= 0.82
                        })
                        .map(|o| o.id)
                        .collect();
                    for id in erased {
                        map.remove(id);
                    }
                }
            }
        }
        Tool::Mine | Tool::Chest => {
            map.place(
                if tool == Tool::Mine { "mine" } else { "chest" },
                maps::pixel(p),
            )?;
        }
    }
    maps::validate(map)
}

pub struct Workshop {
    file: MapFile,
    preview: xrack_ecs::World,
    studio: studio::Studio,
    backdrop: atlas::Backdrop,
    layer: ObjectLayer,
    draft: Option<History<WorldMap>>,
    tool: Tool,
    selected: Option<u32>,
    grid: bool,
    path: Vec<Pos>,
    reached: bool,
    confirm_load: bool,
    redraw: bool,
    open: bool,
}
impl Default for Workshop {
    fn default() -> Self {
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_default();
        Self::new(MapFile::new(home.join(".xrack").join("ironwood.tmj")))
    }
}
impl Workshop {
    pub fn new(file: MapFile) -> Self {
        Self {
            file,
            preview: xrack_ecs::World::new(),
            studio: Default::default(),
            backdrop: Default::default(),
            layer: ObjectLayer::default(),
            draft: None,
            tool: Tool::Move,
            selected: None,
            grid: false,
            path: Vec::new(),
            reached: false,
            confirm_load: false,
            redraw: true,
            open: false,
        }
    }
    pub fn loaded(file: MapFile, map: WorldMap) -> Self {
        let mut editor = Self::new(file);
        let mut draft = History::new(map, 64);
        draft.mark_saved();
        editor.draft = Some(draft);
        editor
    }
    pub fn open_file(path: PathBuf, arena: Arena) -> io::Result<Self> {
        let mut editor = Self::new(MapFile::new(path));
        let (initial, saved) = match editor.file.load(maps::validate) {
            Ok(map) => (map, true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (maps::template(arena)?, false),
            Err(e) => return Err(e),
        };
        let mut history = History::new(initial, 64);
        if saved {
            history.mark_saved()
        }
        editor.draft = Some(history);
        editor.open = true;
        Ok(editor)
    }
    /// Profile a single isolated tick, without changing editor history,
    /// the suspended match, its RNG or the command tape.
    pub fn sample_systems(&self, game: &Battle) -> io::Result<Battle> {
        let history = self.draft.as_ref().ok_or_else(|| invalid("地图未载入"))?;
        let map = Scenario::new(history.current().clone())?;
        let mut sample =
            Battle::from_layout(game.wilds.seed, Arena::Workshop, game.choice.1, Some(map));
        sample.set_houses(game.lineup);
        sample.simulation.set_profiling(true);
        sample.step();
        Ok(sample)
    }
    pub fn active(&self) -> bool {
        self.open
    }
    pub fn handle(
        &mut self,
        ui: &mut Ironwood,
        game: &mut Battle,
        code: &str,
        a: Pos,
        p: Pos,
    ) -> bool {
        if !self.open && (code != "atelier" || !game.setup || !ui.get_edit_allowed()) {
            return false;
        }
        let result = self.apply(game, &code.to_ascii_lowercase(), a, p);
        ui.set_editing(self.open);
        if self.open {
            let projection = self.draw(ui);
            match projection.and(result) {
                Ok(message) => {
                    ui.set_draft_error(false);
                    ui.set_draft_note(message.into());
                }
                Err(e) => {
                    ui.set_draft_error(true);
                    ui.set_draft_note(e.to_string());
                }
            }
        } else if let Err(e) = result {
            ui.set_hint(e.to_string());
        }
        true
    }
    fn apply(&mut self, game: &mut Battle, code: &str, a: Pos, p: Pos) -> io::Result<&'static str> {
        let confirm = std::mem::take(&mut self.confirm_load);
        if code == "atelier" {
            if self.draft.is_none() {
                let map = if game.choice.0 == Arena::Workshop
                    && let Some(s) = &game.scenario
                {
                    s.map().clone()
                } else {
                    maps::template(game.choice.0)?
                };
                self.draft = Some(History::new(map, 64));
            }
            self.open = true;
            self.redraw = true;
            return Ok("点选或拖动任一侧的对象，另一侧同步调整。右键擦除资源。");
        }
        let history = self.draft.as_mut().ok_or_else(|| invalid("地图未载入"))?;
        self.redraw = true;
        if !matches!(code, "s" | "atlas-save" | "atlas-grid") {
            self.path.clear();
        }
        if code == "atlas-tab" && self.tool == Tool::Route {
            self.tool = Tool::Move;
        }
        if self.studio.accepts(code) {
            self.redraw = self.studio.tab != 1 || code == "atlas-tab";
            return self
                .studio
                .command(history, &mut self.selected, code, a, p, &mut self.redraw);
        }
        match code {
            "escape" | "atelier-back" => {
                self.open = false;
                return Ok("");
            }
            "enter" | "atlas-play" => {
                let scenario = Scenario::new(history.current().clone())?;
                let houses = game.lineup;
                *game = Battle::from_layout(
                    game.wilds.seed,
                    Arena::Workshop,
                    game.choice.1,
                    Some(scenario),
                );
                game.set_houses(houses);
                self.open = false;
                return Ok("");
            }
            "atlas-grid" => {
                self.grid = !self.grid;
                self.redraw = false;
                return Ok("每个网格为 2 × 2 世界单位");
            }
            "atlas-save" | "s" => {
                self.redraw = false;
                maps::validate(history.current())?;
                if let Some(parent) = self
                    .file
                    .path()
                    .parent()
                    .filter(|d| !d.as_os_str().is_empty())
                {
                    std::fs::create_dir_all(parent)?
                }
                if let Err(e) = self.file.save(history.current()) {
                    if e.kind() == io::ErrorKind::AlreadyExists {
                        return Err(invalid(
                            "文件已存在或被外部修改。请先读取地图，草稿仍保留。",
                        ));
                    }
                    return Err(e);
                }
                history.mark_saved();
                return Ok("已保存到 Tiled 地图，可继续编辑或直接试玩。");
            }
            "atlas-load" => {
                if history.dirty() && !confirm {
                    self.confirm_load = true;
                    return Ok("读取会替换未保存草稿。再次点击「读取地图」确认。");
                }
                let map = self.file.load(maps::validate)?;
                self.layer.clear(&mut self.preview);
                *history = History::new(map, 64);
                history.mark_saved();
                self.selected = None;
                return Ok("已载入并检查地图");
            }
            "atlas-reset" => {
                let arena = if game.choice.0 == Arena::Forest {
                    Arena::Forest
                } else {
                    Arena::Ford
                };
                history.edit(|map| {
                    *map = maps::template(arena)?;
                    maps::validate(map)
                })?;
                self.selected = None;
                return Ok("已套用大厅所选模板，可撤销");
            }
            "z" | "atlas-undo" => {
                self.selected = None;
                return Ok(if history.undo() {
                    "已撤销上一步"
                } else {
                    "没有可撤销的操作"
                });
            }
            "y" | "atlas-redo" => {
                self.selected = None;
                return Ok(if history.redo() {
                    "已恢复上一步"
                } else {
                    "没有可重做的操作"
                });
            }
            "atlas-stroke" | "atlas-erase" => {
                if ![a, p]
                    .iter()
                    .all(|v| (0.0..=900.).contains(&v.0) && (0.0..=540.).contains(&v.1))
                {
                    return Err(invalid("画布坐标越界"));
                }
                let (from, to) = (location(a), location(p));
                if self.studio.tab != 0 {
                    return self.studio.paint(
                        history,
                        &mut self.selected,
                        from,
                        to,
                        code == "atlas-erase",
                    );
                }
                let tool = if code == "atlas-erase" {
                    Tool::Erase
                } else {
                    self.tool
                };
                if tool == Tool::Route {
                    self.selected = None;
                    (self.path, self.reached) = maps::probe(history.current(), from, to)?;
                    if !self.reached {
                        return Err(invalid("目标受阻。橙色线路止于最近可达网格。"));
                    }
                    return Ok("通路可达。实战中的移动单位和新建筑可能改变路线。");
                }
                self.selected = nearest(history.current(), from).map(|o| o.id);
                if tool == Tool::Move && from.dist(to) < 0.2 {
                    return Ok(if self.selected.is_some() {
                        "已选中一对对象，拖动可更改位置。"
                    } else {
                        "选择一枚地图标记，或切换右侧笔刷。"
                    });
                }
                let changed = history.edit(|map| edit(map, tool, from, to))?;
                self.selected = nearest(history.current(), to).map(|o| o.id);
                return Ok(if changed {
                    "已更新双岸布局，通行检查通过。"
                } else {
                    "布局未变化"
                });
            }
            _ => {
                self.tool = match code {
                    "atlas-route" => {
                        self.studio.tab = 0;
                        Tool::Route
                    }
                    "atlas-move" => Tool::Move,
                    "atlas-wood" => Tool::Wood,
                    "atlas-mine" => Tool::Mine,
                    "atlas-camp" => Tool::Camp,
                    "atlas-chest" => Tool::Chest,
                    "atlas-delete" => Tool::Erase,
                    _ => return Ok("按 Esc 返回大厅，按 Enter 试玩"),
                };
            }
        }
        self.selected = None;
        Ok(self.tool.labels().1)
    }
    fn draw(&mut self, ui: &mut Ironwood) -> io::Result<()> {
        let Some(history) = &self.draft else {
            return Ok(());
        };
        let map = history.current();
        let highlights = self.studio.publish(map, self.selected, ui);
        if std::mem::take(&mut self.redraw) {
            self.layer.sync(&mut self.preview, map)?;
            ui.set_draft_image(atlas::render(
                &self.preview,
                &highlights,
                map.scene.terrain.as_ref(),
                &mut self.backdrop,
                &self.path,
                self.reached,
            ));
        }
        ui.set_draft_grid(self.grid);
        ui.set_draft_tool(self.tool as i64);
        ui.set_can_undo(history.can_undo());
        ui.set_can_redo(history.can_redo());
        let file = self.file.path();
        let label = if file
            .parent()
            .and_then(|p| p.file_name())
            .is_some_and(|d| d == ".xrack")
        {
            format!(
                "~/.xrack/{}",
                file.file_name().unwrap_or_default().to_string_lossy()
            )
        } else {
            file.display().to_string()
        };
        let short = if label.chars().count() > 42 {
            format!(
                "…{}",
                label
                    .chars()
                    .skip(label.chars().count() - 41)
                    .collect::<String>()
            )
        } else {
            label
        };
        ui.set_draft_name(format!(
            "{}   {}",
            if history.dirty() {
                "草稿"
            } else {
                "已保存"
            },
            short
        ));
        let count = |s: &str| map.objects.iter().filter(|o| o.kind == s).count() * 2;
        ui.set_draft_counts(format!(
            "林木 {}    金矿 {}    营地 8    宝箱 {}",
            count("wood"),
            count("mine"),
            count("chest")
        ));
        let (title, help) = self.tool.labels();
        let detail = map
            .objects
            .iter()
            .find(|o| Some(o.id) == self.selected)
            .map(|o| {
                let p = maps::position(o);
                format!(
                    "#{}   {}    ({:.1}, {:.1})",
                    o.id,
                    maps::label(&o.kind),
                    p.0,
                    p.1
                )
            })
            .unwrap_or_else(|| title.into());
        if self.path.is_empty() {
            ui.set_draft_detail(detail);
        } else {
            let length = self.path.windows(2).map(|w| w[0].dist(w[1])).sum::<f64>();
            ui.set_draft_detail(format!("路径长度    {length:.1} 格"));
        }
        ui.set_draft_help(help.into());
        Ok(())
    }
}
