use super::super::panel::{BLUE, MINT, PLUM, WARM};
use super::*;
use atelier_ui::StageMark;

impl Desk {
    pub fn viewport(&self) -> art::Point {
        let [w, h] = self.scene().view;
        scale([w, h], (800. / w).min(308. / h))
    }
    pub fn world(&self, p: art::Point) -> art::Point {
        let view = self.viewport();
        std::array::from_fn(|i| {
            self.player.frame.camera[i] + (p[i] - [400., 154.][i]) * self.scene().view[i] / view[i]
        })
    }
    pub fn pitch(&self) -> f64 {
        (672. / self.duration() as f64).max(5.)
    }
    fn fields(&self, inspect: bool) -> Vec<FormValue> {
        let s = self.scene();
        let mut list = Vec::new();
        if inspect {
            list.push(field("stage-filter", "Filter", &self.filter));
            for (asset, owners) in &self.player.plan.users {
                let users = owners.iter().cloned().collect::<Vec<_>>().join(" · ");
                if self.filter.is_empty()
                    || format!("{asset} {users}")
                        .to_lowercase()
                        .contains(&self.filter.to_lowercase())
                {
                    list.push(field("", asset, &users));
                }
            }
            for read in &self.player.frame.bindings {
                let value = if read.fallback {
                    format!("↪ {:?}", read.value)
                } else {
                    format!("{:?}", read.value)
                };
                list.insert(1, field("", &read.field, value));
            }
            for contact in self.player.frame.contact_events.iter().rev() {
                let owner = &s.casts[contact.cast].id;
                let query = format!("{} {:?} #{}", owner, contact.kind, contact.piece);
                if query.to_lowercase().contains(&self.filter.to_lowercase()) {
                    list.insert(
                        1,
                        field(
                            "",
                            &query,
                            format!(
                                "[{:.1}, {:.1}]  ·  {:.3} N·s",
                                contact.at[0], contact.at[1], contact.impulse
                            ),
                        ),
                    );
                }
            }
            return list;
        }
        if let Some(i) = self.actor() {
            let a = &s.actors[i];
            list.extend([
                field("actor-id", "ID", &a.id),
                field("actor-at", "XY", pose::json(&a.at)),
                field("actor-scale", "Scale", pose::json(&a.scale)),
                field("actor-angle", "Angle", a.angle.to_degrees()),
                field("actor-layer", "Layer", a.plane),
                field("actor-order", "Order", a.order),
                field("actor-clip", "Motion", a.clip.as_deref().unwrap_or("")),
                field("actor-outfit", "Outfit", a.outfit.as_deref().unwrap_or("")),
                field("actor-frame", "Sprite", a.sprite.as_deref().unwrap_or("")),
                field("actor-atlas", "Source", &a.atlas),
                field("actor-sequence", "Sequence", &a.sequence),
                field(
                    "actor-controller",
                    "Control track",
                    pose::json(&a.controller),
                ),
                field("actor-path", "Movement", pose::json(&a.path)),
                field("actor-tint", "Tint", pose::json(&a.tint)),
                field("actor-mask", "Mask", a.mask),
                field("actor-cast", "Shadow", a.cast),
                field("actor-clip-mask", "Clip", pose::json(&a.occlusion)),
            ]);
        } else if let Some(i) = self.cast() {
            let cast = &s.casts[i];
            let skill = &self.player.plan.skills[i].script;
            if let Some(m) = self.marker.and_then(|n| skill.cues.get(n)) {
                list.push(field("skill-action", "Cue", pose::json(&m.action)));
            }
            list.extend([
                field("cast-id", "ID", &cast.id),
                field("cast-asset", "Asset", &cast.skill),
                field("cast-owner", "Actor", cast.actor.as_deref().unwrap_or("")),
                field(
                    "cast-socket",
                    "Socket",
                    cast.socket.as_deref().unwrap_or(""),
                ),
                field("cast-start", "Start", cast.start),
                field("cast-offset", "Offset", pose::json(&cast.offset)),
                field("cast-target", "Target", pose::json(&cast.target)),
                field("cast-tint", "Tint", pose::json(&cast.tint)),
                field("cast-critical", "Critical", cast.critical),
                field("cast-local", "Follow socket", cast.local),
                field(
                    "cast-parameters",
                    "Parameters",
                    pose::json(&cast.parameters),
                ),
                field("skill-graph", "Graph", &skill.graph),
                field("skill-class", "Type", skill.class.as_deref().unwrap_or("")),
                field("skill-bindings", "Bindings", pose::json(&skill.bindings)),
                field("skill-parameter", "Defaults", pose::json(&skill.parameters)),
                field("skill-cues", "Timeline", pose::json(&skill.cues)),
            ]);
        } else {
            list.extend([
                field("stage-duration", "Ticks", s.duration),
                field("stage-camera", "Camera", pose::json(&s.camera)),
                field("stage-view", "View", pose::json(&s.view)),
                field("stage-ambient", "Ambient", pose::json(&s.ambient)),
                field("stage-map", "Terrain", s.map.as_deref().unwrap_or("")),
                field(
                    "stage-bg",
                    "Backdrop",
                    s.background.as_deref().unwrap_or(""),
                ),
                field("stage-water", "Water", pose::json(&s.water)),
                field("stage-gravity", "Gravity", s.gravity),
                field("stage-scale", "Scale", s.pixels_per_meter),
                field("stage-actors", "Actors", pose::json(&s.actors)),
                field("stage-casts", "Skills", pose::json(&s.casts)),
            ]);
        }
        list.push(field("stage-file", "Add file", ""));
        list
    }
    pub fn publish(&self, ui: &mut AtelierDesk, inspect: bool) {
        let s = self.scene();
        let [w, h] = self.viewport();
        self.publish_binding(ui);
        ui.set_stage_width(w.into());
        ui.set_stage_height(h.into());
        ui.set_stage_take(self.player.baked());
        ui.set_stage_tier(match self.player.quality {
            DeviceTier::Desktop => 0,
            DeviceTier::MobileCompute => 1,
            DeviceTier::MobileCpu => 2,
        });
        ui.set_heading(self.name());
        ui.set_guide(false);
        ui.set_mesh_path(String::new());
        ui.set_dots(vec![]);
        ui.set_motion(false);
        ui.set_controller_view(false);
        ui.set_nodes(vec![]);
        ui.set_ports(vec![]);
        ui.set_wiring(String::new());
        ui.set_scope(self.name());
        let mut rows = vec![item(
            0,
            self.name(),
            format!("{} × {}", s.view[0], s.view[1]),
            self.selection == 0,
            WARM,
        )];
        for (i, a) in s.actors.iter().enumerate() {
            rows.push(item(i + 1, &a.id, &a.atlas, self.actor() == Some(i), MINT));
        }
        for (i, c) in s.casts.iter().enumerate() {
            rows.push(item(
                s.actors.len() + 1 + i,
                &c.id,
                &c.skill,
                self.cast() == Some(i),
                PLUM,
            ));
        }
        ui.set_subject(
            rows.get(self.selection)
                .map(|v| v.title.clone())
                .unwrap_or_default(),
        );
        ui.set_sections(rows);
        ui.set_tools(
            [
                "stage-copy",
                "stage-delete",
                "stage-event",
                "stage-camera-key",
                "stage-delete-key",
                "stage-fire",
                "stage-ripple",
                "stage-entry",
                "stage-fracture",
                "stage-reflect",
                "stage-motion",
            ]
            .into_iter()
            .enumerate()
            .map(|(i, k)| tool(i, k, false, if i == 1 || i == 4 { WARM } else { BLUE }))
            .collect(),
        );
        let mut marks = vec![];
        let mut height = 10.;
        let mut names = vec![];
        for (i, c) in s.casts.iter().enumerate() {
            let mut lanes: Vec<f64> = Vec::new();
            let y = height;
            names.push(StageMark {
                owner: i as i64,
                key: -1,
                x: 8.,
                y,
                title: c.id.clone(),
                tone: Color(PLUM),
                active: self.cast() == Some(i),
            });
            for (j, m) in self.player.plan.skills[i].script.cues.iter().enumerate() {
                use seq::Action::*;
                let (name, color) = match &m.action {
                    Emit(e) => (e.channel.clone(), MINT),
                    Animate { clip } => (clip.clone(), PLUM),
                    Sound { file } => (file.clone(), WARM),
                    Projectile { channel, .. } => (format!("→ {channel}"), BLUE),
                    Camera { .. } => ("▣".into(), BLUE),
                    Fracture { actor, .. } => (actor.clone(), WARM),
                    BreakTile { cell, .. } => (format!("[{},{}]", cell[0], cell[1]), WARM),
                    Splash { .. } => ("≈".into(), MINT),
                    Set { parameter, .. } => (parameter.clone(), BLUE),
                };
                let tick = m.tick + c.start;
                let x = 134. + f64::from(tick) * self.pitch();
                let lane = lanes
                    .iter()
                    .position(|last| *last < x)
                    .unwrap_or(lanes.len());
                if lane == lanes.len() {
                    lanes.push(0.)
                }
                lanes[lane] = x + 94.;
                marks.push(StageMark {
                    owner: i as i64,
                    key: j as i64,
                    x,
                    y: y + lane as f64 * 28.,
                    title: format!("{tick} · {name}"),
                    tone: Color(color),
                    active: self.cast() == Some(i) && self.marker == Some(j),
                });
            }
            height += lanes.len().max(1) as f64 * 28. + 12.;
        }
        ui.set_canvas_width(244. + self.duration() as f64 * self.pitch());
        ui.set_canvas_height(height.max(234.));
        ui.set_tick_pitch(self.pitch());
        ui.set_stage_keys(marks);
        ui.set_stage_tracks(names);
        ui.set_fields(self.fields(inspect));
    }
    pub fn pose(&self, ui: &mut AtelierDesk) -> f32 {
        let s = &self.player.frame;
        ui.set_legend(metric(
            "stage-count",
            self.scene().actors.len(),
            self.scene().casts.len(),
            "",
        ));
        ui.set_rate_info(metric(
            "stage-rate",
            self.player.particle_count(),
            s.splashes,
            "",
        ));
        ui.set_usage(metric(
            "stage-pieces",
            s.fragments.len(),
            s.contacts,
            s.water_entries,
        ));
        ui.set_made(metric(
            "water-volume",
            format!("{:.2}", s.water_volume),
            "",
            "",
        ));
        ui.set_telemetry(metric(
            "stage-deps",
            self.player.plan.users.len(),
            s.bindings.len(),
            "",
        ));
        if ui.get_inspecting() {
            ui.set_fields(self.fields(true));
        }
        (self.player.particle_count() as f32 / 256.).min(1.)
    }
}
