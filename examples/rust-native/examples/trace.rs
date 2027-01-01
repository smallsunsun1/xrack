//! A native control with Rust-only samples and retained drawing commands.
//! Click the curve to change its tint. The button replaces the sample data.
use std::{cell::RefCell, rc::Rc};
use xrack::{
    Color, CustomItem, CustomItemContext, CustomItemDrawing, CustomItemEvent, CustomItemRect,
    EmbeddedPointer, EventResult, PaintGeometry, PaintMaterial, PaintNode, PaintNodeContext,
    PaintVertex,
    layout::Point,
    ui::{self, Button, Property, Text, Window, px},
};
use xrack_macros::XRackItem;

const TEAL: Color = Color(0x0a7869ff);
const PURPLE: Color = Color(0x7148bfff);
const INK: Color = Color(0x153933ff);
const GRID_LINES: usize = 5;
const AREA: usize = GRID_LINES;
const LINE: usize = AREA + 1;
const MARKERS: usize = LINE + 1;

fn area_material(ink: Color) -> PaintMaterial {
    // Use the same vertical gradient across every triangle.
    PaintMaterial::Gradient {
        start: Color((ink.0 & 0xffffff00) | 0x65),
        end: Color(ink.0 & 0xffffff00),
    }
}

/// Adjacent trapezoids share their top and bottom vertices. A change
/// to the number of samples or the available size rebuilds this mesh.
fn area_mesh(
    points: &[[f32; 2]],
    baseline: f32,
) -> Result<PaintGeometry, xrack::PaintGeometryError> {
    let mut vertices = Vec::with_capacity(2 * points.len());
    let mut indices = Vec::with_capacity(6 * points.len().saturating_sub(1));
    for &[x, y] in points {
        let i = vertices.len() as u32;
        vertices.push(PaintVertex::new(x, y).with_uv(y / baseline.max(1.), 0.));
        vertices.push(PaintVertex::new(x, baseline).with_uv(1., 0.));
        if i >= 2 {
            indices.extend([i - 2, i - 1, i, i, i - 1, i + 1]);
        }
    }
    PaintGeometry::new(vertices, indices)
}

#[derive(PartialEq)]
struct Samples {
    second: bool,
    values: Vec<f32>,
}

fn samples(second: bool) -> Samples {
    let points = if second {
        [
            0.48, 0.41, 0.32, 0.44, 0.53, 0.42, 0.66, 0.74, 0.71, 0.50, 0.62, 0.78, 0.66,
        ]
    } else {
        [
            0.22, 0.35, 0.29, 0.60, 0.55, 0.68, 0.40, 0.48, 0.31, 0.44, 0.74, 0.84, 0.72,
        ]
    };
    Samples {
        second,
        values: points.into(),
    }
}

#[derive(XRackItem)]
#[xrack(accessible_name = "Change curve color")]
struct Trace {
    #[property(local, paint)]
    samples: Property<Samples>,
    #[property(local, paint)]
    alternate: Property<bool>,
    // A cache local to this mount. Neither Samples nor the cache needs an XR type.
    previous: RefCell<Option<(Rc<Samples>, [f32; 2])>>,
}

fn point(index: usize, sample: f32, count: usize, [w, h]: [f32; 2]) -> [f32; 2] {
    let last = count.saturating_sub(1).max(1) as f32;
    [5. + (w - 10.) * index as f32 / last, h * (1. - sample)]
}

// The x positions and indices are fixed while the sample count and size
// stay the same. Updating the area leaves the previous snapshot intact.
fn edit_samples(node: &mut PaintNode, old: &Samples, next: &Samples, size: [f32; 2]) -> bool {
    let count = next.values.len();
    if old.values.len() != count {
        return false;
    }
    for (i, (&before, &sample)) in old.values.iter().zip(&next.values).enumerate() {
        if before == sample {
            continue;
        }
        let [x, y] = point(i, sample, count, size);
        let Some(CustomItemDrawing::Mesh { geometry, .. }) = node.get_mut(AREA) else {
            return false;
        };
        let v = PaintVertex::new(x, y).with_uv(y / size[1].max(1.), 0.);
        if geometry.update_vertices(2 * i, &[v]).is_err() {
            return false;
        }
        let Some(CustomItemDrawing::Polyline { points, .. }) = node.get_mut(LINE) else {
            return false;
        };
        let Some(p) = points.get_mut(i) else {
            return false;
        };
        *p = [x, y];
        let Some(CustomItemDrawing::Circles { circles, .. }) = node.get_mut(MARKERS) else {
            return false;
        };
        let Some(dot) = circles.get_mut(i) else {
            return false;
        };
        dot[1] = y;
    }
    true
}

impl CustomItem for Trace {
    fn update_paint_node(&self, cx: PaintNodeContext<'_>, node: &mut PaintNode) {
        let data = self.samples.shared();
        let size = [cx.bounds.width, cx.bounds.height];
        let ink = if self.alternate.get() { PURPLE } else { TEAL };
        let current = self
            .previous
            .borrow()
            .as_ref()
            .is_some_and(|(old, bounds)| {
                *bounds == size
                    && node.len() == MARKERS + 1
                    && (Rc::ptr_eq(old, &data) || edit_samples(node, old, &data, size))
            });
        if current {
            node.set_material(AREA, area_material(ink));
            node.set_color(LINE, ink);
            node.set_color(MARKERS, ink);
            self.previous.replace(Some((data, size)));
            return;
        }
        let [w, h] = size;
        node.clear();
        for i in 0..GRID_LINES {
            node.fill(
                CustomItemRect::new(0., (h - 1.) * i as f32 / (GRID_LINES - 1) as f32, w, 1.),
                Color(0xd5e3dcff),
            );
        }
        let points: Vec<_> = data
            .values
            .iter()
            .enumerate()
            .map(|(i, &v)| point(i, v, data.values.len(), size))
            .collect();
        let Ok(area) = area_mesh(&points, h) else {
            return;
        };
        node.mesh(area, area_material(ink));
        let circles = points.iter().map(|[x, y]| [*x, *y, 4.5]).collect();
        node.push(CustomItemDrawing::Polyline {
            points,
            width: 3.,
            color: ink,
        });
        node.push(CustomItemDrawing::Circles {
            circles,
            color: ink,
        });
        self.previous.replace(Some((data, size)));
    }

