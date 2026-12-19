//! Preview structural changes on checked document copies. A plan belongs to
//! the exact selection, source revision and scene catalog that produced it.
use crate::desktop::{Editor, Studio, WorldMap, invalid, play};
use crate::studio_ui::{Entry, ReviewRow};
use std::io;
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
    native: Vec<xrack_game::map::GeneratedObject>,
    choices: std::collections::BTreeSet<usize>,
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
        return "Detached".into();
    }
    if s.chars().count() > 27 {
        format!("{}…", s.chars().take(26).collect::<String>())
    } else {
        s
    }
}
fn property(key: &OverrideKey) -> String {
    match key {
        OverrideKey::Kind => "Object type".into(),
        OverrideKey::OffsetX => "Relative position X".into(),
        OverrideKey::OffsetZ => "Relative position Z".into(),
        OverrideKey::Component(s) => format!("{s}  ·  whole component"),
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
        let id = self
            .selected
            .ok_or_else(|| invalid("Select a prefab instance"))?;
        let map = self.doc.current();
        let group = map.scene.parent(id).ok_or_else(|| {
            invalid("Select a prefab instance or click New prefab to link a subtree.")
        })?;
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
            "{}    /    {} members    ·    {} overrides    ·    {} instances    ·    Nested {} items",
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
        Ok(
            "Click a member to locate it or a change to inspect it. Apply one change to keep other overrides.",
        )
    }
    fn prefab_change(
        &mut self,
        ui: &mut Studio,
        action: &str,
        slot: usize,
    ) -> io::Result<&'static str> {
        let id = self.selected.ok_or_else(|| invalid("Selection changed"))?;
        let review = &self.panels.review;
        let current = self.doc.current();
        if current
            .scene
            .parent(id)
            .is_none_or(|g| g.members() != review.members)
            || current.prefab_overrides(id)? != review.diffs
        {
            return Err(invalid("Instance changed. Reopen changes"));
        }
        if action == "review-detail" {
            let row = review
                .diffs
                .get(slot)
                .ok_or_else(|| invalid("Select a change"))?;
            let text = |s: &str| {
                if s.is_empty() {
                    return "Detached".to_string();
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
            return Ok("Return to apply or revert this item");
        }
        if action == "review-member" {
            let &target = review
                .members
                .get(slot)
                .ok_or_else(|| invalid("Instance members changed"))?;
            let point = current
                .objects
                .iter()
                .find(|p| p.id == target)
                .ok_or_else(|| invalid("Member not found"))?;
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
            return Ok("Instance member located");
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
                    .ok_or_else(|| invalid("Select a change"))?;
                draft.resolve_override(row, action == "review-promote", reg)?;
            }
            _ => return Err(invalid("Unknown prefab action")),
        }
        self.check_draft(&draft)?;
        draft.instantiate_world(reg)?;
        self.doc.edit(|m| {
            *m = draft;
            Ok::<_, io::Error>(())
        })?;
        self.prefab_review(ui)?;
        Ok("Prefab changes updated, Undoable")
    }

    fn arrangement(&mut self, ui: &mut Studio, op: usize) -> io::Result<&'static str> {
        use PlacementEdit::*;
        let id = self
            .selected
            .ok_or_else(|| invalid("Select an object first"))?;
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
                "Primary  {}    ·    total {} objects",
                label(self.doc.current(), id),
                ids.len()
            ),
        );
        let param = ui.get_review_param();
        let value = || {
            param
                .trim()
                .parse::<i64>()
                .map_err(|_| invalid("Enter an integer"))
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
                    .map_err(|_| invalid("Grid step must be positive"))?,
            ),
            7 => ScaleSpacing(
                value()?
                    .try_into()
                    .map_err(|_| invalid("Spacing ratio 1 to 1000"))?,
            ),
            8 | 9 => {
                let distance = value()?;
                if distance.unsigned_abs() > u64::from(u32::MAX) {
                    return Err(invalid("Move too far"));
                }
                let yaw = f64::from(play::appearance(map, id).yaw).to_radians();
                let (sin, cos) = yaw.sin_cos();
                let axis = if op == 8 { [cos, -sin] } else { [sin, cos] };
                Translate(axis.map(|v| (v * distance as f64).round() as i64))
            }
            10 => ParentToActive,
            11 => Unparent,
            _ => return Ok("Select an action to preview, Scene unchanged until confirmation"),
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
            let target = |parent: Option<u32>| {
                parent.map_or_else(|| "Scene root".into(), |v| format!("#{v}"))
            };
            let (what, before, next) = if parents[0] != parents[1] {
                ("Parent", target(parents[0]), target(parents[1]))
            } else {
                let pos = |[x, z]: [u32; 2]| format!("X {x}   Z {z}");
                ("World position", pos(p.at), pos(q.at))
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
            "Primary  {}    ·    Selected {} items    ·    Including children {} objects changed",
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
        Ok("Map coordinates use pixels. Moving a parent preserves all child offsets.")
    }

    fn replacement(&mut self, ui: &mut Studio, choice: Option<usize>) -> io::Result<&'static str> {
        if self.peer.is_some() || !ui.get_viewing_references() || !ui.get_drawer() {
            return Err(invalid("Select a model in the local reference viewer"));
        }
        let from = ui.get_content_title();
        if !self.assets.contains_key(&from)
            || self.palette.get(ui.get_content_key() as usize) != Some(&from)
        {
            return Err(invalid("Model selection changed"));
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
            return Err(invalid("Model catalog changed. Reopen"));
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
        publish(
            ui,
            vec![],
            format!("Source model  {from}    ·    Select replacement"),
        );
        let Some(to) = choice.and_then(|i| names.get(i)) else {
            return Ok(if names.is_empty() {
                "Import another model first"
            } else {
                "Choose a target to preview references. Undo or save each scene separately."
            });
        };
        let mesh = self
            .assets
            .get(*to)
            .ok_or_else(|| invalid("Target model unavailable"))?
            .clone();
        let bounds = mesh.bounds();
        let size = bounds.size();
        let k = if bounds.valid() {
            2.3 / size.x.max(size.y).max(size.z).max(0.001)
        } else {
            1.
        };
        ui.set_swap_target(crate::studio_ui::ContentItem {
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
                .ok_or_else(|| invalid("Scene not loaded"))?;
            let mut after = map.clone();
            let hits =
                after.replace_model(self.inspector.registry(), ("Visual", "model"), &from, to)?;
            if hits.is_empty() {
                continue;
            }
            self.check_draft(&after)?;
            for (count, kind) in [
                (hits.objects.len(), "Scene objects"),
                (hits.parts.len(), "Prefab member"),
                (hits.layers.len(), "Foliage layer"),
                (usize::from(hits.gpu_budget), "Mesh budget"),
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
                "{}   →   {}    ·    affects {} scenes",
                short(&from),
                short(to),
                review.stages.len()
            ),
        );
        self.panels.review = review;
        Ok(
            "Replace references in objects, prefab defaults and foliage. Keep source files, object types and colors.",
        )
    }

    fn native_review(
        &mut self,
        ui: &mut Studio,
        toggle: Option<usize>,
    ) -> io::Result<&'static str> {
        use xrack_game::map::EditChoice;
        if self.peer.is_some() || self.levels.catalog.modules().is_empty() {
            return Err(invalid("Open a local native project first"));
        }
        let map = self.doc.current();
        let profile = self.inspector.profile();
        let mut review = self.review_start(4);
        if let Some(slot) = toggle {
            let prior = &self.panels.review;
            if prior.stages.first().is_none_or(|s| s.before != *map)
                || slot >= ui.get_review_options().len()
            {
                return Err(invalid("Scene changed. Preview again"));
            }
            review.native.clone_from(&prior.native);
            review.choices.clone_from(&prior.choices);
            if !review.choices.remove(&slot) {
                review.choices.insert(slot);
            }
        } else {
            review.native = profile.declarations(&review.catalog[review.level])?;
        }
        let mut options = Vec::new();
        let plan = map.regenerate(review.native.clone(), profile, |conflict| {
            let slot = options.len();
            let chosen = review.choices.contains(&slot);
            options.push(Entry {
                slot: slot as i64,
                key: conflict.actor.into(),
                label: format!("#{} {}", conflict.actor, conflict.path),
                chosen,
            });
            Ok(if chosen {
                EditChoice::Remote
            } else {
                EditChoice::Local
            })
        })?;
        let next = plan.preview();
        self.check_draft(next)?;
        profile.start(next, Default::default())?;
        let mut rows = Vec::new();
        let disputed = plan
            .conflicts
            .iter()
            .map(|c| (c.actor, c.path.as_str()))
            .collect::<std::collections::BTreeSet<_>>();
        for conflict in &plan.conflicts {
            rows.push(ReviewRow {
                slot: rows.len() as i64,
                title: label(map, conflict.actor),
                detail: format!(
                    "{} {}",
                    if review.choices.contains(&rows.len()) {
                        "✓"
                    } else {
                        "◇"
                    },
                    conflict.path
                ),
                before: short(&conflict.local),
                after: short(&conflict.remote),
            });
        }
        let before = map
            .objects
            .iter()
            .map(|p| (p.id, p))
            .collect::<std::collections::BTreeMap<_, _>>();
        let after = next
            .objects
            .iter()
            .map(|p| (p.id, p))
            .collect::<std::collections::BTreeMap<_, _>>();
        let mut add = |title: String, detail: String, old: &str, new: &str| {
            rows.push(ReviewRow {
                slot: rows.len() as i64,
                title,
                detail,
                before: short(old),
                after: short(new),
            });
        };
        for (&id, p) in &before {
            let Some(n) = after.get(&id) else {
                add(label(map, id), "−".into(), &p.kind, "—");
                continue;
            };
            let describe =
                |parent: Option<u32>| parent.map_or_else(|| "—".into(), |id| format!("#{id}"));
            for (field, old, new) in [
                ("class", p.kind.clone(), n.kind.clone()),
                (
                    "name",
                    map.label(id).unwrap_or("—").to_owned(),
                    next.label(id).unwrap_or("—").to_owned(),
                ),
                ("position", format!("{:?}", p.at), format!("{:?}", n.at)),
                (
                    "parent",
                    describe(map.scene.parent_id(id)),
                    describe(next.scene.parent_id(id)),
                ),
            ] {
                if old != new && !disputed.contains(&(id, field)) {
                    add(label(map, id), field.into(), &old, &new);
                }
            }
            let empty = Default::default();
            let l = map.scene.components(id).unwrap_or(&empty);
            let r = next.scene.components(id).unwrap_or(&empty);
            if l == r {
                continue;
            }
            for name in l
                .keys()
                .chain(r.keys())
                .collect::<std::collections::BTreeSet<_>>()
            {
                let (Some(a), Some(b)) = (l.get(name), r.get(name)) else {
                    add(
                        label(map, id),
                        name.clone(),
                        if l.contains_key(name) { "✓" } else { "—" },
                        if r.contains_key(name) { "✓" } else { "—" },
                    );
                    continue;
                };
                for key in a
                    .keys()
                    .chain(b.keys())
                    .collect::<std::collections::BTreeSet<_>>()
                {
                    let path = format!("{name}.{key}");
                    if a.get(key) != b.get(key) && !disputed.contains(&(id, path.as_str())) {
                        add(
                            label(map, id),
                            path,
                            a.get(key).map_or("—", String::as_str),
                            b.get(key).map_or("—", String::as_str),
                        );
                    }
                }
            }
        }
        for (&id, p) in &after {
            if !before.contains_key(&id) {
                add(label(next, id), "+".into(), "—", &p.kind);
            }
        }
        ui.set_review_summary(String::new());
        ui.set_review_detail(false);
        ui.set_review_rows(rows);
        ui.set_review_options(options);
        ui.set_review_ready(next != map);
        ui.set_review_mode(4);
        review.stages.push(Stage {
            level: review.level,
            before: map.clone(),
            after: next.clone(),
        });
        self.panels.review = review;
        Ok("Review native changes. Local overrides are kept by default.")
    }

    fn commit_review(&mut self, ui: &mut Studio) -> io::Result<&'static str> {
        let review = &self.panels.review;
        if !ui.get_review_ready() || review.stages.is_empty() {
            return Err(invalid("Preview changes first"));
        }
        if review.mode == 2 && review.param != ui.get_review_param()
            || review.mode == 3
                && (review.param != ui.get_review_all().to_string()
                    || review.source != ui.get_content_title())
        {
            return Err(invalid("Parameter changed. Preview again"));
        }
        if review
            .stages
            .iter()
            .any(|s| self.level_map(s.level) != Some(&s.before))
        {
            return Err(invalid("Scene changed. Preview again"));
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
                    .ok_or_else(|| invalid("Scene not loaded"))?
                    .doc
            };
            doc.edit(|map| {
                *map = stage.after;
                Ok::<_, io::Error>(())
            })?;
        }
        let native = self.panels.review.mode == 4;
        if native {
            self.forest = Default::default();
            if self
                .selected
                .is_some_and(|id| !self.doc.current().objects.iter().any(|p| p.id == id))
            {
                self.selected = self.doc.current().objects.first().map(|p| p.id);
            }
            self.selected_set.clear();
            self.multiple = false;
        }
        let replace = self.panels.review.mode == 3;
        if replace {
            ui.set_viewing_references(false);
            self.forest = Default::default();
        }
        self.panels.review = Default::default();
        ui.set_review_mode(0);
        Ok(if native {
            "Native objects updated in one undoable edit"
        } else if replace {
            "References replaced. Undo per scene. Save all to update project."
        } else {
            "Layout applied. Undo restores the selection"
        })
    }
    pub(super) fn review_action(
        &mut self,
        ui: &mut Studio,
        action: &str,
        slot: usize,
    ) -> io::Result<&'static str> {
        if self.session.is_some() {
            return Err(invalid("Stop play first"));
        }
        match action {
            "review-close" => {
                ui.set_review_mode(0);
                self.panels.review = Default::default();
                return Ok("Preview closed");
            }
            "review-native" => return self.native_review(ui, None),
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
            return Err(invalid("Selection or scene changed. Reopen preview"));
        }
        match (r.mode, action) {
            (1, _) => self.prefab_change(ui, action, slot),
            (2, "review-placement") => self.arrangement(ui, slot),
            (3, "review-target") => self.replacement(ui, Some(slot)),
            (4, "review-native-toggle") => self.native_review(ui, Some(slot)),
            (2..=4, "review-commit") => self.commit_review(ui),
            _ => Err(invalid("Unknown action")),
        }
    }
}
