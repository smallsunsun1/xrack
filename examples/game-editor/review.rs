//! Preview structural changes on checked document copies. A plan belongs to
//! the exact selection, source revision and scene catalog that produced it.
use crate::{Editor, Studio, WorldMap, invalid, play};
use std::io;
use studio_ui::{Entry, ReviewRow};
use xrack_game::authoring::{OverrideKey, PlacementEdit, PrefabOverride};

#[derive(Default)]
pub(super) struct Review {
    mode: i64,
    level: usize,
    selected: Option<u32>,
    targets: Vec<u32>,
    diffs: Vec<PrefabOverride>,
    members: Vec<u32>,
    source: String,
    catalog: Vec<String>,
    stages: Vec<Stage>,
    param: String,
}
struct Stage {
    level: usize,
    before: WorldMap,
    after: WorldMap,
}
fn label(map: &WorldMap, id: u32) -> String {
    let name = map
        .label(id)
        .or_else(|| {
            map.objects
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.kind.as_str())
        })
        .unwrap_or("");
    format!("#{id}   {name}")
}
fn short(text: &str) -> String {
    let s = text.replace(['\n', '\r'], " ");
    if s.is_empty() {
        return "未挂载".into();
    }
    if s.chars().count() > 27 {
        format!("{}…", s.chars().take(26).collect::<String>())
    } else {
        s
    }
}
fn property(key: &OverrideKey) -> String {
    match key {
        OverrideKey::Kind => "对象类型".into(),
        OverrideKey::OffsetX => "相对位置 X".into(),
        OverrideKey::OffsetZ => "相对位置 Z".into(),
        OverrideKey::Component(s) => format!("{s}  ·  整个组件"),
        OverrideKey::Field { component, field } => format!("{component}.{field}"),
    }
}
fn publish(ui: &mut Studio, rows: Vec<ReviewRow>, summary: String) {
    ui.set_review_rows(rows);
    ui.set_review_summary(summary);
}
impl Editor {
    fn review_start(&self, mode: i64) -> Review {
        Review {
            mode,
            level: self.levels.index,
            selected: self.selected,
            targets: self.selected.map_or_else(Vec::new, |id| self.targets(id)),
            catalog: self.levels.catalog.names().to_vec(),
            ..Default::default()
        }
    }
    fn check_draft(&self, map: &WorldMap) -> io::Result<()> {
        map.validate()?;
        map.validate_references(self.inspector.registry())?;
        self.inspector.validate(map)?;
        map.to_tiled()?;
        Ok(())
    }
    fn prefab_review(&mut self, ui: &mut Studio) -> io::Result<&'static str> {
        let id = self.selected.ok_or_else(|| invalid("请先选择预制体实例"))?;
        let map = self.doc.current();
        let group = map
            .scene
            .parent(id)
            .ok_or_else(|| invalid("请先选中实例，或用「创建预制体」关联当前子树"))?;
        let prefab = &map.scene.prefabs()[group.prefab()];
        let count = map
            .scene
            .instances()
            .iter()
            .filter(|g| g.prefab() == group.prefab())
            .count();
        let mut review = self.review_start(1);
        review.members = group.members().to_vec();
        review.diffs = map.prefab_overrides(id)?;
        let rows = review
            .diffs
            .iter()
            .enumerate()
            .map(|(i, row)| ReviewRow {
                slot: i as i64,
                title: label(map, row.member),
                detail: property(&row.key),
                before: short(&row.inherited),
                after: short(&row.local),
            })
            .collect();
        let summary = format!(
            "{}    /    {} 个成员    ·    {} 处覆盖    ·    {} 个实例    ·    嵌套 {} 项",
            prefab.name,
            group.members().len(),
            review.diffs.len(),
            count,
            prefab.nested_count()
        );
        ui.set_review_mode(1);
        ui.set_review_options(
            group
                .members()
                .iter()
                .enumerate()
                .map(|(i, &member)| Entry {
                    slot: i as i64,
                    key: member.into(),
                    label: label(map, member),
                    chosen: review.diffs.iter().any(|r| r.member == member),
                })
                .collect(),
        );
        publish(ui, rows, summary);
        self.panels.review = review;
        Ok("点击成员定位，点击差异行查看完整内容。应用单项时保留其他覆盖。")
    }
    fn prefab_change(
        &mut self,
        ui: &mut Studio,
        action: &str,
        slot: usize,
    ) -> io::Result<&'static str> {
        let id = self.selected.ok_or_else(|| invalid("选择已改变"))?;
        let review = &self.panels.review;
        let current = self.doc.current();
        if current
            .scene
            .parent(id)
            .is_none_or(|g| g.members() != review.members)
            || current.prefab_overrides(id)? != review.diffs
        {
            return Err(invalid("实例已更改，请重新打开差异面板"));
        }
        if action == "review-detail" {
            let row = review
                .diffs
                .get(slot)
                .ok_or_else(|| invalid("请选择一项差异"))?;
            let text = |s: &str| {
                if s.is_empty() {
                    return "未挂载".to_string();
                }
                if matches!(row.key, OverrideKey::Component(_))
                    && let Ok(fields) = serde_json::from_str::<xrack_ecs::Fields>(s)
                {
                    return fields
                        .iter()
                        .map(|(key, value)| format!("{key} = {value}"))
                        .collect::<Vec<_>>()
                        .join("\n");
                }
                s.to_owned()
            };
            ui.set_review_caption(format!(
                "{}   /   {}",
                label(current, row.member),
                property(&row.key)
            ));
            ui.set_review_before(text(&row.inherited));
            ui.set_review_after(text(&row.local));
            ui.set_review_detail(true);
            return Ok("返回列表可单独应用或还原此项");
        }
        if action == "review-member" {
            let &target = review
                .members
                .get(slot)
                .ok_or_else(|| invalid("实例成员已变化"))?;
            let point = current
                .objects
                .iter()
                .find(|p| p.id == target)
                .ok_or_else(|| invalid("成员不存在"))?;
            let at = play::position(current, point);
            self.camera.focus(at);
            self.deck.center(at);
            self.selected = Some(target);
            self.selected_set.clear();
            self.multiple = false;
            self.work.hidden.remove(&target);
            self.work.isolate = false;
            self.preview = true;
            ui.set_review_mode(0);
            self.panels.review = Default::default();
            return Ok("已定位实例成员");
        }
        let mut draft = current.clone();
        let reg = self.inspector.registry();
        match action {
            "review-apply-all" => draft.apply_registered(id, reg)?,
            "review-revert-all" => draft.reset_instance(id)?,
            "review-promote" | "review-reset" => {
                let row = review
                    .diffs
                    .get(slot)
                    .ok_or_else(|| invalid("请选择一项差异"))?;
                draft.resolve_override(row, action == "review-promote", reg)?;
            }
            _ => return Err(invalid("未知预制体操作")),
        }
        self.check_draft(&draft)?;
        draft.instantiate_world(reg)?;
        self.doc.edit(|m| {
            *m = draft;
            Ok::<_, io::Error>(())
        })?;
        self.prefab_review(ui)?;
        Ok("预制体差异已更新，可撤销")
    }

    fn arrangement(&mut self, ui: &mut Studio, op: usize) -> io::Result<&'static str> {
        use PlacementEdit::*;
        let id = self.selected.ok_or_else(|| invalid("请先选择对象"))?;
        let ids = self.targets(id);
        let mut review = self.review_start(2);
        // A failed preview must invalidate the previous Apply button.
        self.panels.review = self.review_start(2);
        ui.set_review_mode(2);
        ui.set_review_ready(false);
        publish(
            ui,
            vec![],
            format!(
                "主选  {}    ·    共 {} 个对象",
                label(self.doc.current(), id),
                ids.len()
            ),
        );
        let param = ui.get_review_param();
        let value = || {
            param
                .trim()
                .parse::<i64>()
                .map_err(|_| invalid("请输入整数"))
        };
        let map = self.doc.current();
        let edit = match op {
            0 => AlignX,
            1 => AlignZ,
            2 => DistributeX,
            3 => DistributeZ,
            4 => QuarterTurn { clockwise: false },
            5 => QuarterTurn { clockwise: true },
            6 => Snap(
                value()?
                    .try_into()
                    .map_err(|_| invalid("网格步长应为正数"))?,
            ),
            7 => ScaleSpacing(
                value()?
                    .try_into()
                    .map_err(|_| invalid("间距比例为 1 至 1000"))?,
            ),
            8 | 9 => {
                let distance = value()?;
                if distance.unsigned_abs() > u64::from(u32::MAX) {
                    return Err(invalid("移动距离过大"));
                }
                let yaw = f64::from(play::appearance(map, id).yaw).to_radians();
                let (sin, cos) = yaw.sin_cos();
                let axis = if op == 8 { [cos, -sin] } else { [sin, cos] };
                Translate(axis.map(|v| (v * distance as f64).round() as i64))
            }
            10 => ParentToActive,
            11 => Unparent,
            _ => return Ok("选择操作后预览变化，确认前不会修改场景"),
        };
        let mut after = map.clone();
        after.arrange(&ids, id, edit)?;
        self.check_draft(&after)?;
        let mut rows = vec![];
        for (p, q) in map.objects.iter().zip(&after.objects) {
            let parents = [map.scene.parent_id(p.id), after.scene.parent_id(q.id)];
            if p.at == q.at && parents[0] == parents[1] {
                continue;
            }
            let target =
                |parent: Option<u32>| parent.map_or_else(|| "场景根".into(), |v| format!("#{v}"));
            let (what, before, next) = if parents[0] != parents[1] {
                ("父级", target(parents[0]), target(parents[1]))
            } else {
                let pos = |[x, z]: [u32; 2]| format!("X {x}   Z {z}");
                ("世界位置", pos(p.at), pos(q.at))
            };
            rows.push(ReviewRow {
                slot: rows.len() as i64,
                title: label(map, p.id),
                detail: what.into(),
                before,
                after: next,
            });
        }
        let summary = format!(
            "主选  {}    ·    选中 {} 个    ·    含子级共 {} 个对象变化",
            label(map, id),
            ids.len(),
            rows.len()
        );
        ui.set_review_ready(!rows.is_empty());
        publish(ui, rows, summary);
        review.param = param;
        review.stages.push(Stage {
            level: self.levels.index,
            before: map.clone(),
            after,
        });
        self.panels.review = review;
        Ok("坐标以地图像素计。父子同时选中时只处理最上层对象，子树保持相对位置。")
    }

    fn replacement(&mut self, ui: &mut Studio, choice: Option<usize>) -> io::Result<&'static str> {
        if self.peer.is_some() || !ui.get_viewing_references() || !ui.get_drawer() {
            return Err(invalid("请在本地引用查看器选择模型"));
        }
        let from = ui.get_content_title();
        if !self.assets.contains_key(&from)
            || self.palette.get(ui.get_content_key() as usize) != Some(&from)
        {
            return Err(invalid("模型选择已变化"));
        }
        let mut review = self.review_start(3);
        review.source = from.clone();
        self.panels.review = self.review_start(3);
        ui.set_review_mode(3);
        ui.set_swap_target(Default::default());
        ui.set_review_ready(false);
        let names = self
            .assets
            .keys()
            .filter(|n| *n != &from)
            .collect::<Vec<_>>();
        if let Some(i) = choice
            && ui.get_review_options().get(i).map(|e| &e.label) != names.get(i).copied()
        {
            return Err(invalid("模型清单已变化，请重新打开"));
        }
        ui.set_review_options(
            names
                .iter()
                .enumerate()
                .map(|(i, s)| Entry {
                    slot: i as i64,
                    key: i as i64,
                    label: (*s).clone(),
                    chosen: Some(i) == choice,
                })
                .collect(),
        );
        publish(ui, vec![], format!("源模型  {from}    ·    选择替换目标"));
        let Some(to) = choice.and_then(|i| names.get(i)) else {
            return Ok(if names.is_empty() {
                "请先导入其他模型"
            } else {
                "选择目标后预览所有引用。在各场景中分别撤销或保存。"
            });
        };
        let mesh = self
            .assets
            .get(*to)
            .ok_or_else(|| invalid("目标模型不可用"))?
            .clone();
        let bounds = mesh.bounds();
        let size = bounds.size();
        let k = if bounds.valid() {
            2.3 / size.x.max(size.y).max(size.z).max(0.001)
        } else {
            1.
        };
        ui.set_swap_target(studio_ui::ContentItem {
            name: to.to_string(),
            mesh,
            kind: 1,
            scale: k,
            ox: -bounds.center().x * k,
            oy: -bounds.center().y * k,
            oz: -bounds.center().z * k,
            ..Default::default()
        });
        let mut rows = vec![];
        for (index, scene) in self.levels.catalog.names().iter().enumerate() {
            if index != self.levels.index && !ui.get_review_all() {
                continue;
            }
            let map = self
                .level_map(index)
                .ok_or_else(|| invalid("场景尚未载入"))?;
            let mut after = map.clone();
            let hits =
                after.replace_model(self.inspector.registry(), ("Visual", "model"), &from, to)?;
            if hits.is_empty() {
                continue;
            }
            self.check_draft(&after)?;
            for (count, kind) in [
                (hits.objects.len(), "场景对象"),
                (hits.parts.len(), "预制体成员"),
                (hits.layers.len(), "植被层"),
            ] {
                if count > 0 {
                    rows.push(ReviewRow {
                        slot: rows.len() as i64,
                        title: scene.clone(),
                        detail: format!("{kind} × {count}"),
                        before: short(&from),
                        after: short(to),
                    });
                }
            }
            review.stages.push(Stage {
                level: index,
                before: map.clone(),
                after,
            });
        }
        review.param = ui.get_review_all().to_string();
        ui.set_review_ready(!rows.is_empty());
        publish(
            ui,
            rows,
            format!(
                "{}   →   {}    ·    涉及 {} 个场景",
                short(&from),
                short(to),
                review.stages.len()
            ),
        );
        self.panels.review = review;
        Ok("替换模型引用、预制体默认值和植被层。保留原资源文件、对象类型与颜色。")
    }

    fn commit_review(&mut self, ui: &mut Studio) -> io::Result<&'static str> {
        let review = &self.panels.review;
        if !ui.get_review_ready() || review.stages.is_empty() {
            return Err(invalid("请先预览变化"));
        }
        if review.mode == 2 && review.param != ui.get_review_param()
            || review.mode == 3
                && (review.param != ui.get_review_all().to_string()
                    || review.source != ui.get_content_title())
        {
            return Err(invalid("参数已改变，请重新预览"));
        }
        if review
            .stages
            .iter()
            .any(|s| self.level_map(s.level) != Some(&s.before))
        {
            return Err(invalid("场景内容已变更，请重新预览"));
        }
        let stages = std::mem::take(&mut self.panels.review.stages);
        for stage in stages {
            let doc = if self.levels.index == stage.level {
                &mut self.doc
            } else {
                &mut self
                    .levels
                    .parked
                    .get_mut(&stage.level)
                    .ok_or_else(|| invalid("场景未载入"))?
                    .doc
            };
            doc.edit(|map| {
                *map = stage.after;
                Ok::<_, io::Error>(())
            })?;
        }
        let replace = self.panels.review.mode == 3;
        if replace {
            ui.set_viewing_references(false);
            self.forest = Default::default();
        }
        self.panels.review = Default::default();
        ui.set_review_mode(0);
        Ok(if replace {
            "已替换引用。可在各场景撤销，全部保存后写入项目。"
        } else {
            "已应用排列，撤销可恢复整个选择"
        })
    }
    pub(super) fn review_action(
        &mut self,
        ui: &mut Studio,
        action: &str,
        slot: usize,
    ) -> io::Result<&'static str> {
        if self.session.is_some() {
            return Err(invalid("请先停止试玩"));
        }
        match action {
            "review-close" => {
                ui.set_review_mode(0);
                self.panels.review = Default::default();
                return Ok("已关闭预览");
            }
            "review-prefab" => return self.prefab_review(ui),
            "review-arrange" => return self.arrangement(ui, usize::MAX),
            "review-model" => return self.replacement(ui, None),
            _ => {}
        }
        let r = &self.panels.review;
        if r.mode == 0
            || ui.get_review_mode() != r.mode
            || r.selected != self.selected
            || r.level != self.levels.index
            || r.catalog != self.levels.catalog.names()
            || r.targets != self.selected.map_or_else(Vec::new, |id| self.targets(id))
        {
            return Err(invalid("选择或场景已更改，请关闭并重开预览"));
        }
        match (r.mode, action) {
            (1, _) => self.prefab_change(ui, action, slot),
            (2, "review-placement") => self.arrangement(ui, slot),
            (3, "review-target") => self.replacement(ui, Some(slot)),
            (2 | 3, "review-commit") => self.commit_review(ui),
            _ => Err(invalid("未知操作")),
        }
    }
}
