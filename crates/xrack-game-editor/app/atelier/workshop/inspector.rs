use super::*;
use atelier_ui::WorkRow;

impl Sheet {
    pub(super) fn dot(&mut self, [x, y]: art::Point, tone: u32, radius: f64) {
        self.pins.push(StrokeDot {
            x: x.into(),
            y: y.into(),
            radius,
            tone: Color(tone),
        });
    }
    pub(super) fn plot(&mut self, values: impl Iterator<Item = (u64, f32, bool)>) {
        let data = values.collect::<Vec<_>>();
        let (Some(&(from, _, _)), Some(&(to, _, _))) = (data.first(), data.last()) else {
            return;
        };
        self.span = Some((from, to));
        let low = data.iter().map(|v| v.1).fold(0., f32::min);
        let high = data.iter().map(|v| v.1).fold(0., f32::max);
        let mut last = None;
        let mut marker = None;
        for (tick, value, stop) in data {
            let x = 512. * (tick - from) as f32 / (to - from).max(1) as f32;
            let y = 42. - 34. * (value - low) / (high - low).max(0.001);
            if let Some(at) = last {
                line(&mut self.graph, at, [x, y]);
            }
            if stop && marker != Some(x.round() as u32) {
                self.graph_marks.push(StrokeDot {
                    x: x.into(),
                    y: 6.,
                    radius: 2.5,
                    tone: Color(WARM),
                });
                marker = Some(x.round() as u32);
            }
            last = Some([x, y]);
        }
    }
}
impl Session {
    pub(super) fn project(&self, q: art::Point) -> art::Point {
        if self.mode == Mode::Stage {
            let scene = &self.production.player.plan.scene;
            let c = self.production.player.frame.camera;
            let zoom = (512. / scene.view[0]).min(197.12 / scene.view[1]);
            translate([256., 98.56], scale(difference(q, c), zoom))
        } else {
            scale(q, 0.64)
        }
    }
    pub(super) fn sheet(&self, tab: Tab) -> Result<Sheet> {
        let mut sheet = Sheet::default();
        match tab {
            Tab::Assets => {
                let m = self.work.pane.as_str();
                for (k, active) in [
                    ("catalog", m.is_empty()),
                    ("exchange", m == "exchange"),
                    ("recook", m == "recook"),
                    ("repair", m == "repair"),
                ] {
                    sheet.shortcut(k, active);
                }
                if m.is_empty() {
                    self.asset_sheet(&mut sheet);
                } else {
                    self.maintenance_sheet(&mut sheet);
                }
            }
            Tab::Batch => self.batch_sheet(&mut sheet),

            Tab::Groups => {
                let mode = self.work.pane.as_str();
                for (code, active) in [
                    ("graph", mode.is_empty()),
                    ("wgsl", mode == "wgsl"),
                    ("data", mode == "data"),
                    ("generate", matches!(mode, "generate" | "recipe")),
                    ("fluid", self.work.fluid_mode()),
                ] {
                    sheet.shortcut(code, active);
                }
                if mode.is_empty() {
                    self.group_sheet(&mut sheet)?;
                } else if self.work.gallery_mode() {
                    self.gallery_sheet(&mut sheet);
                } else {
                    self.extension_sheet(&mut sheet);
                }
            }

            Tab::Space => self.space_sheet(&mut sheet)?,
            Tab::Motion => {
                let mode = self.work.pane.as_str();
                sheet.shortcut("analyze", mode.is_empty());
                if self.mode == Mode::Skin {
                    sheet.shortcut("machine", mode == "machine");
                    sheet.shortcut("retarget", mode == "retarget");
                } else {
                    sheet.shortcut("sequencer", mode == "sequencer");
                }
                if mode.is_empty() {
                    self.motion_sheet(&mut sheet);
                } else {
                    self.author_sheet(&mut sheet)?;
                }
            }

            Tab::Monitor => {
                let active = self.work.live.device;
                sheet.shortcut("counters", !active);
                sheet.shortcut("device", active);
                if active {
                    self.gpu_sheet(&mut sheet);
                } else {
                    self.monitor_sheet(&mut sheet);
                }
            }
        }
        Ok(sheet)
    }
    pub(in super::super) fn publish_work(&self, ui: &mut AtelierDesk) -> Result<()> {
        let w = &self.work;
        ui.set_work_opened(w.active());
        ui.set_work_busy(w.worker.is_some() || w.maintenance.busy() || w.gallery.worker.is_some());
        ui.set_work_preview_hz(
            w.gallery
                .preview
                .as_ref()
                .map_or(60, |p| i64::from(p.frequency)),
        );
        ui.set_work_preview_tick(if w.gallery_mode() {
            w.gallery.preview.as_ref().map_or(0, |p| p.tick as i64)
        } else {
            -1
        });
        ui.set_work_running(
            w.maintenance.busy()
                || w.gallery_running()
                || w.goal.is_some()
                || w.live.running
                || w.live.drain > 0,
        );
        ui.set_work_gpu(w.live.device);
        ui.set_work_pane(w.pane.clone());
        ui.set_work_code(w.code.clone());
        ui.set_work_copying(w.transfer.is_some());
        ui.set_work_copied(w.transfer.as_ref().map_or(0, |v| v.done()) as i64);
        ui.set_work_pending(w.transfer.as_ref().map_or(0, |v| v.total) as i64);

        let Some(tab) = w.tab else { return Ok(()) };
        let s = self.sheet(tab)?;
        ui.set_work_tab(tab as i64);
        ui.set_work_title(s.title);
        ui.set_work_subtitle(s.subtitle);
        ui.set_work_facet(s.facet);
        ui.set_work_option(s.mode);
        ui.set_work_option_id((w.mode + 1) as i64);
        ui.set_work_query(w.query.clone());
        ui.set_work_value(w.value.clone());
        ui.set_work_extra(w.extra.clone());
        ui.set_work_input(s.field);
        ui.set_work_aux(s.extra);
        ui.set_work_status(w.message.clone());
        ui.set_work_count(w.results.len() as i64);
        ui.set_work_total(w.rows.len() as i64);
        ui.set_work_marked(w.checked.len() as i64);
        ui.set_work_page((w.page + 1) as i64);
        ui.set_work_pages(w.page_count() as i64);
        ui.set_work_preview(s.preview);
        let source = if w.gallery_mode() {
            w.gallery.preview.as_ref().map(|p| p.name.clone())
        } else {
            w.review
                .as_ref()
                .filter(|v| !v.original)
                .and_then(|v| v.preview.as_ref())
                .map(|v| v.0.clone())
        };
        ui.set_work_source(source.unwrap_or_else(|| match self.mode {
            Mode::Stage => self.production.binding.clone(),
            Mode::Skin => self.skin.binding.clone(),
            Mode::Effect => self.effect.binding.clone(),
            _ => String::new(),
        }));

        ui.set_work_path(s.overlay);
        ui.set_work_dots(s.pins);
        ui.set_work_cards(s.cards);
        ui.set_work_plot(s.graph);
        ui.set_work_flags(s.graph_marks);
        let interval = s.span.unwrap_or_default();
        ui.set_work_from(interval.0 as i64);
        ui.set_work_to(interval.1 as i64);
        ui.set_work_actions(s.actions);
        ui.set_work_shortcuts(s.shortcuts);
        ui.set_work_lines(s.lines);
        ui.set_work_dials(w.dials());
        ui.set_work_rows(
            w.results
                .iter()
                .skip(w.page * PAGE)
                .take(PAGE)
                .map(|&i| {
                    let r = &w.rows[i];
                    WorkRow {
                        id: i as i64,
                        title: r.title.clone(),
                        detail: r.description.clone(),
                        amount: r.amount.clone(),
                        tone: Color(r.tone),
                        marked: w.checked.contains(&r.key),
                        active: if tab == Tab::Motion && w.facet == 1 {
                            r.key == self.tick.to_string()
                        } else {
                            w.focus == Some(i)
                        },
                        fraction: r.fraction.into(),
                    }
                })
                .collect(),
        );
        Ok(())
    }
    pub(in super::super) fn work_summary(&self, full: bool) -> serde_json::Value {
        let w = &self.work;
        let Some(tab) = w.tab else {
            return serde_json::Value::Null;
        };
        let mut data = json!({
            "panel":TABS[tab as usize],"matches":w.results.len(),"total":w.rows.len(),
            "marked":w.checked,"selection":w.current().map(|v|&v.key),
            "selected_name":w.current().map(|v|&v.title),"filter":w.query,"page":w.page+1,
            "pages":w.page_count(),"message":w.message,"tick":self.tick,
        });

        data["rows"] = json!(
            w.results
                .iter()
                .skip(if full { 0 } else { w.page * PAGE })
                .take(if full { usize::MAX } else { PAGE })
                .map(|&i| {
                    let r = &w.rows[i];
                    json!({"key":r.key,"name":r.title,"detail":r.description,"value":r.amount})
                })
                .collect::<Vec<_>>()
        );
        data["pane"] = json!(&w.pane);
        if w.gallery_mode() {
            data["gallery"] = w.gallery_data();
        }
        if !w.pane.is_empty() && full {
            data["draft"] = json!(&w.code);
        }
        if let Ok(s) = self.sheet(tab) {
            data["facet"] = json!(s.facet);
            data["option"] = json!(s.mode);
            data["readings"] = json!(
                s.lines
                    .iter()
                    .map(|v| (&v.topic, &v.detail))
                    .collect::<Vec<_>>()
            );
        }
        match tab {
            Tab::Batch => data["review"] = json!(w.review.as_ref().map(|r| &r.changes)),

            Tab::Monitor if w.live.device => {
                data["device"] = self.gpu_json();
                data["solo"] = json!(w.solo);
            }
            Tab::Monitor => {
                data["solo"] = json!(w.solo);
                data["simulation"] = json!("cpu");
                data["capture"] = json!(w.monitor);
            }
            Tab::Motion => {
                data["reference"] = json!(w.reference);
                if let Some(preview) = &w.mapping {
                    data["mapping"] = json!(preview.report);
                }
                if let Some(trace) = &w.motion {
                    data["probe"] = json!(trace.target);
                    data["sample"] = json!(trace.frames.iter().find(|v| v.tick == self.tick));
                    data["stops"] = json!(
                        trace
                            .frames
                            .iter()
                            .filter(|v| v.breakpoint(w.mode))
                            .map(|v| v.tick)
                            .collect::<Vec<_>>()
                    );
                    if full {
                        data["frames"] = json!(trace.frames);
                    }
                }
            }
            Tab::Assets => {
                data["copy"] = json!(w.copied);
                if !w.pane.is_empty() {
                    data["maintenance"] = w.maintenance.report();
                }
                if let Some(idx) = &w.catalog {
                    data["index"] = json!({"bytes":idx.total_bytes,"skipped":idx.skipped,"refreshed":idx.refreshed,"reused":idx.reused,
                    "issues":idx.entries.values().filter(|v|v.problem.is_some()).count()});
                    if full {
                        data["assets"]=json!(idx.entries.iter().map(|(k,v)|json!({"path":k,"bytes":v.bytes,"uses":v.dependencies,"owners":v.users,"problem":v.problem})).collect::<Vec<_>>());
                    }
                }
            }
            _ => {}
        }
        data
    }
    pub(in super::super) fn export_report(&mut self, path: &Path) -> Result<()> {
        if !self.work.active() {
            return Err("Open a production panel".into());
        }
        required(path, "json")?;
        let report = self.work_summary(true);
        atelier::publish(path, &serde_json::to_vec_pretty(&report).map_err(err)?)?;
        self.work.message = "exported".into();
        Ok(())
    }
}
