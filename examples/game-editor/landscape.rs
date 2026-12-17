//! The fitted editor uses normalized scene units. Only the conversion at
//! the height field boundary depends on the source X/Z scale.
use super::{Editor, Studio, dimensions, invalid, terrain_mesh};
use std::io;
use xrack_game::terrain::{Brush, Surface, Terrain};

impl Editor {
    pub(super) fn ground_point(&self, screen: [f64; 2]) -> io::Result<[f64; 2]> {
        if !screen.into_iter().all(f64::is_finite) {
            return Err(invalid("无效视口坐标"));
        }
        let map = self.doc.current();
        let Some(t) = &map.scene.terrain else {
            return self
                .camera
                .intersect_plane(screen, 0.)
                .ok_or_else(|| invalid("射线未命中地面"));
        };
        let (w, h, scale) = dimensions(map);
        let [nx, nz] = t.size().map(|n| n as f64 * t.spacing());
        let [sx, sz] = [nx * scale / w, nz * scale / h];
        let (origin, direction) = self.camera.ray(screen);
        let at = |depth: f64| {
            [
                (origin[0] + depth * direction[0]) * sx,
                origin[1] + depth * direction[1],
                (origin[2] + depth * direction[2]) * sz,
            ]
        };
        let [x, _, z] = t
            .intersect_segment(at(0.01), at(1000.))
            .ok_or_else(|| invalid("请在地形表面落笔"))?;
        Ok([x / sx, z / sz])
    }

    /// A stroke spans press to release. Sculpting, painting and creating a
    /// flat field on the first edit are committed together or not at all.
    pub(super) fn stroke_landscape(
        &mut self,
        ui: &mut Studio,
        first: [f64; 2],
        last: [f64; 2],
    ) -> io::Result<&'static str> {
        if !self.preview
            || self.session.is_some()
            || self.peer.is_some()
            || ui.get_player()
            || !ui.get_landscape()
        {
            return Err(invalid("请进入本地 3D 地形模式"));
        }
        let (w, h, k) = dimensions(self.doc.current());
        let screen=self.world_view.take_path(first,last);
        ui.set_paint_trail(String::new());
        let path=screen.into_iter().map(|p|self.ground_point(p)).collect::<io::Result<Vec<_>>>()?;
        let hardness=ui.get_hardness().clamp(0,100) as f64/100.;
        let size = ui.get_brush_radius().clamp(1, 12) as f64;
        let strength = ui.get_brush_strength().clamp(1, 100) as i16;
        let mode = ui.get_ground_tool();
        let mirror = ui.get_mirror_brush();
        let mut prepared = None;
        let changed = self.doc.edit(|map| {
            if map.scene.terrain.is_none() {
                let count = [w, h].map(|v| (v / k * 2.5).round().clamp(2., 96.) as usize);
                map.scene.terrain = Some(Terrain::sample(count, 40, |_| 0, |_| Surface::Grass)?);
            }
            let t = map
                .scene
                .terrain
                .as_mut()
                .ok_or_else(|| invalid("缺少地形"))?;
            let [nx, nz] = t.size().map(|n| n as f64 * t.spacing());
            let convert = |[x, z]: [f64; 2]| [x * k / w * nx, z * k / h * nz];
            for &[x,z] in &path {
                if x.abs() * 2. * k > w + 1e-6 || z.abs() * 2. * k > h + 1e-6 {
                    return Err(invalid("笔刷超出地图"));
                }
            }
            let brush = match mode {
                0 => Brush::Raise(strength),
                1 => Brush::Raise(-strength),
                2 => Brush::Smooth,
                3 => Brush::Flatten((t.elevation(convert(path[0])) * 100.).round() as i16),
                4 => Brush::Paint(Surface::Grass),
                5 => Brush::Paint(Surface::Earth),
                6 => Brush::Paint(Surface::Rock),
                7 => Brush::Paint(Surface::Road),
                8 => Brush::Paint(Surface::Water),
                9 => Brush::Paint(Surface::Bridge),
                10=>Brush::Ramp,
                11=>Brush::Terrace(strength as u16),
                12=>Brush::Noise{amplitude:strength as u16,seed:ui.get_plant_seed() as u32},
                _ => return Err(invalid("未知地形工具")),
            };
            let path=path.iter().copied().map(convert).collect::<Vec<_>>();
            t.stroke_path(&path,size*t.spacing(),brush,mirror,hardness)?;
            map.to_tiled()?;
            prepared = Some(terrain_mesh(map)?);
            Ok::<_, io::Error>(())
        })?;
        if !changed {
            return Ok("笔画未改变地形");
        }
        let terrain = self
            .doc
            .current()
            .scene
            .terrain
            .as_ref()
            .ok_or_else(|| invalid("缺少地形"))?;
        let [nx, nz] = terrain.size().map(|n| n as f64 * terrain.spacing());
        ui.set_ground_x(w / k / nx);
        ui.set_ground_z(h / k / nz);
        ui.set_has_terrain(true);
        self.forest.invalidate();
        ui.set_terrain(prepared.ok_or_else(|| invalid("地形生成失败"))?);
        Ok("地形笔画已应用，撤销可恢复本次笔画")
    }
}
