//! A separately compiled command, binary STL importer, inspector and export check.
//! No Studio linkage. Invocations without a flag still use the selection API.
use plugin_sdk::{Change, ExportSummary, Extension, ExtensionHost, Inspector, Selection, Widget};
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
};

struct Workshop;

impl ExtensionHost for Workshop {
    fn describe(&self) -> Extension {
        Extension {
            version: plugin_sdk::VERSION,
            title: "Mesh workshop".into(),
            imports: vec!["stl".into()],
            check_export: true,
            analyze_trace: true,
            inspectors: vec![Inspector {
                component: "Appearance".into(),
                path: "yaw".into(),
                title: "Bearing".into(),
                guide: Some(plugin_sdk::Guide::Heading { length: 2.5 }),
                widget: Widget::Slider {
                    min: -360,
                    max: 360,
                    step: 15,
                },
            }],
        }
    }
    fn command(&self, rows: &[Selection]) -> io::Result<Vec<Change>> {
        Ok(vec![Change::Translate {
            ids: rows.iter().map(|row| row.id).collect(),
            delta: [0., 1.25, 0.],
        }])
    }
    fn analyze(&self, trace: &plugin_sdk::ActorSamples) -> io::Result<Vec<plugin_sdk::TraceNote>> {
        let mut last: Option<i64> = None;
        let mut largest = 0;
        let mut tick = None;
        for sample in &trace.samples {
            if let Some((yaw, _)) = sample.pose {
                if let Some(previous) = last {
                    let delta = (i64::from(yaw) - previous).rem_euclid(360);
                    let change = delta.min(360 - delta);
                    if change >= largest {
                        largest = change;
                        tick = Some(sample.tick);
                    }
                }
                last = Some(i64::from(yaw));
            }
        }
        Ok(tick
            .map(|tick| plugin_sdk::TraceNote {
                tick,
                message: format!("Largest heading change was {largest} degrees"),
                warning: largest > 90,
            })
            .into_iter()
            .collect())
    }
    fn check_export(&self, summary: &ExportSummary) -> io::Result<()> {
        if summary.objects == 0 {
            return Err(io::Error::other(
                "Add at least one scene object before export",
            ));
        }
        Ok(())
    }
    fn convert(&self, source: &Path, out: &Path) -> io::Result<()> {
        let mut file = io::BufReader::new(fs::File::open(source)?);
        let mut header = [0u8; 84];
        file.read_exact(&mut header)?;
        let count = u32::from_le_bytes([header[80], header[81], header[82], header[83]]);
        if !(1..=1_000_000).contains(&count)
            || file.get_ref().metadata()?.len() != 84 + 50 * u64::from(count)
        {
            return Err(io::Error::other(
                "Expected a bounded binary STL triangle list",
            ));
        }
        let mut vertices = Vec::with_capacity(count as usize * 36);
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for _ in 0..count {
            let mut face = [0u8; 50];
            file.read_exact(&mut face)?;
            for point in face[12..48].chunks_exact(12) {
                for (axis, v) in point.chunks_exact(4).enumerate() {
                    let f = f32::from_le_bytes([v[0], v[1], v[2], v[3]]);
                    if !f.is_finite() {
                        return Err(io::Error::other("Non-finite STL coordinate"));
                    }
                    min[axis] = min[axis].min(f);
                    max[axis] = max[axis].max(f);
                }
                vertices.extend_from_slice(point);
            }
        }
        let mut json = serde_json::to_vec(&serde_json::json!({
            "asset":{"version":"2.0","generator":"XRack mesh workshop"},
            "scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
            "buffers":[{"byteLength":vertices.len()}],
            "bufferViews":[{"buffer":0,"byteLength":vertices.len(),"target":34962}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":count*3,"type":"VEC3","min":min,"max":max}]
        }))?;
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut glb = fs::File::create_new(out)?;
        glb.write_all(b"glTF")?;
        glb.write_all(&2u32.to_le_bytes())?;
        glb.write_all(&((28 + json.len() + vertices.len()) as u32).to_le_bytes())?;
        for (kind, bytes) in [(b"JSON", json), (b"BIN\0", vertices)] {
            glb.write_all(&(bytes.len() as u32).to_le_bytes())?;
            glb.write_all(kind)?;
            glb.write_all(&bytes)?;
        }
        glb.sync_all()
    }
}
fn main() -> io::Result<()> {
    plugin_sdk::serve_extension(&Workshop)
}
