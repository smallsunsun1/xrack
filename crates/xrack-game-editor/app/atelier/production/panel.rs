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
            let query = self.filter.to_lowercase();
            let matches = |s: &str| query.is_empty() || s.to_lowercase().contains(&query);
            for event in &self.player.frame.motion_cues {
                let cue = &event.marker.cue;
                let title = format!("{} · {}", event.actor, event.marker.clip);
                let name = event
                    .cast
                    .and_then(|i| s.casts.get(i))
                    .map_or("", |c| c.id.as_str());
                if !matches(&format!("{title} {} {} {name}", cue.name, event.part)) {
                    continue;
                }
                let code = match cue.kind {
                    art::CueKind::Foot => "marker-foot",
                    art::CueKind::Effect => "marker-effect",
                    art::CueKind::Sound => "marker-sound",
                    art::CueKind::Hit => "marker-hit",
                    art::CueKind::Signal => "marker-signal",
                };
                let mut row = field("", title, format!("{}   ·   {} ms", cue.name, cue.at_ms));
                row.topic = code.into();
                list.push(row);
            }
            for contact in &self.player.frame.contact_events {
                let owner = &s.casts[contact.cast].id;
                let title = format!("{} {:?} #{}", owner, contact.kind, contact.piece);
                if matches(&title) {
                    list.push(field(
                        "",
                        &title,
                        format!(
                            "[{:.1}, {:.1}]  ·  {:.3} N·s",
                            contact.at[0], contact.at[1], contact.impulse
                        ),
                    ));
                }
            }
            for read in &self.player.frame.bindings {
                if !matches(&read.field) {
                    continue;
                }
                let value = if read.fallback {
                    format!("↪ {:?}", read.value)
                } else {
                    format!("{:?}", read.value)
                };
                list.push(field("", &read.field, value));
            }
            for (asset, owners) in &self.player.plan.users {
                let users = owners.iter().cloned().collect::<Vec<_>>().join(" · ");
                if matches(&format!("{asset} {users}")) {
                    list.push(field("", asset, &users));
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
                if let seq::Action::Animate(a) = &m.action {
                    list.extend([
                        field("skill-motion", "Clip", &a.clip),
                        field("skill-end", "End", format!("{:?}", a.end)),
                        field("skill-fade-in", "Fade in", a.fade_in_ms),
                        field("skill-fade-out", "Fade out", a.fade_out_ms),
                        field("skill-mask", "Joint mask", a.root.as_deref().unwrap_or("")),
                        field("skill-priority", "Priority", a.priority),
                    ]);
                }
            }
            list.extend([
                field("cast-id", "ID", &cast.id),
                field("cast-asset", "Asset", &cast.skill),
                {
                    let mut names = field(
                        "cast-options",
                        "Events",
                        seq::external_events(&self.player.plan.skills[i].graph).join(" · "),
                    );
                    names.editable = false;
                    names
                },
                field("cast-event", "Entry", self.entry(i).unwrap_or_default()),
                field(
                    "cast-layer",
                    "Collision layer",
                    pose::json(&cast.collision_layer),
                ),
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
                field("stage-path", "Camera track", pose::json(&s.camera_path)),
                field("stage-streaming", "Streaming", pose::json(&s.streaming)),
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
        ui.set_choose_owner(self.context.pending);
        ui.set_owner_rows(
            self.context
                .choices
                .iter()
                .enumerate()
                .map(|(i, o)| {
                    item(
                        i,
                        &o.key,
                        &o.actor,
                        self.context.selected.as_ref() == Some(&o.key),
                        MINT,
                    )
                })
                .collect::<Vec<_>>(),
        );
        ui.set_stage_entry(self.cast().and_then(|i| self.entry(i)).unwrap_or_default());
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
                "stage-channel",
                "stage-fork",
                "stage-resume",
                "stage-owners",
                "stage-animate",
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
                    Animate(a) => (a.clip.clone(), PLUM),
                    Montage(m) => (format!("{} / {}", m.slot, m.entry), PLUM),
                    StopSlot { slot, .. } => (format!("↩ {slot}"), PLUM),
                    Resume { .. } => ("↩".into(), PLUM),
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
        if !ui.get_playing()
            && let Some(cue) = s.motion_cues.first()
        {
            ui.set_legend(metric(
                "stage-markers",
                s.tick,
                &cue.actor,
                s.motion_cues
                    .iter()
                    .filter(|e| e.actor == cue.actor)
                    .take(3)
                    .map(|e| e.marker.cue.name.as_str())
                    .collect::<Vec<_>>()
                    .join(" · "),
            ));
        } else {
            ui.set_legend(metric(
                "stage-count",
                self.scene().actors.len(),
                self.scene().casts.len(),
                "",
            ));
        }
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
