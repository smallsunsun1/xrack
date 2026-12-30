//! Rasterize the cell-relative line segments shared by labels and editors.
use crate::color;
use xrack_layout::{BorderSegment, CellSide, Rect};
use xrack_painter::{Canvas, Color, Paint, Path, renderer::WGPURenderer};
use xrack_runtime::TableBorderStyle;

struct Stroke {
    bounds: Rect,
    side: CellSide,
    start: f32,
    end: f32,
    width: f32,
}

impl Stroke {
    fn rect(&self, path: &mut Path, start: f32, end: f32, inset: f32, width: f32) {
        let r = self.bounds;
        let len = end - start;
        match self.side {
            CellSide::Top => path.rect(r.x + start, r.y + inset, len, width),
            CellSide::Bottom => path.rect(r.x + start, r.y + r.height - inset - width, len, width),
            CellSide::Right => path.rect(r.x + r.width - inset - width, r.y + start, width, len),
            CellSide::Left => path.rect(r.x + inset, r.y + start, width, len),
        }
    }

    fn band(&self, canvas: &mut Canvas<WGPURenderer>, ink: Color, inset: f32, width: f32) {
        let mut path = Path::new();
        self.rect(&mut path, self.start, self.end, inset, width);
        canvas.fill_path(&path, &Paint::color(ink));
    }

    fn pattern(&self, canvas: &mut Canvas<WGPURenderer>, ink: Color, pattern: &[f32]) {
        // Work stays bounded for extremely tall or wide untrusted tables.
        let unit = self.width.max(1.).max((self.end - self.start) / 4096.);
        let mut path = Path::new();
        let mut at = self.start;
        for &n in pattern.iter().cycle().take(2049) {
            if at >= self.end {
                break;
            }
            let end = (at + n * unit).min(self.end);
            self.rect(&mut path, at, end, 0., self.width);
            at = end + unit;
        }
        canvas.fill_path(&path, &Paint::color(ink));
    }
}

fn shade(ink: Color, light: bool) -> Color {
    let mix = |v: f32| if light { v + (1. - v) * 0.45 } else { v * 0.58 };
    Color {
        r: mix(ink.r),
        g: mix(ink.g),
        b: mix(ink.b),
        ..ink
    }
}

pub(super) fn draw(
    canvas: &mut Canvas<WGPURenderer>,
    bounds: Rect,
    segment: &BorderSegment,
    tint: Color,
) {
    let BorderSegment {
        side,
        start,
        end,
        border,
    } = *segment;
    let width = border
        .pixels()
        .min(if matches!(side, CellSide::Top | CellSide::Bottom) {
            bounds.height
        } else {
            bounds.width
        });
    if width <= 0. || end <= start {
        return;
    }
    let line = Stroke {
        bounds,
        side,
        start,
        end,
        width,
    };
    let ink = border.color.map(color).unwrap_or(tint);
    let upper = matches!(side, CellSide::Top | CellSide::Left);
    use TableBorderStyle as Style;
    match border.style.unwrap_or(Style::Solid) {
        Style::None => {}
        Style::Dotted => line.pattern(canvas, ink, &[1.]),
        Style::Dashed => line.pattern(canvas, ink, &[3.]),
        Style::DotDash => line.pattern(canvas, ink, &[1., 3.]),
        Style::DotDotDash => line.pattern(canvas, ink, &[1., 1., 3.]),
        Style::Double if width >= 3. => {
            let stripe = (width / 3.).round();
            line.band(canvas, ink, 0., stripe);
            line.band(canvas, ink, width - stripe, stripe);
        }
        style @ (Style::Inset | Style::Outset) => line.band(
            canvas,
            shade(ink, upper == (style == Style::Outset)),
            0.,
            width,
        ),
        style @ (Style::Groove | Style::Ridge) => {
            let light = upper == (style == Style::Ridge);
            line.band(canvas, shade(ink, light), 0., width * 0.5);
            line.band(canvas, shade(ink, !light), width * 0.5, width * 0.5);
        }
        Style::Solid | Style::Double => line.band(canvas, ink, 0., width),
    }
}
