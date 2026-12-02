use serde::Deserialize;
use std::{collections::BTreeSet, fs::File, io::BufReader, path::Path, sync::Arc};
use xrack_runtime::{
    Color, RecordList, RecordValue, Value,
    scene3d::{MeshAsset, SceneModel, SceneProjectionCache, record_objects},
};

pub struct PreparedFrame {
    pub time_ms: i64,
    pub speed: i64,
    pub vehicle_count: i64,
    pub scene: Arc<SceneModel>,
}

#[cfg(not(feature = "live-ui"))]
pub fn aot_frames(frames: Vec<PreparedFrame>) -> Vec<driving_sim_ui::RecordedFrame> {
    frames
        .into_iter()
        .map(|frame| driving_sim_ui::RecordedFrame {
            time_ms: frame.time_ms,
            speed: frame.speed,
            vehicle_count: frame.vehicle_count,
            scene: frame.scene,
        })
        .collect()
}

#[cfg(any(feature = "live-ui", test))]
pub fn interpreter_frames(frames: Vec<PreparedFrame>) -> Value {
    let rows = frames
        .into_iter()
        .map(|frame| {
            RecordValue::new(
                "RecordedFrame",
                [
                    ("time-ms".to_owned(), frame.time_ms.into()),
                    ("speed".to_owned(), frame.speed.into()),
                    ("vehicle-count".to_owned(), frame.vehicle_count.into()),
                    ("scene".to_owned(), Value::SceneObjects(frame.scene)),
                ]
                .into_iter()
                .collect(),
            )
        })
        .collect();
    Value::RecordList(RecordList::new("RecordedFrame", rows))
}

