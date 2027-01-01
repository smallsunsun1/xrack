//! A chart drawn entirely by an application. Drag to inspect the series.
//! The plot and the cursor use the same public commands as other controls.
use std::path::{Path, PathBuf};
use xrack::{
    Color, CustomItem, CustomItemContext, CustomItemData, CustomItemEvent, CustomItemRect as Rect,
    CustomItemRole, EmbeddedPointer, EventResult, PaintNode, PaintNodeContext, PointerEventKind,
    SliderRange,
    layout::Point,
    ui::{self, Button, Property, Text, Window, px},
};
use xrack_macros::XRackItem;

const COUNT: usize = 500;
const INK: Color = Color(0x142e43ff);
const SUBTLE: Color = Color(0x516979ff);
const UP: Color = Color(0x008979ff);
const DOWN: Color = Color(0xd45e42ff);

#[derive(PartialEq, Eq)]
enum Part {
    Grid,
    Prices,
    Cursor,
}

#[derive(Clone, XRackItem)]
#[xrack(accessible_name = "Price history, by interval")]
struct Chart {
    #[property(local, paint)]
    alternate: Property<bool>,
    #[property(local, paint)]
    cursor: Property<Option<usize>>,
}

// Deterministic sample data. Each candle starts at the previous close.
fn price(index: usize, alternate: bool) -> f32 {
    let x = index as f32 + if alternate { 154. } else { 0. };
    102. + (x * 0.022).sin() * 10.
        + (x * 0.073).cos() * 5.
        + (x * 0.31).sin() * 2.7
        + (x * 1.57).sin() * 1.6
        + (x * 2.46).cos() * 1.2
        + x * 0.024
}

fn height_at(price: f32, h: f32) -> f32 {
    ((140. - price) * h / 60.).round().clamp(2., h - 2.)
}

fn draw_prices(p: &mut PaintNode, b: Rect, alternate: bool) {
    let step = b.width / COUNT as f32;
    for i in 0..COUNT {
        let open = height_at(price(i, alternate), b.height);
        let close = height_at(price(i + 1, alternate), b.height);
        let top = open.min(close);
        let height = (open - close).abs().max(1.);
        let wick = 2. + (i * 13 % 7) as f32;
        let x = (i as f32 * step).round();
        let color = if close <= open { UP } else { DOWN };
        p.fill(Rect::new(x, top - wick, 1., height + wick * 2.), color);
        p.fill(Rect::new(x, top, step.round().max(1.), height), color);
    }
}

impl CustomItem for Chart {
    fn update_paint_node(&self, cx: PaintNodeContext<'_>, node: &mut PaintNode) {
        let b = cx.bounds;
        if b.width < 1. || b.height < 4. {
            node.clear();
            return;
        }
        let alternate = self.alternate.get();
        let mut parts = cx.parts(node);
        parts.retain_part(Part::Grid, (), |p| {
            for line in 1..6 {
                let y = (b.height * line as f32 / 6.).round();
                p.fill(Rect::new(0., y, b.width, 1.), Color(0xdce5ecff));
            }
        });
        parts.retain_part(Part::Prices, alternate, |p| draw_prices(p, b, alternate));
        if let Some(index) = self.cursor.get() {
            parts.retain_part(Part::Cursor, (index, alternate), |p| {
                let x = ((index as f32 + 0.5) * b.width / COUNT as f32).floor();
                let y = height_at(price(index + 1, alternate), b.height);
                p.fill(Rect::new(x, 0., 1., b.height), INK);
                p.fill(Rect::new(0., y, b.width, 1.), INK);
            });
        }
        if let Err(error) = parts.finish() {
            eprintln!("Cannot draw chart: {error}");
        }
    }

    fn role(&self, _: CustomItemData<'_>) -> CustomItemRole {
        let current = self.cursor.get().unwrap_or(COUNT - 1) + 1;
        CustomItemRole::Slider(SliderRange::linear(1., COUNT as f64, current as f64, 1.))
    }

    fn event_mut(&mut self, cx: CustomItemContext<'_>, event: CustomItemEvent<'_>) -> EventResult {
        let selection = match event {
            CustomItemEvent::Pointer(e) => match e.kind {
                PointerEventKind::Down | PointerEventKind::Move if e.inside => {
                    let t = e.x.0 / f64::from(cx.placement.bounds.width.max(1.));
                    Some(((t * COUNT as f64) as usize).min(COUNT - 1))
                }
                _ => None,
            },
            CustomItemEvent::SetValue(v) => Some((v as usize).saturating_sub(1).min(COUNT - 1)),
            _ => return EventResult::Reject,
        };
        self.cursor.set(selection);
        EventResult::Accept
    }
}

