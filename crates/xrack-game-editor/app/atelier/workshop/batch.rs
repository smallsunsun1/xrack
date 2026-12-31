use super::*;

pub(super) struct Review {
    pub revision: u64,
    pub changes: BTreeMap<String, Change>,
    pub preview: Option<(String, effects::Binding)>,
    pub original: bool,
}
enum Next {
    Stage(Box<seq::Scene>),
    Layers(sprites::Recipe),
    Effect(Box<fx::EffectGraph>),
}
impl Session {
    fn batch_fields(&self) -> &'static [Field] {
        match self.mode {
            Mode::Skin => Field::LAYERS,
            Mode::Effect => Field::EMITTERS,
            _ if self.work.facet == 1 => Field::CASTS,
            _ => Field::ACTORS,
        }
    }
    pub(super) fn batch_defaults(&mut self) {
        let fields = self.batch_fields();
        self.work.mode %= fields.len();
        self.work.value = fields[self.work.mode].example().into();
        self.work.invalidate();
    }
    pub(super) fn pick_batch_field(&mut self, name: &str) -> Result<()> {
        if self.work.tab != Some(Tab::Batch) {
            return Err("Open batch editing first".into());
        }
        self.work.mode = self
            .batch_fields()
            .iter()
            .position(|f| f.code() == name)
            .ok_or("No such field in this batch")?;
        self.batch_defaults();
        Ok(())
    }
    pub(super) fn batch_rows(&self) -> Vec<Row> {
        let mut rows: Vec<Row> = match self.mode {
            Mode::Skin => {
                let (project, _, _) = self.skin.batch_source();
                project
                    .source
                    .layers
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| !v.group)
                    .filter_map(|(i, v)| {
                        let cel = project
                            .source
                            .frames
                            .iter()
                            .flat_map(|f| &f.cels)
                            .find(|c| c.layer == i)?;
                        let layer = project.recipe.layers.get(&v.key);
                        let visible = layer.and_then(|o| o.visible).unwrap_or(v.visible);
                        let opacity = layer.and_then(|o| o.opacity).unwrap_or(v.opacity);
                        Some(Row::new(
                            &v.key,
                            &v.name,
                            format!("{}   ·   {} × {}", v.key, cel.size[0], cel.size[1]),
                            format!(
                                "{}  {:.1} %",
                                if visible { "●" } else { "○" },
                                f32::from(opacity) / 2.55
                            ),
                            if visible { MINT } else { PLUM },
                        ))
                    })
                    .collect()
            }
            Mode::Effect => self
                .effect
                .doc
                .asset()
                .emitters
                .iter()
                .map(|e| {
                    Row::new(
                        &e.name,
                        &e.name,
                        format!("{} / s   ·   +{}    ·   t{}", e.rate, e.burst, e.delay),
                        e.capacity,
                        if e.enabled { MINT } else { PLUM },
                    )
                })
                .collect(),
            _ if self.work.facet == 1 => self
                .production
                .player
                .plan
                .scene
                .casts
                .iter()
                .map(|c| {
                    Row::new(
                        &c.id,
                        &c.id,
                        format!("{}    {}", c.skill, c.actor.as_deref().unwrap_or("")),
                        format!("t{}", c.start),
                        PLUM,
                    )
                })
                .collect(),
            _ => self
                .production
                .player
                .plan
                .scene
                .actors
                .iter()
                .map(|a| {
                    Row::new(
                        &a.id,
                        &a.id,
                        format!(
                            "{}  ·  {}",
                            a.atlas,
                            a.sprite.as_ref().unwrap_or(&a.sequence)
                        ),
                        format!("{:.1},  {:.1}", a.at[0], a.at[1]),
                        MINT,
                    )
                })
                .collect(),
        };
        if let Some(review) = &self.work.review {
            for row in &mut rows {
                if let Some(change) = review.changes.get(&row.key) {
                    row.description = format!("{}   →   {}", change.before, change.after);
                    row.amount.clear();
                    row.tone = if change.before == change.after {
                        BLUE
                    } else {
                        WARM
                    };
                }
            }
        }
        rows
    }

    fn render_batch(&self, next: Next) -> Result<(String, effects::Binding)> {
        match next {
            Next::Stage(scene) => self.production.preview(*scene),
            Next::Layers(recipe) => self.skin.preview(recipe, self.tick),
            Next::Effect(graph) => {
                let limits = self.effect.program.capacities;
                let mut clock = Timeline::new(graph.compile(limits)?);
                clock.inherit(&self.effect.timeline)?;
                clock.seek(self.effect.timeline.cursor())?;
                let player = effects::Player::new(*graph, self.effect.assets.clone(), limits)?;
                player.configure_canvas(Some(self.effect.scale));
                player.resume(clock.state().checkpoint()?)?;
                let name = registration("review");
                let handle = player.register(&name)?;
                Ok((name, handle))
            }
        }
    }
    fn proposal(&self) -> Result<(Review, Next)> {
        let edit = Edit {
            field: self.batch_fields()[self.work.mode],
            value: &self.work.value,
            ids: &self.work.checked,
        };
        let (revision, changes, next) = match self.mode {
            Mode::Stage => {
                let p = &self.production.player;
                let draft = edit.stage(&p.plan.scene)?;
                for (c, skill) in draft.value.casts.iter().zip(&p.plan.skills) {
                    if skill
                        .script
                        .cues
                        .iter()
                        .any(|cue| c.start.saturating_add(cue.tick) >= draft.value.duration)
                    {
                        return Err(format!("{}: a cue falls beyond the end of the stage", c.id));
                    }
                }
                (
                    self.production.revision(),
                    draft.changes,
                    Next::Stage(Box::new(draft.value)),
                )
            }
            Mode::Skin => {
                let (p, k, revision) = self.skin.batch_source();
                let draft = edit.layers(p, k)?;
                (revision, draft.changes, Next::Layers(draft.value))
            }
            Mode::Effect => {
                let draft = edit.emitters(self.effect.doc.asset())?;
                self.effect.doc.library().document(&draft.value)?;
                draft.value.compile(self.effect.program.capacities)?;
                (
                    self.effect.doc.revision(),
                    draft.changes,
                    Next::Effect(Box::new(draft.value)),
                )
            }
            _ => return Err("Unsupported batch selection".into()),
        };
        Ok((
            Review {
                revision,
                preview: None,
                original: false,
                changes: changes.into_iter().map(|r| (r.key.clone(), r)).collect(),
            },
            next,
        ))
    }
    pub(super) fn edit_batch(&mut self, op: &str) -> Result<()> {
        match op {
            "work-facet" if self.mode == Mode::Stage => {
                self.work.facet = 1 - self.work.facet;
                self.work.mode = 0;
                self.work.page = 0;
                self.work.checked.clear();
                self.work.query.clear();
                self.batch_defaults();
            }
            "work-mode" => {
                self.work.mode += 1;
                self.batch_defaults();
            }
            "work-preview" => {
                let (mut review, next) = self.proposal()?;
                review.preview = Some(self.render_batch(next)?);
                self.work.review = Some(review);
                self.work.message = "review".into();
            }
            "work-original" | "work-proposed" => {
                let preview = self.work.review.as_mut().ok_or("Preview changes first")?;
                preview.original = op == "work-original";
                self.work.message = if preview.original {
                    "original"
                } else {
                    "review"
                }
                .into();
            }
            "work-discard" => self.work.invalidate(),
            "work-invert" => {
                let w = &mut self.work;
                for i in &w.results {
                    let key = w.rows[*i].key.clone();
                    if !w.checked.remove(&key) {
                        w.checked.insert(key);
                    }
                }
                w.invalidate();
            }
            "work-apply" => {
                let reviewed = self
                    .work
                    .review
                    .as_ref()
                    .ok_or("Preview this selection before applying")?;
                let (check, next) = self.proposal()?;
                if reviewed.revision != check.revision || reviewed.changes != check.changes {
                    return Err("The selection has changed. Preview it again.".into());
                }
                match next {
                    Next::Stage(scene) => self.production.apply_scene(*scene)?,
                    Next::Layers(layers) => self.skin.apply_layers(layers)?,
                    Next::Effect(g) => {
                        self.effect.doc.edit(|a| {
                            *a = *g;
                            Ok(())
                        })?;
                        self.sync_graph(check.revision)?;
                    }
                }
                self.work.invalidate();
                self.work.message = "applied".into();
            }
            "work-locate" => {
                let key = self.work.key()?.to_owned();
                match self.mode {
                    Mode::Skin => self.skin.select(self.work.focus.ok_or("Missing layer")?)?,
                    Mode::Effect => {
                        let i = self
                            .effect
                            .doc
                            .asset()
                            .emitters
                            .iter()
                            .position(|v| v.name == key)
                            .ok_or("Unknown emitter")?;
                        self.effect.select(i * 4)?;
                    }
                    _ => self.production.locate(&key)?,
                }
                self.close_work()?;
            }
            _ => return Err("Unknown batch command".into()),
        }
        Ok(())
    }
    pub(super) fn batch_sheet(&self, s: &mut Sheet) {
        let w = &self.work;
        let field = self.batch_fields()[w.mode];
        s.facet = match self.mode {
            Mode::Stage if w.facet == 0 => "actors",
            Mode::Stage => "casts",
            _ => "",
        }
        .into();
        s.mode = field.code().into();
        if !field.example().is_empty() {
            s.field = field.code().into();
        }
        if let Some(row) = w.current() {
            s.title = row.title.clone();
            s.subtitle = row.key.clone();
        }
        s.preview = self.mode != Mode::Effect || self.effect.doc.asset().space == fx::Space::Canvas;
        s.action("preview", !w.checked.is_empty());
        s.action("apply", w.review.is_some());
        s.action("locate", w.current().is_some());
        s.action(
            if w.review.as_ref().is_some_and(|v| v.original) {
                "proposed"
            } else {
                "original"
            },
            w.review.is_some() && s.preview,
        );
        s.action("discard", w.review.is_some());
        s.action("invert", !w.results.is_empty());

        if field == Field::Material {
            s.pair("source", self.skin.batch_source().1);
        }
        if let Some(review) = &w.review {
            for (k, v) in &review.changes {
                s.line(
                    "",
                    format!("{k}     {}  →  {}", v.before, v.after),
                    if v.before == v.after { BLUE } else { WARM },
                );
            }
        } else {
            for key in &w.checked {
                s.line("selected", key, MINT);
            }
            if w.checked.is_empty() {
                if let Some(row) = w.current() {
                    s.line("source", &row.description, BLUE);
                }
                s.pair("available", w.rows.len());
            }
        }
    }
}
