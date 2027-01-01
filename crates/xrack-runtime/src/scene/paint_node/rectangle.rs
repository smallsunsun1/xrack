//! A local surface in logical pixels. A simple solid rectangle is stored
//! inline as a Fill. Only more complex appearances need a separate payload.
use super::{CustomItemDrawing, CustomItemRect, PaintNode};
use crate::{Brush, Color};

#[derive(Clone, Debug, PartialEq)]
pub struct PaintBorder {
    pub width: f32,
    pub brush: Brush,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RectPaint {
    pub bounds: CustomItemRect,
    pub fill: Brush,
    pub border: Option<PaintBorder>,
    /// Clockwise from the top left. The same normalization as Rectangle
    /// is applied when adjacent corners would not fit on an edge.
    pub radii: [f32; 4],
}

impl RectPaint {
    pub fn solid(bounds: CustomItemRect, color: Color) -> Self {
        Self {
            bounds,
            fill: Brush::Solid(color),
            ..Self::default()
        }
    }

    #[doc(hidden)]
    pub fn simple_fill(&self) -> Option<Color> {
        if let Brush::Solid(tint) = self.fill
            && self.radii == [0.; 4]
            && self.border.as_ref().is_none_or(|v| v.width <= 0.)
        {
            Some(tint)
        } else {
            None
        }
    }
}

impl PaintNode {
    /// Draw a panel now, in command order. A later operation is not part
    /// of the panel and will not be clipped by its corner radii.
    pub fn rect(&mut self, paint: RectPaint) {
        if let Some(tint) = paint.simple_fill() {
            self.fill(paint.bounds, tint);
        } else {
            self.push(CustomItemDrawing::Rectangle(Box::new(paint)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn square_solids_keep_the_inline_representation() {
        let mut out = PaintNode::default();
        let bounds = CustomItemRect::new(1., 3., 20., 30.);
        let mut paint = RectPaint::solid(bounds, Color(0x666699ff));
        out.rect(paint.clone());
        paint.radii = [4.; 4];
        out.rect(paint);
        assert!(out.set_color(0, Color(0x876f51ff)));
        assert!(out.set_color(1, Color(0x876f51ff)));
        let [
            CustomItemDrawing::Fill {
                bounds: actual,
                color,
            },
            CustomItemDrawing::Rectangle(panel),
        ] = out.drawings()
        else {
            panic!("expected an inline fill and one panel")
        };
        assert_eq!(*actual, bounds);
        assert_eq!(*color, Color(0x876f51ff));
        assert_eq!(panel.fill, Brush::Solid(*color));
        assert_eq!(panel.radii, [4.; 4]);
    }
}