impl Chart {
    fn new() -> Self {
        Self {
            alternate: Property::new(false),
            cursor: Property::new(None),
        }
    }

    fn summary(&self) -> String {
        let alt = self.alternate.get();
        let i = self.cursor.get().unwrap_or(COUNT - 1);
        let open = price(i, alt);
        let close = price(i + 1, alt);
        let name = if alt { "B" } else { "A" };
        format!(
            "Series {name}      Interval {} / {COUNT}      Open {open:.2}      Close {close:.2}      Change {:+.2}",
            i + 1,
            close - open
        )
    }

    fn window(&self) -> Result<(xrack::CustomItemRegistration, ui::App), String> {
        // The header observes the same two properties as this one mounted plot.
        let item = self.clone();
        let registration = xrack::register_item(move || item.clone())?;
        let state = self.clone();
        let app = ui::app(move || {
            let header = state.clone();
            let switch = state.alternate.clone();
            let mut window = Window::new()
                .title("Candles")
                .width(px(1112))
                .height(px(500))
                .resizable(false)
                .background(Color(0xf9fbfcff))
                .child(
                    Text::new()
                        .x(px(32))
                        .y(px(20))
                        .width(px(600))
                        .height(px(42))
                        .font_weight(700)
                        .font_size(px(28))
                        .color(INK)
                        .text("Price history"),
                )
                .child(
                    Text::new()
                        .x(px(32))
                        .y(px(61))
                        .width(px(790))
                        .height(px(28))
                        .font_size(px(16))
                        .color(SUBTLE)
                        .text(ui::binding(move || header.summary())),
                )
                .child(
                    Button::new()
                        .id("change")
                        .x(px(902))
                        .y(px(30))
                        .width(px(178))
                        .height(px(41))
                        .text("Switch series")
                        .background(INK)
                        .color(Color(0xffffffff))
                        .border_radius(px(9))
                        .on_clicked(move || {
                            switch.set(!switch.get());
                        }),
                )
                .child(
                    ui::item::<Chart>()
                        .id("prices")
                        .x(px(32))
                        .y(px(100))
                        .width(px(1000))
                        .height(px(324))
                        .focusable(true),
                );
            for line in 1..6 {
                window = window.child(
                    Text::new()
                        .x(px(1048))
                        .y(px(90 + line * 54))
                        .width(px(50))
                        .height(px(20))
                        .font_size(px(13))
                        .color(SUBTLE)
                        .text((140 - line * 10).to_string()),
                );
            }
            window.child(Text::new().x(px(32)).y(px(438)).width(px(1000)).height(px(28))
                .font_size(px(14)).color(SUBTLE).text("Simulated data     ·     Drag to inspect an interval. Release to clear the crosshair."))
        });
        Ok((registration, app))
    }

    fn preview(&self, folder: Option<&Path>) -> Result<(), String> {
        let (_registration, app) = self.window()?;
        let mut view = xrack::offscreen_view(app, [1112, 500], 1.)?;
        let take = |view: &mut xrack::EmbeddedView, name: &str| -> Result<Vec<u8>, String> {
            let image = view.snapshot()?;
            if let Some(folder) = folder {
                image.save_png(folder.join(name))?;
            }
            Ok(image.rgba)
        };
        let first = take(&mut view, "candles.png")?;
        // The same contact ID delivers local pointer events throughout a drag.
        let begin = Point { x: 350., y: 280. };
        view.mouse_contact(1, EmbeddedPointer::Move(begin), Default::default());
        view.mouse_contact(1, EmbeddedPointer::Down(begin), Default::default());
        let pressed = take(&mut view, "pressed.png")?;
        let end = Point { x: 671., y: 240. };
        view.mouse_contact(1, EmbeddedPointer::Move(end), Default::default());
        let moved = take(&mut view, "inspect.png")?;
        // Probe the new vertical line away from text and grid lines.
        let at = (1112 * 105 + 671) * 4;
        if self.cursor.get() != Some(319)
            || pressed == first
            || moved == pressed
            || moved.get(at..at + 4) != Some(INK.0.to_be_bytes().as_slice())
        {
            return Err("crosshair did not follow the pointer".into());
        }
        view.mouse_contact(1, EmbeddedPointer::Up(end), Default::default());
        view.mouse_contact(1, EmbeddedPointer::Leave, Default::default());
        if self.cursor.get().is_some() || first != take(&mut view, "released.png")? {
            return Err("crosshair was not cleared".into());
        }
        let button = Point { x: 970., y: 48. };
        for e in [
            EmbeddedPointer::Move(button),
            EmbeddedPointer::Down(button),
            EmbeddedPointer::Up(button),
            EmbeddedPointer::Leave,
        ] {
            view.mouse_contact(2, e, Default::default());
        }
        let switched = take(&mut view, "series-b.png")?;
        if !self.alternate.get() || first == switched {
            return Err("series did not change".into());
        }
        Ok(())
    }
}

