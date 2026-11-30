//! Listener-relative stereo gains for point sources in world coordinates.

use crate::{Point3D, Value, Vector3D};

#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SoundDistanceModel {
    #[default]
    Logarithmic,
    Linear,
    Manual,
}

impl SoundDistanceModel {
    pub fn named(name: &str) -> Self {
        match name {
            "linear" => Self::Linear,
            "manual" => Self::Manual,
            _ => Self::Logarithmic,
        }
    }
}

/// Sound emitter and listener state resolved on the UI thread.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct SoundSpatial {
    pub position: Point3D,
    pub listener_position: Point3D,
    pub listener_right: Vector3D,
    pub emitter_forward: Vector3D,
    pub reference_distance: f64,
    pub distance_cutoff: f64,
    pub distance_model: SoundDistanceModel,
    pub manual_attenuation: f64,
    pub directivity: f64,
    pub directivity_order: f64,
    pub occlusion_attenuation: f64,
}

impl Default for SoundSpatial {
    fn default() -> Self {
        Self {
            position: Point3D::default(),
            listener_position: Point3D::default(),
            listener_right: Vector3D::new(1.0, 0.0, 0.0),
            emitter_forward: Vector3D::new(0.0, 0.0, -1.0),
            reference_distance: 1.0,
            distance_cutoff: 32.0,
            distance_model: SoundDistanceModel::Logarithmic,
            manual_attenuation: 1.0,
            directivity: 0.0,
            directivity_order: 1.0,
            occlusion_attenuation: 1.0,
        }
    }
}

impl SoundSpatial {
    pub fn set_binding(&mut self, name: &str, value: Value) {
        match (name, value) {
            ("position", Value::Point3D(value)) => self.position = value,
            ("listener-position", Value::Point3D(value)) => self.listener_position = value,
            ("listener-right", Value::Vector3D(value)) => self.listener_right = value,
            ("emitter-forward", Value::Vector3D(value)) => self.emitter_forward = value,
            ("reference-distance", Value::Float(value)) => self.reference_distance = value,
            ("distance-cutoff", Value::Float(value)) => self.distance_cutoff = value,
            ("distance-model", Value::String(value)) => {
                self.distance_model = SoundDistanceModel::named(&value);
            }
            ("manual-attenuation", Value::Float(value)) => self.manual_attenuation = value,
            ("directivity", Value::Float(value)) => self.directivity = value,
            ("directivity-order", Value::Float(value)) => self.directivity_order = value,
            ("occlusion-attenuation", Value::Float(value)) => self.occlusion_attenuation = value,
            _ => {}
        }
    }

    pub fn stereo_gains(self) -> [f32; 2] {
        let offset = [
            self.position.x - self.listener_position.x,
            self.position.y - self.listener_position.y,
            self.position.z - self.listener_position.z,
        ];
        let distance = length(offset);
        if !distance.is_finite() {
            return [0.0; 2];
        }
        let direction = if distance > 0.0 {
            offset.map(|axis| axis / distance)
        } else {
            [0.0; 3]
        };
        let right = unit_vector(self.listener_right).unwrap_or([1.0, 0.0, 0.0]);
        let pan = dot(direction, right).clamp(-1.0, 1.0);
        let directivity = finite(self.directivity, 0.0).clamp(0.0, 1.0);
        let cone = if distance > 0.0 && directivity > 0.0 {
            let forward = unit_vector(self.emitter_forward).unwrap_or([0.0, 0.0, -1.0]);
            let facing = (0.5 - 0.5 * dot(direction, forward)).clamp(0.0, 1.0);
            let order = finite(self.directivity_order, 1.0).clamp(1.0, 16.0);
            1.0 - directivity + directivity * facing.powf(order)
        } else {
            1.0
        };
        let attenuation = self.distance_gain(distance)
            * cone
            * finite(self.occlusion_attenuation, 1.0).clamp(0.0, 1.0);
        [-pan, pan].map(|pan| (((1.0 + pan) * 0.5).sqrt() * attenuation) as f32)
    }

    fn distance_gain(self, distance: f64) -> f64 {
        if self.distance_model == SoundDistanceModel::Manual {
            return finite(self.manual_attenuation, 1.0).clamp(0.0, 1.0);
        }
        let near = finite(self.reference_distance, 1.0).clamp(1e-6, 1e9);
        let far = finite(self.distance_cutoff, 32.0).clamp(near, 1e9);
        if distance >= far {
            return 0.0;
        }
        if distance <= near {
            return 1.0;
        }
        let linear = (far - distance) / (far - near);
        match self.distance_model {
            SoundDistanceModel::Logarithmic => linear * (near / distance),
            _ => linear,
        }
    }
}

fn finite(value: f64, fallback: f64) -> f64 {
    if value.is_finite() { value } else { fallback }
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length([x, y, z]: [f64; 3]) -> f64 {
    x.hypot(y).hypot(z)
}

fn unit_vector(vector: Vector3D) -> Option<[f64; 3]> {
    let axes = [vector.x, vector.y, vector.z];
    let length = length(axes);
    (length.is_finite() && length > 0.0).then(|| axes.map(|value| value / length))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_gains_follow_listener_orientation_and_distance() {
        let emitter = SoundSpatial {
            position: Point3D::new(4.0, 0.0, 0.0),
            distance_cutoff: 7.0,
            distance_model: SoundDistanceModel::Linear,
            ..SoundSpatial::default()
        };
        assert_eq!(emitter.stereo_gains(), [0.0, 0.5]);
        assert_eq!(
            SoundSpatial {
                listener_right: Vector3D::new(-10.0, 0.0, 0.0),
                ..emitter
            }
            .stereo_gains(),
            [0.5, 0.0]
        );
        assert_eq!(
            SoundSpatial {
                distance_model: SoundDistanceModel::Logarithmic,
                ..emitter
            }
            .stereo_gains(),
            [0.0, 0.125]
        );
    }

    #[test]
    fn manual_occlusion_and_source_cone_scale_the_spatial_signal() {
        let emitter = SoundSpatial {
            position: Point3D::new(8.0, 0.0, 0.0),
            emitter_forward: Vector3D::new(-4.0, 0.0, 0.0),
            distance_model: SoundDistanceModel::Manual,
            distance_cutoff: 2.0,
            manual_attenuation: 0.8,
            directivity: 1.0,
            occlusion_attenuation: 0.5,
            ..SoundSpatial::default()
        };
        assert_eq!(emitter.stereo_gains(), [0.0, 0.4]);
        assert_eq!(
            SoundSpatial {
                emitter_forward: Vector3D::new(4.0, 0.0, 0.0),
                ..emitter
            }
            .stereo_gains(),
            [0.0; 2]
        );
        assert_eq!(
            SoundSpatial {
                position: Point3D::new(f64::NAN, 0.0, 0.0),
                ..emitter
            }
            .stereo_gains(),
            [0.0; 2]
        );
    }
}
