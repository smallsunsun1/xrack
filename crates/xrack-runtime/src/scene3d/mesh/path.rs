//! Turn filled SVG contours into solid, pickable scene geometry.

use std::sync::Arc;

use lyon_tessellation::{
    FillRule,
    math::{Point, point},
    path::{Path, iterator::PathIterator},
};
use svgtypes::SimplePathSegment;

use super::{
    extrusion::{FilledOutline, fill_outline},
    geometry::{GeometryRecipe, OutlineSource},
};
use crate::{Transform2D, canvas_path_segments};

const MAX_PATH_BYTES: usize = 32_768;
const MAX_PATH_EVENTS: usize = 8_192;
const CURVE_TOLERANCE: f32 = 0.001;

#[derive(Clone, PartialEq)]
pub(super) struct PathOutline {
    commands: Arc<str>,
    scale: f64,
    even_odd: bool,
}

impl PathOutline {
    pub(super) fn recipe(
        commands: &str,
        scale: f64,
        depth: f64,
        even_odd: bool,
    ) -> Result<Option<GeometryRecipe>, &'static str> {
        if commands.len() > MAX_PATH_BYTES
            || !(0.000_001..=200.0).contains(&scale)
            || !(0.0..=200.0).contains(&depth)
        {
            return Err("Invalid 3D path length, scale or depth");
        }
        if commands.trim().is_empty() {
            return Ok(None);
        }
        Ok(Some(GeometryRecipe {
            source: OutlineSource::Path(Self {
                commands: Arc::from(commands),
                scale,
                even_odd,
            }),
            scale: 1.0,
            depth: depth as f32,
        }))
    }

    pub(super) fn fill(&self) -> Result<FilledOutline, &'static str> {
        let path = self.path()?;
        let events: Vec<_> = path
            .iter()
            .flattened(CURVE_TOLERANCE)
            .take(MAX_PATH_EVENTS + 1)
            .collect();
        if events.len() > MAX_PATH_EVENTS {
            return Err("3D path exceeds the flattened segment limit");
        }
        let rule = if self.even_odd {
            FillRule::EvenOdd
        } else {
            FillRule::NonZero
        };
        fill_outline(events, rule).ok_or("3D path did not produce a usable filled mesh")
    }

    fn path(&self) -> Result<Path, &'static str> {
        let transform = Transform2D::scale(self.scale, -self.scale);
        let mut builder = Path::builder().with_svg();
        for (index, segment) in canvas_path_segments(&self.commands, transform).enumerate() {
            if index >= MAX_PATH_EVENTS {
                return Err("3D path exceeds the segment limit");
            }
            match segment.map_err(|_| "Invalid SVG path for 3D geometry")? {
                SimplePathSegment::MoveTo { x, y } => {
                    builder.move_to(vertex(x, y)?);
                }
                SimplePathSegment::LineTo { x, y } => {
                    builder.line_to(vertex(x, y)?);
                }
                SimplePathSegment::Quadratic { x1, y1, x, y } => {
                    builder.quadratic_bezier_to(vertex(x1, y1)?, vertex(x, y)?);
                }
                SimplePathSegment::CurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x,
                    y,
                } => {
                    builder.cubic_bezier_to(vertex(x1, y1)?, vertex(x2, y2)?, vertex(x, y)?);
                }
                SimplePathSegment::ClosePath => builder.close(),
            }
        }
        Ok(builder.build())
    }
}

fn vertex(x: f64, y: f64) -> Result<Point, &'static str> {
    if [x, y].into_iter().all(|value| value.abs() <= 10_000.0) {
        Ok(point(x as f32, y as f32))
    } else {
        Err("3D path coordinates exceed the supported range")
    }
}
