//! A visual projection of the checked material graph. Selection and solo
//! preview never change the shader entry saved in the resource.
use super::{Color, MaterialGraph, Rc, RefCell, SceneScope, State, io};
use material_ui::{MatCard, MatSocket, MaterialDesk};
use std::fmt::Write;
use xrack_game::graph::NodeKind;
use xrack_game_editor::resources::material::{self, GraphEdit};

#[derive(Default)]
pub(super) struct Cursor {
    pub(super) active: u32,
    source: Option<u32>,
    solo: bool,
    images: RefCell<xrack_game_editor::assets::Images>,
}
impl Cursor {
    pub(super) fn image(
        &self,
        doc: &xrack_game_editor::resources::AssetDocument,
        key: &str,
    ) -> Option<xrack_runtime::TextureData2D> {
        let mut cache = self.images.borrow_mut();
        if let Some(data) = cache.get(key) {
            return Some(data.clone());
        }
        let data = xrack_game_editor::assets::image(&doc.sibling_image(key).ok()?).ok()?;
        if cache.len() >= 8 {
            cache.clear();
        }
        cache.insert(key.into(), data.clone());
        Some(data)
    }
    pub(super) fn selected(&self, model: &MaterialGraph) -> u32 {
        model
            .graph
            .node(self.active)
            .map_or(model.graph.entry, |n| n.id)
    }
}
fn command(s: &mut State, op: &str, id: i64, port: i64, x: f64, y: f64) -> io::Result<()> {
    let id = u32::try_from(id).map_err(io::Error::other)?;
    let graph = s.doc.material()?;
    let selected = s.graph.selected(&graph);
    let edit = match op {
        "add" => GraphEdit::Add(id),
        "move" => {
            if !x.is_finite() || !y.is_finite() {
                return Err(io::Error::other("Invalid node position"));
            }
            if x.hypot(y) < 3. {
                s.graph.active = id;
                s.graph.solo = false;
                return Ok(());
            }
            GraphEdit::Move(id, x.round() as i32, y.round() as i32)
        }
        "source" => {
            if graph.graph.node(id).is_none() {
                return Err(io::Error::other("Node no longer exists"));
            }
            s.graph.source = if s.graph.source == Some(id) {
                None
            } else {
                Some(id)
            };
            s.graph.active = id;
            return Ok(());
        }
        "wire" => {
            let source = if x > 0. {
                Some(x as u32)
            } else {
                s.graph.source
            };
            GraphEdit::SetInput {
                target: id,
                port: usize::try_from(port).map_err(io::Error::other)?,
                source,
            }
        }
        "duplicate" => GraphEdit::Duplicate(selected),
        "delete" => GraphEdit::Delete(selected),
        "arrange" => GraphEdit::Arrange,
        "output" => GraphEdit::Output(selected),
        "disconnect" => {
            let mut m = graph;
            m.graph
                .wires
                .retain(|w| w.from != selected && w.to != selected);
            s.doc.replace(super::Inspection::collect(&m).stored)?;
            s.graph.source = None;
            return Ok(());
        }
        "solo" => {
            if !s.graph.solo {
                let mut check = graph;
                check.graph.entry = selected;
                check.surface_program().map_err(io::Error::other)?;
            }
            s.graph.solo = !s.graph.solo;
            return Ok(());
        }
        _ => return Err(io::Error::other("Unknown graph operation")),
    };
    if let Some(next) = s.doc.graph_edit(edit)? {
        s.graph.active = next;
    }
    s.graph.source = None;
    s.graph.solo = false;
    Ok(())
}
pub(super) fn publish(ui: &mut MaterialDesk, s: &State) -> io::Result<MaterialGraph> {
    let mut material = s.doc.material()?;
    let g = &material.graph;
    let focus = s.graph.selected(&material);
    let mut cards = Vec::new();
    let mut pins = Vec::new();
    let mut wires = String::new();
    for node in &g.nodes {
        let (x, y) = (f64::from(node.x), f64::from(node.y));
        let inputs = node.kind.material_inputs().unwrap_or(0);
        let (shade, detail) = match &node.kind {
            NodeKind::Color([r, g, b]) => (
                u32::from_be_bytes([*r, *g, *b, 255]),
                format!("#{r:02X}{g:02X}{b:02X}"),
            ),
            NodeKind::Texture { image, .. } | NodeKind::NormalMap { image, .. } => (
                0x95adffff,
                image
                    .key()
                    .unwrap_or_default()
                    .trim_end_matches(".xrtex")
                    .to_string(),
            ),
            NodeKind::Finish {
                roughness, metal, ..
            } => (0x68dcc0ff, format!("R {roughness}  M {metal}")),
            NodeKind::Checker(n) | NodeKind::Stripes(n) | NodeKind::Mix(n) => {
                (0xbd97efff, format!("× {n}"))
            }
            _ => (0x7caee9ff, format!("#{}", node.id)),
        };
        cards.push(MatCard {
            key: node.id.into(),
            x,
            y,
            name: material::node_type(&node.kind).to_owned(),
            detail: if node.id == g.entry {
                format!("◆ {detail}")
            } else {
                detail
            },
            selected: node.id == focus,
            source: s.graph.source == Some(node.id),
            target: matches!(node.kind, NodeKind::Finish { .. }),
            shade: Color(shade),
            height: 62. + inputs as f64 * 24.,
        });
        for slot in 0..inputs {
            let at = material::input(g, node.id, slot).and_then(|key| g.node(key));
            let top = y + 54. + 24. * slot as f64;
            if let Some(src) = at {
                let a = f64::from(src.x) + 152.;
                let b = f64::from(src.y) + 31.;
                let px = x + 8.;
                let py = top + 10.;
                let curve = ((px - a).abs() * 0.47).max(38.);
                let _ = write!(
                    wires,
                    "M{a:.2} {b:.2} C{:.2} {b:.2} {:.2} {py:.2} {px:.2} {py:.2} ",
                    a + curve,
                    px - curve
                );
            }
            pins.push(MatSocket {
                key: node.id.into(),
                port: slot as i64,
                x,
                y: top,
                label: material::pin_label(&node.kind, slot).to_owned(),
                connected: at.is_some(),
            });
        }
    }
    ui.set_cards(cards);
    ui.set_sockets(pins);
    ui.set_wires(wires);
    ui.set_cable(
        s.graph
            .source
            .filter(|id| g.node(*id).is_some())
            .unwrap_or(0)
            .into(),
    );
    ui.set_solo(s.graph.solo);
    if s.graph.solo {
        material.graph.entry = focus;
    }
    Ok(material)
}
pub(super) fn connect(
    ui: &MaterialDesk,
    state: Rc<RefCell<State>>,
    scope: &mut SceneScope,
    publish: fn(&mut MaterialDesk, &State) -> io::Result<()>,
) {
    let functions = state.clone();
    scope.keep(
        ui.function_file()
            .connect_component(ui.as_weak(), move |ui, (op, path)| {
                let mut s = functions.borrow_mut();
                let result = (|| -> io::Result<()> {
                    let file = std::path::Path::new(path);
                    let selected = s.graph.selected(&s.doc.material()?);
                    let second = s.graph.source.filter(|&id| id != selected);
                    let id = match op.as_str() {
                        "export" => return s.doc.export_function(selected, file),
                        "insert" => s.doc.insert_function(file, [None, None], None)?,
                        "wrap" => {
                            s.doc
                                .insert_function(file, [Some(selected), second], Some(selected))?
                        }
                        _ => return Err(io::Error::other("Unknown material function command")),
                    };
                    s.graph = Cursor {
                        active: id,
                        ..Default::default()
                    };
                    publish(ui, &s)
                })();
                ui.set_failure(result.err().map_or_else(String::new, |e| e.to_string()));
            }),
    );
    let images = state.clone();
    scope.keep(
        ui.pick_image()
            .connect_component(ui.as_weak(), move |ui, (path, normal)| {
                let mut s = images.borrow_mut();
                let result = s
                    .doc
                    .add_image(std::path::Path::new(path), *normal)
                    .and_then(|id| {
                        s.graph = Cursor {
                            active: id,
                            ..Default::default()
                        };
                        publish(ui, &s)
                    });
                ui.set_failure(result.err().map_or_else(String::new, |e| e.to_string()));
            }),
    );
    scope.keep(
        ui.canvas()
            .connect_component(ui.as_weak(), move |ui, (op, id, port, x, y)| {
                let mut s = state.borrow_mut();
                let result = command(&mut s, op, *id, *port, *x, *y).and_then(|_| publish(ui, &s));
                ui.set_failure(result.err().map_or_else(String::new, |e| e.to_string()));
            }),
    );
}
