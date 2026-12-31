//! Author named WGSL functions and typed data grids without leaving the
//! graph. Candidate text is a draft until it compiles against every caller.
use super::*;
use fx::{DataGrid, Datum, Input, Kernel, KernelSource, Operation, Sampling, Table};
const FUNCTION: &str = "fn grade(tint: vec4f, power: f32) -> vec4f {\n    let glow = smoothstep(0.0, 1.0, power);\n    return vec4f(tint.rgb * glow, tint.a);\n}";
fn grid_example() -> String {
    let grid = DataGrid {
        size: [2, 1, 1],
        sampling: Sampling::Linear,
        element: fx::FieldType::Color,
        values: vec![[0.04, 0.55, 0.94, 1.], [1., 0.36, 0.12, 1.]],
    };
    pose::json(&grid)
}
impl Session {
    pub(super) fn start_extension(&mut self, pane: &str) -> Result<()> {
        self.work.pane = pane.into();
        self.work.gallery.preview = None;
        self.work.gallery.worker = None;
        self.work.checked.clear();
        self.work.mode = 0;
        self.work.focus = None;
        self.work.page = 0;
        self.work.query.clear();
        self.work.extra.clear();
        self.work.wire = None;
        self.work.message.clear();
        self.relist()?;
        self.extension_pick();
        Ok(())
    }
    pub(super) fn extension_pick(&mut self) {
        let asset = self.effect.doc.asset();
        let key = self.work.current().map(|r| r.key.clone());
        let (label, code) = match self.work.pane.as_str() {
            "wgsl" => key
                .as_ref()
                .and_then(|k| {
                    asset
                        .kernels
                        .get(k)
                        .map(|v| (k.clone(), v.expression.to_string()))
                })
                .unwrap_or_else(|| ("grade".into(), FUNCTION.into())),
            "data" => key
                .as_ref()
                .and_then(|k| match asset.tables.get(k) {
                    Some(Table::Data(v)) => Some((k.clone(), pose::json(v))),
                    _ => None,
                })
                .unwrap_or_else(|| ("lookup".into(), grid_example())),
            _ => return,
        };
        self.work.value = label;
        self.work.code = code;
    }
    pub(super) fn extension_rows(&self) -> Vec<Row> {
        let asset = self.effect.doc.asset();
        if self.work.pane == "wgsl" {
            asset
                .kernels
                .iter()
                .filter(|(_, k)| matches!(k.expression, KernelSource::Wgsl { .. }))
                .map(|(k, v)| {
                    let count = asset
                        .emitters
                        .iter()
                        .flat_map(|layer| {
                            [
                                fx::Stage::Spawn,
                                fx::Stage::Update,
                                fx::Stage::Impact,
                                fx::Stage::Death,
                            ]
                            .map(|s| layer.stage(s))
                        })
                        .chain(asset.subgraphs.values())
                        .flat_map(|stage| &stage.nodes)
                        .filter(|n| matches!(&n.kind,Operation::Kernel{function,..} if function==k))
                        .count();
                    Row::new(
                        k,
                        k,
                        format!("{:?}  →  {:?}", v.inputs, v.output),
                        format!("× {count}"),
                        MINT,
                    )
                })
                .collect()
        } else {
            asset
                .tables
                .iter()
                .filter_map(|(key, t)| {
                    let Table::Data(grid) = t else { return None };
                    let [x, y, z] = grid.size;
                    Some(Row::new(
                        key,
                        key,
                        format!("{:?}    ·   {:?}", grid.element, grid.sampling),
                        format!("{x} × {y} × {z}"),
                        PLUM,
                    ))
                })
                .collect()
        }
    }
    pub(super) fn extension_sheet(&self, s: &mut Sheet) {
        let w = &self.work;
        let shader = w.pane == "wgsl";
        s.title = w.value.clone();
        s.field = if shader { "fn-name" } else { "data-name" }.into();
        s.subtitle = if shader {
            "WGSL   /   f32 · vec2f · vec3f · vec4f"
        } else {
            "DataGrid   /   Index · Nearest · Linear"
        }
        .into();
        if !shader {
            s.extra = "coord".into();
        }
        let asset = self.effect.doc.asset();
        let status: Result<()> = if shader {
            Kernel::from_wgsl(&w.code).and_then(|def| {
                s.pair("signature", format!("{:?} → {:?}", def.inputs, def.output));
                let program = def.compile()?;
                s.pair(
                    "equations",
                    format!("{} / {}", program.ops.len(), fx::MAX_EQUATIONS),
                );
                Ok(())
            })
        } else {
            self.grid_source().and_then(|grid| {
                let point = self.point()?;
                s.pair("sample", format!("{:.4?}", grid.sample(point)));
                s.pair(
                    "capacity",
                    format!("{}  ·  {} B", grid.values.len(), grid.values.len() * 16),
                );
                if let Ok(value) = self.effect.timeline.state().sample_data(&w.value, point) {
                    s.line("recorded", format!("{value:.4?}"), MINT);
                }
                Ok(())
            })
        };
        if let Err(e) = &status {
            for line in e.lines().filter(|l| !l.trim().is_empty()).take(12) {
                s.line("problem", line, WARM);
            }
        }
        let ready = status.is_ok() && !w.value.trim().is_empty();
        let exists = if shader {
            asset.kernels.contains_key(&w.value)
        } else {
            asset.tables.contains_key(&w.value)
        };
        s.action("install", ready);
        s.action("insert-fn", ready);
        s.action("new-def", true);
        s.action("reload-def", exists);
        if !shader {
            s.action("stream", exists && ready);
        }
        s.action("graph", true);
    }
    fn grid_source(&self) -> Result<DataGrid> {
        let grid: DataGrid = serde_json::from_str(&self.work.code).map_err(err)?;
        grid.validate()?;
        Ok(grid)
    }
    fn point(&self) -> Result<fx::V4> {
        if self.work.extra.trim().is_empty() {
            return Ok([0.5; 4]);
        }
        let numbers: Vec<f32> = self
            .work
            .extra
            .split([',', ' '])
            .filter(|s| !s.is_empty())
            .map(|s| s.parse().map_err(err))
            .collect::<Result<_>>()?;
        if numbers.is_empty() || numbers.len() > 3 || !numbers.iter().all(|n| n.is_finite()) {
            return Err("Enter one to three finite coordinates".into());
        }
        let mut point = [0.; 4];
        point[..numbers.len()].copy_from_slice(&numbers);
        Ok(point)
    }
    pub(super) fn extension_command(&mut self, op: &str) -> Result<()> {
        let shader = self.work.pane == "wgsl";
        let name = self.work.value.trim().to_string();
        match op {
            "work-new-def" => {
                self.work.focus = None;
                self.extension_pick();
                let prefix = if shader { "grade" } else { "lookup" };
                self.work.value = (1..)
                    .map(|i| format!("{prefix}{i}"))
                    .find(|n| {
                        !self.effect.doc.asset().tables.contains_key(n)
                            && !self.effect.doc.asset().kernels.contains_key(n)
                    })
                    .ok_or("No free name")?;
                return Ok(());
            }
            "work-reload-def" => {
                self.work.focus_key(&name)?;
                self.extension_pick();
                return Ok(());
            }
            "work-stream" if !shader => {
                let grid = self.grid_source()?;
                let layout = self.effect.program.grid(&name)?.1;
                if (grid.size, grid.element, grid.sampling)
                    != (layout.size, layout.element, layout.sampling)
                {
                    return Err("Install the new grid shape before publishing samples".into());
                }
                let values = grid
                    .values
                    .iter()
                    .map(|v| grid.element.read(*v))
                    .collect::<Result<Vec<Datum>>>()?;
                let tick = self.effect.timeline.cursor();
                self.effect.timeline.schedule(
                    tick,
                    Command::Data(fx::DataWrite {
                        name,
                        first: 0,
                        values,
                    }),
                )?;
                self.effect.play(1)?;
                self.tick = self.effect.timeline.cursor();
                self.work.message = "streamed".into();
                return Ok(());
            }
            "work-install" | "work-insert-fn" => {}
            _ => return Err("Unknown graph extension action".into()),
        }
        let page = self.effect.page()?;
        let prior = self.effect.doc.revision();
        let kernel = shader
            .then(|| Kernel::from_wgsl(&self.work.code))
            .transpose()?;
        let data = (!shader).then(|| self.grid_source()).transpose()?;
        let point = if shader { [0.; 4] } else { self.point()? };
        let id = self.effect.doc.edit(|g| {
            let (kind, inputs) = if let Some(def) = kernel {
                let sockets = def.inputs.len() as u8;
                let values = def
                    .inputs
                    .iter()
                    .map(|kind| {
                        if *kind == fx::FieldType::Scalar {
                            Input::scalar(1.)
                        } else {
                            Input::Value([1.; 4])
                        }
                    })
                    .collect::<Vec<_>>();
                g.kernels.insert(name.clone(), def);
                (
                    Operation::Kernel {
                        function: name.clone(),
                        sockets,
                    },
                    values,
                )
            } else {
                g.tables
                    .insert(name.clone(), Table::Data(data.ok_or("Invalid table")?));
                (Operation::Lookup(name.clone()), vec![Input::Value(point)])
            };
            if op == "work-install" {
                return Ok(None);
            }
            let graph = match &page {
                Page::Layer(label, stage) => g
                    .emitters
                    .iter_mut()
                    .find(|l| l.name == *label)
                    .ok_or("Missing emitter")?
                    .stage_mut(*stage),
                Page::Group(group) => g.subgraphs.get_mut(group).ok_or("Unknown group")?,
            };
            Ok(Some(graph.push(kind, inputs)))
        })?;
        self.sync_graph(prior)?;
        if let Some(id) = id {
            self.effect.selected = id;
            self.work.pane.clear();
            self.group_page(page)?;
            self.relist()?;
            self.work.focus_key(&id.to_string())?;
        } else {
            self.work.query.clear();
            self.relist()?;
            self.work.focus_key(&name)?;
        }
        self.work.message = "applied".into();
        Ok(())
    }
}
