//! Resolve user-authored scene joints against reactive models.
use super::skin::MAX_SKIN_JOINTS;
use crate::{RecordValue, Value, VecModel, scene3d::mesh::authored::SceneMeshInputs};
use nalgebra::Matrix4;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, OnceLock},
};
type JointBindings = Arc<[SceneSkinJoint]>;
type JointBindingEntry = ((u64, u64), JointBindings);

const JOINT_BINDING_CACHE_SIZE: usize = 16;
static JOINT_BINDINGS: OnceLock<Mutex<VecDeque<JointBindingEntry>>> = OnceLock::new();

#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct SceneSkinJoint {
    pub(crate) node: Box<str>,
    pub(crate) inverse_bind: Matrix4<f32>,
}

impl SceneSkinJoint {
    pub fn new(node: &str, inverse_bind: Option<[[f64; 4]; 4]>) -> Option<Self> {
        if node.is_empty() {
            return None;
        }
        let matrix = inverse_bind.map_or_else(Matrix4::identity, |rows| {
            Matrix4::from_fn(|row, col| rows[row][col] as f32)
        });
        if std::array::from_fn::<_, 4, _>(|col| matrix[(3, col)]) != [0.0, 0.0, 0.0, 1.0]
            || !matrix.iter().all(|value| value.is_finite())
            || matrix
                .try_inverse()
                .is_none_or(|inverse| !inverse.iter().all(|value| value.is_finite()))
        {
            return None;
        }
        Some(Self {
            node: node.into(),
            inverse_bind: matrix,
        })
    }

    pub(crate) fn from_record(row: &RecordValue) -> Option<Self> {
        let Value::String(node) = row.field("node")? else {
            return None;
        };
        let inverse_bind = match row.field("inverse-bind") {
            Some(Value::Record(matrix)) => {
                let mut rows = [[0.0; 4]; 4];
                for (row, fields) in rows.iter_mut().zip(crate::scene3d::CAMERA_MATRIX_FIELDS) {
                    for (value, field) in row.iter_mut().zip(fields) {
                        let Value::Float(number) = matrix.field(field)? else {
                            return None;
                        };
                        *value = *number;
                    }
                }
                Some(rows)
            }
            _ => None,
        };
        Self::new(node, inverse_bind)
    }
}

#[doc(hidden)]
pub fn prepare_scene_skin_joints<T: 'static>(
    inputs: &SceneMeshInputs,
    model: &VecModel<T>,
    convert: impl FnMut(&T) -> Option<SceneSkinJoint>,
) -> Option<JointBindings> {
    let stamp = inputs.remember(model);
    if model.is_empty() {
        return None;
    }
    let cache = JOINT_BINDINGS.get_or_init(Mutex::default);
    if let Ok(mut cache) = cache.lock()
        && let Some(index) = cache.iter().position(|(key, _)| *key == stamp)
        && let Some(entry) = cache.remove(index)
    {
        let bindings = entry.1.clone();
        cache.push_front(entry);
        return Some(bindings);
    }
    let (count, rows) = model.inspect_rows(0, MAX_SKIN_JOINTS, convert);
    let bindings = if count > MAX_SKIN_JOINTS {
        Arc::default()
    } else {
        rows.into_iter()
            .collect::<Option<JointBindings>>()
            .unwrap_or_default()
    };
    if let Ok(mut cache) = cache.lock() {
        cache.truncate(JOINT_BINDING_CACHE_SIZE - 1);
        cache.push_front((stamp, bindings.clone()));
    }
    Some(bindings)
}

#[cfg(test)]
mod tests {
    use super::{Arc, SceneMeshInputs, SceneSkinJoint, VecModel, prepare_scene_skin_joints};

    #[test]
    fn authored_bindings_are_cached_until_the_joint_model_changes() {
        let joints = VecModel::from(vec!["hinge".to_owned()]);
        let prepare = |node: &String| SceneSkinJoint::new(node, None);
        let first =
            prepare_scene_skin_joints(&SceneMeshInputs::default(), &joints, prepare).unwrap();
        let reused = prepare_scene_skin_joints(&SceneMeshInputs::default(), &joints, |_| {
            panic!("the joint bindings should already be cached")
        })
        .unwrap();
        assert!(Arc::ptr_eq(&first, &reused));
        assert!(joints.set_row(0, "root-bone".to_owned()));
        let edited =
            prepare_scene_skin_joints(&SceneMeshInputs::default(), &joints, prepare).unwrap();
        assert!(!Arc::ptr_eq(&first, &edited));
        assert_eq!(edited[0].node.as_ref(), "root-bone");
    }
}
