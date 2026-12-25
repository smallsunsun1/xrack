pub fn locked(name: &str, path: &str) -> bool {
    if name == xrack_game::campaign::catalog::BINDING
        || name == "AbilityControl"
        || name == "SkillSet"
            && (path == "automatic" || path == "primary" || path.ends_with(".key"))
    {
        return true;
    }
    if name == "Groups" && path.starts_with("pending") {
        return true;
    }
    if matches!(name, "MotionSource" | "RootMotion" | "MotionMatching") {
        return true;
    }
    if name == "ClipEdits" && path.starts_with("pages") {
        return true;
    }
    if name == "ParticleEffect" && path.contains(".modules") {
        return true;
    }
    if matches!(name, "Retarget" | "StateBlends") {
        return true;
    }
    if name == "MaterialInstance" && path.starts_with("overrides") {
        return true;
    }
    if name == "BlendSpace" && (path.starts_with("points") || path.starts_with("tree")) {
        return true;
    }
    if name == "ControlRig" {
        return !(path.ends_with(".weight")
            || path.ends_with(".degrees")
            || path.ends_with(".offset_cm")
            || path == "live"
            || path.contains(".target["));
    }
    matches!(name, super::logic::NAME | super::motion::NAME)
        || matches!(name, "MotionGraph" | "DecisionGraph" | "MaterialGraph")
            && (path == "graph.entry"
                || path.ends_with(".id")
                || path.ends_with(".len")
                || path.ends_with(".from")
                || path.ends_with(".to")
                || path.ends_with(".kind")
                || name != "MotionGraph" && path.contains("wires["))
}

use super::{invalid, play};
use xrack_game::{
    graph::{DecisionGraph, Domain, Graph, MotionGraph},
    map::WorldMap,
};
pub(crate) fn check_graph(id: u32, graph: &Graph, domain: Domain) -> std::io::Result<()> {
    graph.validate_detailed(domain).map_err(|error| {
        let name = match domain {
            Domain::Motion => "MotionGraph",
            Domain::Behavior => "DecisionGraph",
            Domain::Material => "MaterialGraph",
        };
        invalid(&format!("object #{id}: {name}.graph.{error}"))
    })
}
pub fn validate(map: &WorldMap, id: u32, component: &str) -> std::io::Result<()> {
    match component {
        "MotionGraph" => {
            if let Some(g) = play::read::<MotionGraph>(map, id, component) {
                check_graph(id, &g.graph, Domain::Motion)?;
            }
        }
        "DecisionGraph" => {
            if let Some(g) = play::read::<DecisionGraph>(map, id, component) {
                check_graph(id, &g.graph, Domain::Behavior)?;
            }
        }
        _ => return Err(invalid("Unsupported live graph")),
    }
    Ok(())
}
