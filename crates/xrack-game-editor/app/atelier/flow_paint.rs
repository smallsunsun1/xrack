//! Vector fields are ordinary graph data. A brush gesture only publishes
//! its edited grid at release and therefore costs one undo entry.
use super::*;
use fx::{Attribute, Grid, Input, Operation, VectorField};

pub(super) struct Pencil {
    pub name: String,
    pub radius: f32,
    pub force: f32,
    draft: Option<VectorField>,
    moved: bool,
}
fn selected(doc: &GraphEditor, emitter: usize) -> Option<(String, u32)> {
    doc.asset()
        .emitters
        .get(emitter)?
        .update
        .nodes
        .iter()
        .find_map(|n| match &n.kind {
            Operation::Field(name) => Some((name.clone(), n.id)),
            _ => None,
        })
}
impl effect::Emitter {
    pub fn field_toggle(&mut self) -> Result<()> {
        if self.pencil.take().is_some() {
            return Ok(());
        }
        let emitter = self.layer().ok_or("Choose an emitter")?;
        let step = [32. / self.scale, 28. / self.scale, 1.];
        if selected(&self.doc, emitter).is_none() {
            self.doc.edit(|graph| {
                let name = (0..32)
                    .map(|i| format!("flow-{i}"))
                    .find(|name| !graph.fields.contains_key(name))
                    .ok_or("Field budget exhausted")?;
                let grid = Grid {
                    size: [25, 11, 1],
                    origin: [-12. * step[0], -5. * step[1], 0.],
                    step,
                };
                graph
                    .fields
                    .insert(name.clone(), VectorField::from_fn(grid, |_| [0.; 3])?);
                let graph = &mut graph.emitters[emitter].update;
                let signal = graph.push(
                    Operation::Field(name),
                    [Input::Attribute(Attribute::Position)],
                );
                let dt = graph.push(Operation::Swizzle([2; 4]), [Input::Time]);
                let force = graph.push(
                    Operation::Multiply,
                    [Input::Socket(signal), Input::Socket(dt)],
                );
                let motion = graph.push(
                    Operation::Add,
                    [Input::Attribute(Attribute::Velocity), Input::Socket(force)],
                );
                graph.push(
                    Operation::Store(Attribute::Velocity),
                    [Input::Socket(motion)],
                );
                Ok(())
            })?;
        }
        let (name, id) = selected(&self.doc, emitter).ok_or("Missing flow node")?;
        self.select(emitter * 4 + 1)?;
        self.selected = id;
        self.pencil = Some(Pencil {
            name,
            radius: 58.,
            force: (474. / self.scale).clamp(0.01, 500.),
            draft: None,
            moved: false,
        });
        Ok(())
    }
    pub fn field_stroke(&mut self, phase: &str, p: art::Point, delta: art::Point) -> Result<()> {
        let vertical = self.effect_y();
        let center = self.effect_point(p);
        let brush = self.pencil.as_mut().ok_or("No field selected")?;
        if phase == "cancel" {
            brush.draft = None;
            brush.moved = false;
            return Ok(());
        }
        if phase == "begin" {
            brush.draft = Some(
                self.doc
                    .asset()
                    .fields
                    .get(&brush.name)
                    .ok_or("Unknown vector field")?
                    .clone(),
            );
            brush.moved = false;
        }
        let Some(field) = brush.draft.as_mut() else {
            return Ok(());
        };
        if phase == "move" {
            let mag = delta[0].hypot(delta[1]);
            if mag > 0.01 {
                let v = brush.force / mag;
                field.paint(
                    center,
                    brush.radius / self.scale,
                    [v * delta[0], vertical * v * delta[1], 0.],
                    0.87,
                )?;
                brush.moved = true;
            }
        }
        if phase == "end" {
            if !brush.moved {
                field.paint(center, brush.radius / self.scale, [0.; 3], 1.)?;
            }
            let committed = brush.draft.take().ok_or("Missing brush grid")?;
            let name = brush.name.clone();
            self.doc.edit(move |graph| {
                graph.fields.insert(name, committed);
                Ok(())
            })?;
        }
        Ok(())
    }
    pub fn field_display(&self, ui: &mut AtelierDesk) {
        let Some(brush) = &self.pencil else { return };
        let Some(field) = brush
            .draft
            .as_ref()
            .or_else(|| self.doc.asset().fields.get(&brush.name))
        else {
            return;
        };
        let mut arrows = String::new();
        let mut dots = vec![];
        for j in 0..11 {
            for i in 0..25 {
                let point = [16. + i as f32 * 32., 14. + j as f32 * 28.];
                let at = self.effect_point(point);
                let [vx, vy, _] = field.sample(at);
                let len = vx.hypot(vy);
                if len > 0.05 {
                    let axis = [vx / len, self.effect_y() * vy / len];
                    let side = [-axis[1], axis[0]];
                    let end = translate(point, scale(axis, (2. + len * 3.2).min(32.)));
                    line(&mut arrows, point, end);
                    for sign in [-1., 1.] {
                        line(
                            &mut arrows,
                            end,
                            translate(translate(end, scale(axis, -5.)), scale(side, sign * 3.)),
                        );
                    }
                }
                dots.push(StrokeDot {
                    x: point[0].into(),
                    y: point[1].into(),
                    radius: 1.7,
                    tone: Color(if len > 0.05 { panel::MINT } else { 0x596c8366 }),
                });
            }
        }
        ui.set_mesh_path(arrows);
        ui.set_dots(dots);
        ui.set_guide(true);
    }
}
