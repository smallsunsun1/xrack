//! Exact terrain routes in scene units. The map and height field may have
//! different proportions, so clearance is tested in the actor's space.
use super::{Grid, Point};
use crate::map::WorldMap;

impl WorldMap {
    /// Return successive steering targets, ending at the exact requested
    /// position. The current position is excluded. Never accept a partial path.
    pub fn ground_route(&self, start: Point, goal: Point, radius: f64) -> Option<Vec<Point>> {
        self.ground_route_with(start, goal, radius, |_, _| true)
    }

    pub(super) fn ground_route_with(
        &self,
        start: Point,
        goal: Point,
        radius: f64,
        open: impl Fn(Point, Point) -> bool,
    ) -> Option<Vec<Point>> {
        let (w, h, k) = self.scene_units();
        let span = [w / k, h / k];
        if !radius.is_finite()
            || radius < 0.
            || [start, goal]
                .into_iter()
                .any(|p| (0..2).any(|i| !p[i].is_finite() || p[i].abs() + radius > span[i] * 0.5))
        {
            return None;
        }
        let terrain = self.scene.terrain.as_ref();
        let scale = terrain.map(|t| {
            let [nx, nz] = t.size();
            [span[0] / nx as f64, span[1] / nz as f64]
        });
        let clear = |a, b| {
            terrain
                .zip(scale)
                .is_none_or(|(t, pitch)| t.clear_grid(a, b, radius, pitch, |s| !s.passable()))
                && open(a, b)
        };
        if !clear(start, start) || !clear(goal, goal) {
            return None;
        }
        if clear(start, goal) {
            return Some(vec![goal]);
        }
        // Scene props can be smaller than a terrain tile. Subdivide coarse
        // terrain cells and provide the same search on a map without terrain.
        let resolution = terrain.map_or([1; 2], |t| t.size());
        let [width, height] = std::array::from_fn(|i| {
            let scale = (span[i] / (resolution[i] as f64 * 0.5)).ceil().max(1.) as usize;
            resolution[i] * scale
        });
        let pitch = [span[0] / width as f64, span[1] / height as f64];
        let cell = |[x, z]: Point| {
            let x = (((x + span[0] * 0.5) / pitch[0]) as usize).min(width - 1);
            let z = (((z + span[1] * 0.5) / pitch[1]) as usize).min(height - 1);
            z * width + x
        };
        let first = cell(start);
        let last = cell(goal);
        let point = |i: usize| {
            if i == first {
                start
            } else if i == last {
                goal
            } else {
                [
                    ((i % width) as f64 + 0.5) * pitch[0] - span[0] * 0.5,
                    ((i / width) as f64 + 0.5) * pitch[1] - span[1] * 0.5,
                ]
            }
        };
        let inside = |p: Point| (0..2).all(|i| p[i].abs() + radius <= span[i] * 0.5);
        if first == last {
            return None;
        }
        // The same no-corner-cutting search that backs XRack tile maps.
        let path = Grid::new(width, width * height).path_toward(
            first,
            last,
            |i| inside(point(i)) && clear(point(i), point(i)),
            |a, b| clear(point(a), point(b)),
        )?;
        if path.last() != Some(&last) {
            return None;
        }
        // Collapse straight runs first. Test line-of-sight at turns only.
        let mut corners = Vec::new();
        for a in path.windows(3) {
            if a[1] as isize - a[0] as isize != a[2] as isize - a[1] as isize
                || a[0] == first
                || a[2] == last
            {
                corners.push(point(a[1]));
            }
        }
        corners.push(goal);
        let mut result = Vec::new();
        let mut anchor = start;
        let mut previous = start;
        for p in corners {
            if !clear(anchor, p) {
                result.push(previous);
                anchor = previous;
            }
            previous = p;
        }
        result.push(goal);
        Some(result)
    }
}

#[test]
fn thin_bridge_respects_clearance_aspect_and_exact_arrival() {
    use crate::terrain::{Surface, Terrain, TileBrush};
    let mut map = WorldMap::new([36, 24], [1, 1]).unwrap();
    let mut field = Terrain::sample([9, 8], 20, |_| 0, |_| Surface::Grass).unwrap();
    field
        .paint_tiles(&[[4, 0], [4, 7]], Surface::Water, TileBrush::Rectangle)
        .unwrap();
    map.scene.terrain = Some(field);
    let a = [-9., -4.];
    let b = [14., -5.];
    assert!(map.ground_route(a, b, 0.25).is_none());
    map.scene
        .terrain
        .as_mut()
        .unwrap()
        .paint_tiles(&[[4, 6]], Surface::Bridge, TileBrush::Stroke)
        .unwrap();
    let route = map.ground_route(a, b, 1.).unwrap();
    assert_eq!(route.last(), Some(&b));
    assert!(route.len() > 1);
    let t = map.scene.terrain.as_ref().unwrap();
    let mut prev = a;
    for p in route {
        assert!(t.clear_grid(prev, p, 1., [4., 3.], |s| !s.passable()));
        prev = p;
    }
    assert!(map.ground_route(a, b, 1.6).is_none());
    assert!(map.ground_route(a, [0.; 2], 0.).is_none());
    assert!(map.ground_route(a, [19., 0.], 0.).is_none());
    assert!(map.ground_route(a, [f64::NAN, 0.], 0.).is_none());
    assert!(map.ground_route(a, b, -0.2).is_none());
}
