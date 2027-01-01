//! Immutable instance-file rows. Live tables can also be paged or generated.
use crate::scene3d::{hierarchy::SceneTransform, lighting::linear_srgb_channel};
use std::{ops::Range, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InstancePlacement {
    pub transform: SceneTransform,
    pub tint: InstanceTint,
    pub data: Option<[f32; 4]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum InstanceTint {
    Linear([f32; 4]),
    Srgb([f32; 4]),
}

impl InstanceTint {
    pub fn linear(self) -> [f32; 4] {
        match self {
            Self::Linear(rgba) => rgba,
            Self::Srgb([r, g, b, a]) => [
                linear_srgb_channel(r),
                linear_srgb_channel(g),
                linear_srgb_channel(b),
                a,
            ],
        }
    }
}

/// A window in the original source table, preserving its row indices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct InstanceRange {
    start: usize,
    count: usize,
}

impl InstanceRange {
    pub fn new(start: i64, count: i64) -> Self {
        Self {
            start: usize::try_from(start.max(0)).unwrap_or(usize::MAX),
            count: usize::try_from(count).unwrap_or(usize::MAX),
        }
    }

    pub fn indices(self, rows: usize) -> Range<usize> {
        let start = self.start.min(rows);
        start..start + self.count.min(rows - start)
    }
}

impl Default for InstanceRange {
    fn default() -> Self {
        Self::new(0, -1)
    }
}

/// Validated placements without a model identity or reactive row cache.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InstanceTableData(pub(in crate::scene3d) Arc<[InstancePlacement]>);

impl InstanceTableData {
    /// Decode a resource from 20 little-endian floats per row, without a file header.
    #[doc(hidden)]
    pub fn from_packed(bytes: &[u8]) -> Option<Self> {
        let (rows, remainder) = bytes.as_chunks::<80>();
        if !remainder.is_empty() || rows.len() > crate::scene3d::MAX_MESH_INSTANCES {
            return None;
        }
        Self::from_rows(rows.iter().map(|row| {
            let (words, _) = row.as_chunks::<4>();
            std::array::from_fn(|part| {
                std::array::from_fn(|lane| f32::from_le_bytes(words[part * 4 + lane]))
            })
        }))
    }

    /// Decode three affine rows, a linear RGBA tint and four custom channels.
    #[doc(hidden)]
    pub fn from_rows(rows: impl ExactSizeIterator<Item = [[f32; 4]; 5]>) -> Option<Self> {
        if rows.len() > crate::scene3d::MAX_MESH_INSTANCES {
            return None;
        }
        let placements = rows
            .map(|[x, y, z, tint, data]| {
                let transform = SceneTransform::from_instance_rows([x, y, z])?;
                if !tint.iter().all(|value| (0.0..=1.0).contains(value))
                    || !data.iter().all(|value| value.is_finite())
                {
                    return None;
                }
                Some(InstancePlacement {
                    transform,
                    tint: InstanceTint::Linear(tint),
                    data: Some(data),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self(placements.into()))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn packed_words(&self) -> impl Iterator<Item = f32> + '_ {
        self.0.iter().flat_map(|row| row.packed_words())
    }
}

impl InstancePlacement {
    pub(in crate::scene3d) fn packed_words(self) -> impl Iterator<Item = f32> {
        self.transform
            .rows()
            .into_iter()
            .chain([self.tint.linear(), self.data.unwrap_or_default()])
            .flatten()
    }
}
