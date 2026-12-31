//! LitLayer2D uses an unfiltered texture for arbitrary-length lamp and edge
//! rows. This avoids fragment storage requirements on mobile WebGPU targets.
use wgpu::util::DeviceExt;
use xrack_runtime::{Color, RecordList, RecordValue, Value};

const WIDTH: u32 = 256;
const MAX_LIGHTS: usize = 16384;
const MAX_EDGES: usize = 65536;
const MAX_REFERENCES: usize = 524288;
type Row = [f32; 4];

fn point(row: &RecordValue, key: &str) -> Result<[f32; 2], String> {
    let Some(Value::Point2D(p)) = row.field(key) else {
        return Err(format!("Expected point {key}"));
    };
    Ok([p.x.0 as f32, p.y.0 as f32])
}
fn vector(row: &RecordValue, key: &str) -> Result<Row, String> {
    let Some(Value::Vector3D(v)) = row.field(key) else {
        return Err(format!("Expected vector {key}"));
    };
    Ok([v.x as f32, v.y as f32, v.z as f32, 0.])
}
fn list<'a>(v: &'a RecordValue, key: &str, max: usize) -> Result<&'a RecordList, String> {
    let Some(Value::RecordList(list)) = v.field(key) else {
        return Err(format!("Missing layer table {key}"));
    };
    if list.model().len() > max {
        return Err(format!("Layer table {key} exceeds {max} rows"));
    }
    Ok(list)
}
fn lamp(v: &RecordValue, color: fn(Color) -> [f32; 4]) -> Result<[Row; 5], String> {
    let mut pose = vector(v, "pose")?;
    let mut limits = vector(v, "limits")?;
    let cone = vector(v, "cone")?;
    let region = vector(v, "region")?;
    let Some(Value::Color(c)) = v.field("tint") else {
        return Err("Missing lamp color".into());
    };
    let Some(Value::Int(slot)) = v.field("slot") else {
        return Err("Missing shadow slot".into());
    };
    let Some(Value::Float(mask)) = v.field("mask") else {
        return Err("Missing shadow strength".into());
    };
    if !matches!(*slot, 0 | 4..=12) || mask.abs() > 1. {
        return Err("Invalid lamp mask index or strength".into());
    }
    pose[3] = *mask as f32;
    limits[3] = *slot as f32;
    Ok([pose, limits, cone, color(*c), region])
}
fn edge(v: &RecordValue) -> Result<Row, String> {
    let [x, y] = point(v, "a")?;
    let [u, w] = point(v, "b")?;
    Ok([x, y, u, w])
}

pub(super) struct Table {
    rows: Vec<Row>,
}
impl Table {
    pub(super) fn build(
        source: Option<&RecordValue>,
        params: [f32; 4],
        color: fn(Color) -> [f32; 4],
    ) -> Result<Self, String> {
        let v = source.ok_or("Missing LitLayer2D parameters")?;
        let lamps = list(v, "lamps", MAX_LIGHTS)?;
        let edges = list(v, "edges", MAX_EDGES)?;
        let (n, values) = lamps
            .model()
            .inspect_rows(0, MAX_LIGHTS, |row| lamp(row, color));
        let (m, lines) = edges.model().inspect_rows(0, MAX_EDGES, edge);
        if v.field("lamp-count") != Some(&Value::Int(n as i64))
            || v.field("edge-count") != Some(&Value::Int(m as i64))
        {
            return Err("LitLayer2D table sizes disagree with the material".into());
        }
        let origin = point(v, "origin")?;
        let size = [params[0] / params[2], params[1] / params[2]];
        if !size.iter().all(|x| x.is_finite() && *x > 0.) {
            return Err("Invalid layer extent".into());
        }
        let [w, h] = size.map(|d| ((d / 64.).ceil() as usize).clamp(1, 32));
        let first = 1 + w * h;
        let mut rows = vec![[0.; 4]; first];
        rows[0] = [w as f32, h as f32, first as f32, (first + n * 5) as f32];
        let mut bins = vec![Vec::<f32>::new(); w * h];
        let mut count = 0usize;
        for (id, value) in values.into_iter().enumerate() {
            let lamp = value?;
            rows.extend(lamp);
            let r = lamp[1][0];
            if r <= 0. || lamp[1][1] <= 0. || count > MAX_REFERENCES {
                continue;
            }
            let [x, y] = [lamp[0][0] - origin[0], lamp[0][1] - origin[1]];
            let index = |x: f32, n: usize, d: f32| ((x / d * n as f32).floor() as usize).min(n - 1);
            if x + r < 0. || y + r < 0. || x - r >= size[0] || y - r >= size[1] {
                continue;
            }
            for j in index(y - r, h, size[1])..=index(y + r, h, size[1]) {
                for i in index(x - r, w, size[0])..=index(x + r, w, size[0]) {
                    bins[j * w + i].push(id as f32);
                    count += 1;
                }
            }
        }
        for line in lines {
            rows.push(line?);
        }
        for (i, ids) in bins.into_iter().enumerate() {
            // A dense set may be cheaper to scan directly. Never drop a
            // light because a bin's reference budget was exhausted.
            if count > MAX_REFERENCES {
                rows[1 + i] = [0., n as f32, 0., 0.];
                continue;
            }
            rows[1 + i] = [rows.len() as f32, ids.len() as f32, 0., 0.];
            for chunk in ids.chunks(4) {
                let mut packed = [0.; 4];
                packed[..chunk.len()].copy_from_slice(chunk);
                rows.push(packed);
            }
        }
        if !rows.iter().flatten().all(|x| x.is_finite()) {
            return Err("Non-finite layer uniform".into());
        }
        rows.resize(rows.len().next_multiple_of(WIDTH as usize), [0.; 4]);
        Ok(Self { rows })
    }
    pub(super) fn extent(&self) -> [u32; 2] {
        [WIDTH, (self.rows.len() / WIDTH as usize) as u32]
    }

    pub(super) fn upload(
        &self,
        d: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        slot: Option<&std::sync::OnceLock<wgpu::TextureView>>,
    ) -> wgpu::TextureView {
        let size = wgpu::Extent3d {
            width: WIDTH,
            height: self.extent()[1],
            depth_or_array_layers: 1,
        };
        let make = || {
            d.create_texture(&wgpu::TextureDescriptor {
                label: Some("2D light tiles and shadow segments"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba32Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
            .create_view(&Default::default())
        };
        let table = match slot {
            Some(slot) => slot.get_or_init(make).clone(),
            None => make(),
        };
        debug_assert_eq!(table.texture().size(), size);
        let bytes = self
            .rows
            .iter()
            .flatten()
            .copied()
            .flat_map(f32::to_ne_bytes)
            .collect::<Vec<_>>();
        let upload = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("2D light table"),
            contents: &bytes,
            usage: wgpu::BufferUsages::COPY_SRC,
        });
        encoder.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer: &upload,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(WIDTH * 16),
                    rows_per_image: Some(size.height),
                },
            },
            table.texture().as_image_copy(),
            size,
        );
        table
    }
}
