//! Project the authored inputs for analytic particle motion.
pub use crate::scene3d::prepared::model_blend::{ModelBlend, ModelBlendDefinition, ModelBlendPose};
use crate::{RecordValue, Value};

#[doc(hidden)]
pub fn record_model_blend(row: &RecordValue) -> Option<ModelBlend> {
    model_blend_from_fields(|name| row.field(name).map(Value::property_ref))
}

pub(crate) fn model_blend_from_fields<'a>(
    field: impl Fn(&str) -> Option<crate::PropertyRef<'a>>,
) -> Option<ModelBlend> {
    let crate::PropertyRef::String(mode) = field("model-blend-mode")? else {
        return None;
    };
    let base = ModelBlendDefinition::default();
    let scalar = |name, fallback| match field(name) {
        Some(crate::PropertyRef::Float(value)) => value,
        _ => fallback,
    };
    let vector = |name, fallback| match field(name) {
        Some(crate::PropertyRef::Vector3D(value)) => *value,
        _ => fallback,
    };
    let string = |name| match field(name) {
        Some(crate::PropertyRef::String(value)) => value.as_str(),
        _ => "",
    };
    ModelBlendDefinition {
        mode,
        end_node: string("model-blend-end-node"),
        activation_node: string("model-blend-activation-node"),
        activation_speed: scalar("model-blend-activation-speed", base.activation_speed),
        order: match field("model-blend-order") {
            Some(crate::PropertyRef::String(order)) => order,
            _ => base.order,
        },
        time: scalar("model-blend-time", base.time),
        duration: scalar("model-blend-duration", base.duration),
        stagger: scalar("model-blend-stagger", base.stagger),
        arrival: scalar("model-blend-arrival", base.arrival),
        origin: match field("model-blend-origin") {
            Some(crate::PropertyRef::Point3D(value)) => *value,
            _ => base.origin,
        },
        offset: vector("model-blend-offset", base.offset),
        orientation: match field("model-blend-orientation") {
            Some(crate::PropertyRef::Quaternion3D(value)) => *value,
            _ => base.orientation,
        },
        scale: vector("model-blend-scale", base.scale),
        velocity: vector("model-blend-velocity", base.velocity),
        spread: vector("model-blend-spread", base.spread),
        gravity: vector("model-blend-gravity", base.gravity),
        spin: vector("model-blend-spin", base.spin),
        axis: vector("model-blend-axis", base.axis),
        seed: match field("model-blend-seed") {
            Some(crate::PropertyRef::Int(seed)) => seed,
            _ => base.seed,
        },
    }
    .prepare()
}
