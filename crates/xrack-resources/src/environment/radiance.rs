//! Runtime environment evaluation and importance sampling for lightmap baking.
use super::{cube_direction, face_uv, sample_cube};
use nalgebra::{Matrix3, RowVector3, Vector3};
use xrack_runtime::scene3d::{
    EnvironmentProbe, EnvironmentSource, SkySettings, ViewportEnvironment,
};
/// Decoded base-level HDR radiance for repeated CPU ray queries.
pub(crate) struct EnvironmentRadiance {
    source: RadianceSource,
    orientation: Matrix3<f32>,
    horizon: f32,
    pub(crate) importance: Option<EnvironmentImportance>,
}

enum RadianceSource {
    Cubemap(Box<[Vector3<f32>]>),
    Sky(SkySettings, f32),
}

impl EnvironmentRadiance {
    const SIDE: i32 = EnvironmentProbe::FACE_SIZE as i32;
    const BASE_PIXELS: usize = (Self::SIDE * Self::SIDE * 6) as usize;

    pub(crate) fn new(input: ViewportEnvironment<'_>) -> Option<Self> {
        let orientation = Matrix3::from_rows(&input.orientation.rows().map(RowVector3::from));
        let (source, importance) = match input.source {
            EnvironmentSource::Panorama(probe) => {
                let faces: Box<[_]> = probe
                    .texels()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .take(Self::BASE_PIXELS)
                    .map(|bytes| {
                        let packed = u32::from_le_bytes(*bytes);
                        // RGB9E5 stores three mantissas with a shared, biased exponent.
                        let scale =
                            f32::from_bits(((packed >> 27) + (127 - 24)) << 23) * input.intensity;
                        Vector3::new(
                            (packed & 511) as f32,
                            ((packed >> 9) & 511) as f32,
                            ((packed >> 18) & 511) as f32,
                        ) * scale
                    })
                    .collect();
                let importance = EnvironmentImportance::new(&faces, orientation, input.horizon);
                (RadianceSource::Cubemap(faces), importance)
            }
            EnvironmentSource::Sky(sky) => {
                let mut faces = Vec::with_capacity(Self::BASE_PIXELS);
                let center = |pixel| (pixel as f32 + 0.5) * 2.0 / Self::SIDE as f32 - 1.0;
                for face in 0..6 {
                    for y in 0..Self::SIDE {
                        for x in 0..Self::SIDE {
                            let point = cube_direction(face, center(x), center(y));
                            faces.push(Vector3::from(sky.radiance(point.into())) * input.intensity);
                        }
                    }
                }
                (
                    RadianceSource::Sky(sky, input.intensity),
                    EnvironmentImportance::new(&faces, orientation, input.horizon),
                )
            }
            EnvironmentSource::Program(_) => return None,
        };
        Some(Self {
            source,
            orientation,
            horizon: input.horizon,
            importance,
        })
    }

    pub(crate) fn sample(&self, direction: Vector3<f32>) -> Vector3<f32> {
        let rotated = self.orientation * direction;
        if !rotated.iter().all(|value| value.is_finite()) || rotated == Vector3::zeros() {
            return Vector3::zeros();
        }
        let weight = if rotated.y < 0.0 {
            1.0 - self.horizon
        } else {
            1.0
        };
        match &self.source {
            RadianceSource::Cubemap(faces) => {
                sample_cube(rotated, Self::SIDE, |face, column, row| {
                    faces[((face as i32 * Self::SIDE + row) * Self::SIDE + column) as usize]
                }) * weight
            }
            RadianceSource::Sky(sky, intensity) => {
                Vector3::from(sky.radiance(rotated.normalize().into())) * (*intensity * weight)
            }
        }
    }
}

/// A luminance-weighted distribution on the cubemap's texel footprints.
pub(crate) struct EnvironmentImportance {
    cumulative: Box<[f64]>,
    total: f64,
    orientation: Matrix3<f32>,
}

