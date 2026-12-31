use super::*;
use production::SpatialPort;

fn measure(m: seq::Measure) -> &'static str {
    use seq::Measure::*;
    match m {
        Position => "position",
        Center => "centroid",
        Velocity => "velocity",
        Direction => "direction",
        Distance => "distance",
        Count => "count",
        Hit => "detected",
        Falloff => "falloff",
        Tint => "tint",
    }
}
impl Session {
    pub(super) fn space_ports(&mut self) -> Result<()> {
        self.work.spatial = self.production.spatial_ports()?;
        self.work.local_override = true;
        Ok(())
    }
    fn port(&self) -> Result<&SpatialPort> {
        self.work
            .focus
            .and_then(|i| self.work.spatial.get(i))
            .ok_or("Select a typed parameter or event field".into())
    }
    pub(super) fn read_port(&mut self) {
        let Ok(port) = self.port() else { return };
        let (query, mode) = if let Some(seq::Binding {
            source: seq::Source::Nearby { query, output },
            ..
        }) = &port.active
        {
            (
                *query,
                port.outputs().iter().position(|m| m == output).unwrap_or(0),
            )
        } else {
            (seq::Neighborhood::default(), 0)
        };
        self.work.mode = mode;
        self.work.value = query.radius.to_string();
        self.work.extra = query.plane.map(|v| v.to_string()).unwrap_or_default();
        self.work.center_on_target = query.from_target;
        self.work.include_owner = query.include_owner;
    }
    fn probe(&self) -> Result<(seq::Neighborhood, seq::Measure)> {
        let w = &self.work;
        let query = seq::Neighborhood {
            radius: w.value.trim().parse::<f32>().map_err(err)?,
            from_target: w.center_on_target,
            plane: if w.extra.is_empty() || w.extra == "*" {
                None
            } else {
                Some(w.extra.trim().parse().map_err(err)?)
            },
            include_owner: w.include_owner,
        };
        query.validate()?;
        Ok((
            query,
            *self
                .port()?
                .outputs()
                .get(w.mode)
                .ok_or("Unknown measurement")?,
        ))
    }
    pub(super) fn space_rows(&self) -> Vec<Row> {
        let scene = &self.production.player.plan.scene;
        self.work
            .spatial
            .iter()
            .map(|p| {
                let c = &scene.casts[p.cast];
                let extra = if let Some(n) = p.cue {
                    let at =
                        c.start + self.production.player.plan.skills[p.cast].script.cues[n].tick;
                    format!("t{at}    {}.{}   ·   {}", p.channel, p.field, c.skill)
                } else {
                    format!("$ {}   ·   {}", p.field, c.skill)
                };
                let bound = matches!(
                    p.active.as_ref().map(|b| &b.source),
                    Some(seq::Source::Nearby { .. })
                );
                Row::new(
                    p.key(scene),
                    &c.id,
                    extra,
                    format!("{}{:?}", if bound { "●  " } else { "" }, p.default.kind()),
                    if p.shadowed {
                        WARM
                    } else if bound {
                        MINT
                    } else {
                        BLUE
                    },
                )
            })
            .collect()
    }
    pub(super) fn space_sheet(&self, s: &mut Sheet) -> Result<()> {
        let Ok(p) = self.port() else { return Ok(()) };
        let player = &self.production.player;
        let scene = &player.plan.scene;
        let c = &scene.casts[p.cast];
        let w = &self.work;
        let owners = scene.casts.iter().filter(|v| v.skill == c.skill).count();
        s.preview = true;
        s.title = format!("{}   /   {}", c.id, p.field);
        s.subtitle = format!("{}   ·   {:?}", c.skill, p.default.kind());
        s.mode = measure(p.outputs()[w.mode]).into();
        s.field = "radius".into();
        s.extra = "plane-mask".into();
        s.facet = if w.local_override {
            "private"
        } else {
            "shared-skill"
        }
        .into();
        s.action("bind", !p.shadowed && self.probe().is_ok());
        s.action(
            if w.center_on_target {
                "target"
            } else {
                "origin-socket"
            },
            true,
        );
        s.action(
            if w.include_owner {
                "owner-on"
            } else {
                "owner-off"
            },
            true,
        );
        s.action("unbind", p.active.is_some());
        s.action("sample", p.cue.is_some());
        s.action("locate", true);
        if p.shadowed {
            s.line("override", &p.field, WARM);
        }
        let (query, output) = match self.probe() {
            Ok(pair) => pair,
            Err(e) => {
                s.line("problem", e, WARM);
                return Ok(());
            }
        };
        let (hit, value) = query.inspect(scene, &player.frame, p.cast, output)?;
        if let Some(hit) = hit {
            let point = |q| self.project(q);
            let origin = point(hit.origin);
            let mut last = point(translate(hit.origin, [hit.radius, 0.]));
            for i in 1..=80 {
                let angle = std::f32::consts::TAU * i as f32 / 80.;
                let next = point(translate(
                    hit.origin,
                    scale([angle.cos(), angle.sin()], hit.radius),
                ));
                line(&mut s.overlay, last, next);
                last = next;
            }
            s.dot(origin, MINT, 4.);
            if let (Some(index), Some(at)) = (hit.nearest, hit.at) {
                let at = point(at);
                line(&mut s.overlay, origin, at);
                s.dot(at, WARM, 5.);
                s.line(
                    "nearest",
                    format!(
                        "{}   ·   {:.2} px",
                        scene.actors[index].id,
                        hit.distance().unwrap_or_default()
                    ),
                    MINT,
                );
            }
            if let Some(center) = hit.center
                && output == seq::Measure::Center
            {
                s.dot(point(center), PLUM, 5.);
            }
            s.pair("hits", hit.count);
        }
        s.line(
            if value.is_some() {
                "sample"
            } else {
                "fallback"
            },
            format!("{:?}", value.unwrap_or(p.default)),
            if value.is_some() { MINT } else { WARM },
        );
        s.pair("default", format!("{:?}", p.default));
        s.line(
            "uses",
            owners,
            if !w.local_override && owners > 1 {
                WARM
            } else {
                BLUE
            },
        );
        if let Some(b) = &p.active {
            s.pair("bound", format!("{:?}", b.source));
        }
        let field = format!(
            "{}.{}",
            if p.cue.is_some() { &p.channel } else { &c.id },
            p.field
        );
        for r in player
            .frame
            .bindings
            .iter()
            .filter(|r| r.cast == p.cast && r.field == field)
        {
            s.line(
                if r.fallback { "fallback" } else { "recorded" },
                format!("t{}   {:?}", player.frame.tick, r.value),
                if r.fallback { WARM } else { MINT },
            );
        }

        let marks = player.plan.skills[p.cast]
            .script
            .cues
            .iter()
            .map(|m| c.start + m.tick + 1);
        s.plot(
            std::iter::once((0, 0., false))
                .chain(marks.map(|t| (u64::from(t), 0., true)))
                .chain(std::iter::once((u64::from(scene.duration), 0., false))),
        );

        Ok(())
    }
    pub(super) fn edit_space(&mut self, op: &str) -> Result<()> {
        let port = self.port()?.clone();
        match op {
            "work-mode" => self.work.mode = (self.work.mode + 1) % port.outputs().len(),
            "work-center" | "work-target" | "work-origin-socket" => {
                self.work.center_on_target = !self.work.center_on_target
            }
            "work-owner" | "work-owner-on" | "work-owner-off" => {
                self.work.include_owner = !self.work.include_owner
            }
            "work-facet" => self.work.local_override = !self.work.local_override,
            "work-sample" => {
                let i = port.cue.ok_or("Select an event field")?;
                let plan = &self.production.player.plan;
                let tick =
                    plan.scene.casts[port.cast].start + plan.skills[port.cast].script.cues[i].tick;
                self.seek(u64::from(tick + 1))?;
            }
            "work-bind" | "work-unbind" => {
                let source = if op == "work-bind" {
                    Some(self.probe()?)
                } else {
                    None
                };
                self.production
                    .bind_spatial(&port, source, self.work.local_override)?;
                self.work.spatial = self.production.spatial_ports()?;
                self.work.message = "applied".into();
            }
            "work-locate" => {
                self.production.focus_port(&port)?;
                self.close_work()?;
            }
            _ => return Err("Unknown spatial command".into()),
        }
        Ok(())
    }
}