fn main() -> Result<(), String> {
    let chart = Chart::new();
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|a| a == "--snapshot") {
        let folder = PathBuf::from(args.next().ok_or("expected a directory")?);
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        return chart.preview(Some(&folder));
    }
    let (_registration, app) = chart.window()?;
    xrack::run(app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragging_only_records_the_cursor_and_releasing_removes_it() {
        use std::rc::Rc;
        use xrack::{GeometryHandle, ItemKind, Node, PaintPartStats};
        let state = Chart::new();
        let definition: Rc<dyn CustomItem> = Rc::new(state.clone());
        let handle = GeometryHandle::default();
        let mut scene = Node::new(ItemKind::CustomItem, None);
        scene.set_geometry_handle(&handle);
        let mut record = |revision: i64| {
            scene.write_input("revision", revision);
            scene.with_custom_item_paint(&definition, [1000., 324.], true, 1., |node, _| {
                let parts = node.retained_parts().unwrap();
                assert_eq!(parts.parts()[1].commands().len(), COUNT * 2);
                parts.stats()
            })
        };
        assert_eq!(record(0).recorded, 2);
        for i in 1..=12 {
            state.cursor.set(Some(i * 30));
            assert_eq!(
                record(i as i64),
                PaintPartStats {
                    recorded: 1,
                    reused: 2,
                    removed: 0
                }
            );
        }
        state.cursor.set(None);
        assert_eq!(
            record(13),
            PaintPartStats {
                recorded: 0,
                reused: 2,
                removed: 1
            }
        );
        state.alternate.set(true);
        assert_eq!(
            record(14),
            PaintPartStats {
                recorded: 1,
                reused: 1,
                removed: 0
            }
        );
    }

    #[test]
    fn tab_focus_keeps_the_price_series_in_the_fill_cache() -> Result<(), String> {
        let chart = Chart::new();
        let (_registration, app) = chart.window()?;
        let mut view = xrack::offscreen_view(app, [1112, 500], 1.)?;
        view.set_focused(true);
        view.snapshot()?;
        let tab = xrack::KeyEvent {
            key: "Tab".into(),
            ..Default::default()
        };
        for id in ["change", "prices"] {
            assert!(view.keyboard(&tab, true));
            view.keyboard(&tab, false);
            view.snapshot()?;
            let (frame, input, _) = view.frame_context().ok_or("missing frame")?;
            let target = input.focused.as_ref().ok_or("Tab lost focus")?;
            let focused = frame
                .scene()
                .at_path(&target.path)
                .ok_or("missing target")?;
            assert_eq!(focused.element_id(), Some(id));
        }

        // Include the real application header and explicit focus declaration.
        // A recording hit alone does not prove that the renderer kept the mesh.
        let before = view
            .frame_context()
            .ok_or("missing plot")?
            .2
            .paint_node_stats();
        let moves = [20, 140, 380];
        for index in moves {
            chart.cursor.set(Some(index));
            view.snapshot()?;
        }
        let after = view
            .frame_context()
            .ok_or("missing plot")?
            .2
            .paint_node_stats();
        assert_eq!(after.packed_fills, before.packed_fills);
        let expected = (moves.len() * COUNT * 2) as u64;
        assert!(
            after.retained_fills >= before.retained_fills + expected,
            "expected the price series to survive focus and cursor moves: {before:?} -> {after:?}"
        );
        Ok(())
    }

    #[test]
    fn drag_release_and_change_series() -> Result<(), String> {
        Chart::new().preview(None)
    }
}