const STEP_MS: u32 = 50;
const MAX_INTERPOLATION_GAP_MS: u32 = 300;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recording {
    version: u32,
    lanes: Vec<Vec<[f64; 2]>>,
    frames: Vec<Sample>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    time_ms: u32,
    speed: i64,
    ego: Pose,
    vehicles: Vec<Vehicle>,
    route: Vec<[f64; 2]>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pose {
    x: f64,
    z: f64,
    yaw: f64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Vehicle {
    id: String,
    pose: Pose,
}

impl Pose {
    fn interpolate(self, next: Self, fraction: f64) -> Self {
        let yaw_delta = (next.yaw - self.yaw + 180.0).rem_euclid(360.0) - 180.0;
        Self {
            x: self.x + (next.x - self.x) * fraction,
            z: self.z + (next.z - self.z) * fraction,
            yaw: self.yaw + yaw_delta * fraction,
        }
    }

    fn valid(self) -> bool {
        valid_point([self.x, self.z]) && self.yaw.is_finite() && self.yaw.abs() <= 360.0
    }
}

fn valid_point(point: [f64; 2]) -> bool {
    point
        .into_iter()
        .all(|axis| axis.is_finite() && axis.abs() <= 150.0)
}

impl Recording {
    pub fn open(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
        let data: Self = serde_json::from_reader(BufReader::new(file))
            .map_err(|error| format!("{}: {error}", path.display()))?;
        data.validate()?;
        Ok(data)
    }

    fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!(
                "Unsupported Pilot recording version {}",
                self.version
            ));
        }
        let (Some(first), Some(last)) = (self.frames.first(), self.frames.last()) else {
            return Err("Recording has no frames".into());
        };
        if first.time_ms != 0
            || last.time_ms == 0
            || last.time_ms > 60_000
            || !self
                .frames
                .windows(2)
                .all(|frames| frames[0].time_ms < frames[1].time_ms)
        {
            return Err(
                "Recording timestamps must increase from zero and span at most 60 seconds".into(),
            );
        }
        if self.lanes.len() > 32
            || self
                .lanes
                .iter()
                .any(|lane| lane.len() > 128 || !lane.iter().copied().all(valid_point))
        {
            return Err("Invalid lane geometry in Pilot recording".into());
        }
        for frame in &self.frames {
            let mut ids = BTreeSet::new();
            if !frame.ego.valid()
                || !(0..=300).contains(&frame.speed)
                || frame.vehicles.len() > 192
                || frame.route.len() > 128
                || !frame.route.iter().copied().all(valid_point)
                || !frame.vehicles.iter().all(|vehicle| {
                    let id = vehicle.id.as_str();
                    !id.is_empty()
                        && id.len() <= 40
                        && id.bytes().all(|byte| {
                            byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
                        })
                        && vehicle.pose.valid()
                        && ids.insert(id)
                })
            {
                return Err(format!(
                    "Invalid or duplicate track at {} ms",
                    frame.time_ms
                ));
            }
        }
        Ok(())
    }

    pub fn prepare(&self, assets: &SceneModel) -> Result<Vec<PreparedFrame>, String> {
        let car = assets
            .objects()
            .iter()
            .find(|object| object.id == "vehicle")
            .ok_or("Pilot vehicle mesh is unavailable")?
            .mesh
            .clone();
        let mut lane_rows = Vec::new();
        for (index, lane) in self.lanes.iter().enumerate() {
            add_segments(
                &mut lane_rows,
                &format!("lane-{index}"),
                lane,
                0.06,
                Color(0xd5e5dfff),
            );
        }
        let lane_scene = record_objects(
            &RecordList::new("RecordedObject", lane_rows),
            |_| None,
            |_| None,
        );
        let scenes = SceneProjectionCache::new();
        let end = self
            .frames
            .last()
            .ok_or("Recording has no samples")?
            .time_ms;
        let ticks = (0..=end.div_ceil(STEP_MS)).map(|tick| (tick * STEP_MS).min(end));
        let frames = ticks
            .map(|time| {
                let index = self.frames.partition_point(|frame| frame.time_ms <= time) - 1;
                let sample = &self.frames[index];
                let next = self
                    .frames
                    .get(index + 1)
                    .filter(|next| next.time_ms - sample.time_ms <= MAX_INTERPOLATION_GAP_MS);
                let fraction = next.map_or(0.0, |next| {
                    f64::from(time - sample.time_ms) / f64::from(next.time_ms - sample.time_ms)
                });
                let ego = next.map_or(sample.ego, |next| {
                    sample.ego.interpolate(next.ego, fraction)
                });
                let mut rows = vec![object(
                    "ego".into(),
                    "recorded-car",
                    ego,
                    0.0,
                    [1.0; 3],
                    Color(0xeffff8ff),
                    true,
                )];
                for actor in &sample.vehicles {
                    let pose = next
                        .and_then(|next| {
                            next.vehicles.iter().find(|vehicle| vehicle.id == actor.id)
                        })
                        .map_or(actor.pose, |next| {
                            actor.pose.interpolate(next.pose, fraction)
                        });
                    rows.push(object(
                        format!("track-{}", actor.id),
                        "recorded-car",
                        pose,
                        0.0,
                        [1.0; 3],
                        Color(0x88afa6ff),
                        true,
                    ));
                }
                add_segments(&mut rows, "route", &sample.route, 0.32, Color(0x29a581ff));
                let moving = record_objects(
                    &RecordList::new("RecordedObject", rows),
                    |name| (name == "recorded-car").then(|| MeshAsset::Static(car.clone())),
                    |_| None,
                );
                let scene = scenes.combine_scenes(&lane_scene, &moving);
                PreparedFrame {
                    time_ms: i64::from(time),
                    speed: sample.speed,
                    vehicle_count: sample.vehicles.len() as i64,
                    scene,
                }
            })
            .collect();
        Ok(frames)
    }
}

fn object(
    id: String,
    mesh: &str,
    pose: Pose,
    y: f64,
    scale: [f64; 3],
    color: Color,
    pickable: bool,
) -> RecordValue {
    RecordValue::new(
        "RecordedObject",
        [
            ("id", id.into()),
            ("mesh", mesh.to_owned().into()),
            ("x", pose.x.into()),
            ("y", y.into()),
            ("z", pose.z.into()),
            ("yaw", pose.yaw.into()),
            ("pitch", 0.0.into()),
            ("roll", 0.0.into()),
            ("scale-x", scale[0].into()),
            ("scale-y", scale[1].into()),
            ("scale-z", scale[2].into()),
            ("color", Value::Color(color)),
            ("pickable", pickable.into()),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect(),
    )
}

fn add_segments(
    rows: &mut Vec<RecordValue>,
    prefix: &str,
    points: &[[f64; 2]],
    width: f64,
    color: Color,
) {
    for (index, segment) in points.windows(2).enumerate() {
        let [start, end] = [segment[0], segment[1]];
        let [dx, dz] = [end[0] - start[0], end[1] - start[1]];
        let length = dx.hypot(dz);
        if length <= f64::EPSILON {
            continue;
        }
        let pose = Pose {
            x: (start[0] + end[0]) * 0.5,
            z: (start[1] + end[1]) * 0.5,
            yaw: dx.atan2(dz).to_degrees(),
        };
        rows.push(object(
            format!("{prefix}-{index}"),
            "primitive:box",
            pose,
            0.045,
            [width, 0.025, length],
            color,
            false,
        ));
    }
}