impl EnvironmentImportance {
    const SIDE: usize = EnvironmentProbe::FACE_SIZE as usize;
    const TEXEL: f32 = 2.0 / Self::SIDE as f32;

    fn new(faces: &[Vector3<f32>], orientation: Matrix3<f32>, horizon: f32) -> Option<Self> {
        let luminance = |index: usize, rgb: &Vector3<f32>| {
            let value = 0.2126 * rgb.x + 0.7152 * rgb.y + 0.0722 * rgb.z;
            if horizon == 0.0 {
                return value;
            }
            let row = index / Self::SIDE;
            let face = row / Self::SIDE;
            let below = match face {
                2 => false,
                3 => true,
                _ => row % Self::SIDE >= Self::SIDE / 2,
            };
            if below {
                value * (1.0 - horizon)
            } else {
                value
            }
        };
        let (total, peak) = faces
            .iter()
            .enumerate()
            .map(|(index, rgb)| luminance(index, rgb))
            .fold((0.0_f64, 0.0_f32), |(total, peak), value| {
                (total + f64::from(value), peak.max(value))
            });
        // A broad, nearly uniform environment is already well sampled by the cosine lobe.
        if !total.is_finite() || f64::from(peak) * faces.len() as f64 <= 4.0 * total {
            return None;
        }
        let mut cumulative = Vec::with_capacity(faces.len() + 1);
        cumulative.push(0.0);
        let mut total = 0.0;
        for (i, rgb) in faces.iter().enumerate() {
            let x = (i % Self::SIDE) as f32;
            let y = (i / Self::SIDE % Self::SIDE) as f32;
            let u = (x + 0.5) * Self::TEXEL - 1.0;
            let v = (y + 0.5) * Self::TEXEL - 1.0;
            total += f64::from(luminance(i, rgb)) / f64::from(inverse_cube_jacobian(u, v));
            cumulative.push(total);
        }
        Some(Self {
            cumulative: cumulative.into_boxed_slice(),
            total,
            orientation,
        })
    }

    pub(crate) fn sample(&self, selection: f32, vertical: f32) -> (Vector3<f32>, f32) {
        let target = f64::from(selection) * self.total;
        let index = self.cumulative.partition_point(|&bound| bound <= target) - 1;
        let mass = self.cumulative[index + 1] - self.cumulative[index];
        // The position inside the CDF interval supplies a uniform horizontal sub-texel sample.
        let horizontal = ((target - self.cumulative[index]) / mass) as f32;
        let x = (index % Self::SIDE) as f32;
        let y = (index / Self::SIDE % Self::SIDE) as f32;
        let u = (x + horizontal) * Self::TEXEL - 1.0;
        let v = (y + vertical) * Self::TEXEL - 1.0;
        let face = (index / (Self::SIDE * Self::SIDE)) as u32;
        let world = self.orientation.transpose() * cube_direction(face, u, v);
        (world, self.solid_angle_pdf(mass, u, v))
    }

    pub(crate) fn pdf(&self, world: Vector3<f32>) -> f32 {
        let (face, [u, v]) = face_uv(self.orientation * world);
        let pixel = |coord| (((coord + 1.0) / Self::TEXEL) as usize).min(Self::SIDE - 1);
        let index = (face as usize * Self::SIDE + pixel(v)) * Self::SIDE + pixel(u);
        let mass = self.cumulative[index + 1] - self.cumulative[index];
        self.solid_angle_pdf(mass, u, v)
    }

    fn solid_angle_pdf(&self, mass: f64, u: f32, v: f32) -> f32 {
        // Our conditional samples are uniform on the cube plane. Convert their density to sr^-1.
        (mass / self.total) as f32 * inverse_cube_jacobian(u, v) / (Self::TEXEL * Self::TEXEL)
    }
}

fn inverse_cube_jacobian(u: f32, v: f32) -> f32 {
    let length_squared = 1.0 + u * u + v * v;
    length_squared * length_squared.sqrt()
}