    fn event_mut(&mut self, _: CustomItemContext<'_>, event: CustomItemEvent<'_>) -> EventResult {
        if matches!(event, CustomItemEvent::Activate) && self.alternate.set(!self.alternate.get()) {
            EventResult::Accept
        } else {
            EventResult::Reject
        }
    }
}

fn main() -> Result<(), String> {
    let data = Property::new(samples(false));
    let source = data.clone();
    let _registration = xrack::register_item(move || Trace {
        samples: source.clone(),
        alternate: Property::new(false),
        previous: RefCell::default(),
    })?;
    let app = ui::app(move || {
        let values = data.clone();
        Window::new()
            .title("Trace")
            .width(px(660))
            .height(px(370))
            .resizable(false)
            .background(Color(0xf8fbf8ff))
            .child(
                Text::new()
                    .x(px(32))
                    .y(px(26))
                    .width(px(360))
                    .height(px(38))
                    .text("Signal trace")
                    .font_size(px(26))
                    .font_weight(700)
                    .color(INK),
            )
            .child(
                Button::new()
                    .id("switch")
                    .x(px(488))
                    .y(px(25))
                    .width(px(140))
                    .height(px(38))
                    .text("Switch samples")
                    .background(INK)
                    .color(Color(0xffffffff))
                    .border_radius(px(9))
                    .on_clicked(move || {
                        values.set(samples(values.read(|d| !d.second)));
                    }),
            )
            .child(
                ui::item::<Trace>()
                    .id("plot")
                    .x(px(32))
                    .y(px(92))
                    .width(px(596))
                    .height(px(192)),
            )
            .child(
                Text::new()
                    .x(px(32))
                    .y(px(310))
                    .width(px(596))
                    .height(px(28))
                    .text("Click the plot to change its color.")
                    .font_size(px(15))
                    .color(Color(0x48675fff)),
            )
    });
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|arg| arg == "--snapshot") {
        let directory = args.next().ok_or("expected a snapshot directory")?;
        let path = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
        let mut view = xrack::offscreen_view(app, [1320, 740], 2.)?;
        view.snapshot()?.save_png(path.join("trace.png"))?;
        for (x, y, name) in [(310., 160., "tinted.png"), (540., 42., "samples.png")] {
            let point = Point { x, y };
            view.pointer(EmbeddedPointer::Move(point));
            view.pointer(EmbeddedPointer::Down(point));
            view.pointer(EmbeddedPointer::Up(point));
            view.pointer(EmbeddedPointer::Leave);
            view.snapshot()?.save_png(path.join(name))?;
        }
        return Ok(());
    }
    xrack::run(app)
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack::{GeometryHandle, ItemKind, Node};

    #[test]
    fn tint_shares_the_area_and_changed_samples_keep_the_mesh_stream() {
        let samples_in = Property::new(samples(false));
        let ink = Property::new(false);
        let control: Rc<dyn CustomItem> = Rc::new(Trace {
            samples: samples_in.clone(),
            alternate: ink.clone(),
            previous: RefCell::default(),
        });
        let handle = GeometryHandle::default();
        let mut scene = Node::new(ItemKind::CustomItem, None);
        scene.set_geometry_handle(&handle);
        let mut draw = |revision, width| {
            scene.write_input("revision", revision);
            scene.with_custom_item_paint(&control, [width, 192.], true, 2., |paint, _| {
                let CustomItemDrawing::Mesh { geometry, material } = &paint.drawings()[AREA] else {
                    panic!("missing trace mesh")
                };
                let CustomItemDrawing::Polyline { points, .. } = &paint.drawings()[LINE] else {
                    panic!("missing line")
                };
                let CustomItemDrawing::Circles { circles, .. } = &paint.drawings()[MARKERS] else {
                    panic!("missing markers")
                };
                for (i, &p) in points.iter().enumerate() {
                    assert_eq!(geometry.vertices()[i * 2].position, p);
                    assert_eq!(&circles[i][..2], &p);
                }
                (geometry.clone(), material.clone())
            })
        };
        let first = draw(0_i64, 596.);
        ink.set(true);
        let tinted = draw(1, 596.);
        assert_ne!(first.1, tinted.1);
        assert!(first.0.shares_storage_with(&tinted.0));
        let mut data = samples(false);
        data.values[3] = 0.25;
        samples_in.set(data);
        let patch = draw(2, 596.);
        assert_eq!(first.0.stream_id(), patch.0.stream_id());
        assert_eq!(first.0.indices(), patch.0.indices());
        assert_ne!(first.0.vertices()[6], patch.0.vertices()[6]);
        assert_eq!(first.0.vertices()[6], tinted.0.vertices()[6]);
        samples_in.set(samples(true));
        let changed = draw(3, 596.);
        assert_eq!(first.0.stream_id(), changed.0.stream_id());
        assert_ne!(draw(4, 600.).0.stream_id(), changed.0.stream_id());
        let mut shorter = samples(true);
        shorter.values.pop();
        samples_in.set(shorter);
        assert_eq!(draw(5, 600.).0.vertex_count(), changed.0.vertex_count() - 2);
    }
}
