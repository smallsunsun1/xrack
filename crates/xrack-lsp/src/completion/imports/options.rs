//! Context-sensitive string choices in scene and physics declarations.

use super::captures::capture_output_declarations;
use super::context::{in_named_record_list, in_shader_texture_inputs};
use super::rows::{enclosing_array, enclosing_block, literal_field_value};
use crate::analysis::Source;
use crate::completion::{Index, Role};
use crate::editor_tokens::Token;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use xrack_parser::builtins::PhysicsFunction;

fn in_named_record(tokens: &[Token<'_>], position: usize, name: &str) -> bool {
    let Some(record) =
        enclosing_block(tokens, position).and_then(|open| tokens.get(open.checked_sub(1)?))
    else {
        return false;
    };
    tokens.windows(3).any(|field| {
        field[0].text == name && matches!(field[1].text, ":" | "<-") && field[2].text == record.text
    })
}

fn in_authored_geometry(tokens: &[Token<'_>], position: usize) -> bool {
    if in_named_record(tokens, position, "geometry") {
        return true;
    }
    let Some(record) =
        enclosing_block(tokens, position).and_then(|open| tokens.get(open.checked_sub(1)?))
    else {
        return false;
    };
    tokens.windows(3).enumerate().any(|(index, field)| {
        field[0].text == "struct"
            && field[1].text == record.text
            && field[2].text == "{"
            && literal_field_value(tokens, index + 2, "vertices").is_some()
    })
}

fn in_collision_shapes(tokens: &[Token<'_>], position: usize) -> bool {
    let Some(record) =
        enclosing_block(tokens, position).and_then(|open| tokens.get(open.checked_sub(1)?))
    else {
        return false;
    };
    record.text == "CollisionShape3D"
        || tokens.windows(4).any(|field| {
            field[0].text == "collision-shapes"
                && matches!(field[1].text, ":" | "<-")
                && field[2].text == "["
                && field[3].text == record.text
        })
}

fn physics_shape_argument(tokens: &[Token<'_>], position: usize) -> Option<PhysicsFunction> {
    use xrack_parser::builtins::{self, FunctionKind};
    let list = enclosing_array(tokens, enclosing_block(tokens, position)?)?;
    crate::completion::symbols::active_calls(tokens[..list].iter()).find_map(
        |(callee, argument)| {
            let [receiver, dot, name] = tokens.get(callee.checked_sub(2)?..=callee)? else {
                return None;
            };
            if argument != 3 || receiver.text != "Physics3D" || dot.text != "." {
                return None;
            }
            let FunctionKind::Physics(kind) = builtins::function(receiver.text, name.text)?.kind
            else {
                return None;
            };
            kind.uses_shape_list().then_some(kind)
        },
    )
}

fn joint_endpoint_options(
    tokens: &[Token<'_>],
    text_len: usize,
    cursor: usize,
    prefix: &str,
    range: &Value,
) -> Option<Vec<Value>> {
    let code: Vec<_> = tokens.iter().filter(|token| token.code()).collect();
    let index = Index::new(&code, text_len);
    let joint = &index.scopes[index.scope_at(cursor)];
    if !matches!(
        joint.role,
        Role::Element {
            kind: "PhysicsJoint3D",
            ..
        }
    ) {
        return None;
    }
    Some(
        index
            .scopes
            .iter()
            .filter_map(|scope| {
                let Role::Element {
                    kind: "RigidBody3D",
                    id: Some(id),
                } = scope.role
                else {
                    return None;
                };
                (scope.parent == joint.parent && id.starts_with(prefix)).then(|| {
                    json!({
                        "label": id,
                        "kind": 12,
                        "detail": "rigid body in this viewport",
                        "textEdit": {"range": range, "newText": id},
                    })
                })
            })
            .collect(),
    )
}

pub(in crate::completion) fn scene_uv_slots(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    let end = tokens.partition_point(|token| token.range.start < cursor);
    let number = |token: &&Token<'_>| {
        token.range.start <= cursor
            && cursor <= token.range.end
            && !token.text.is_empty()
            && token.text.bytes().all(|byte| byte.is_ascii_digit())
    };
    let typed = end
        .checked_sub(1)
        .and_then(|index| tokens.get(index))
        .filter(number);
    let field_end = end - usize::from(typed.is_some());
    let field_index = field_end.checked_sub(2)?;
    let [field, colon] = tokens.get(field_index..field_end)? else {
        return None;
    };
    if field.text != "uv-set" || !matches!(colon.text, ":" | "<-") {
        return None;
    }
    let material_fields = xrack_parser::builtins::SCENE_MATERIAL_MAP_FIELDS
        .iter()
        .copied();
    if !material_fields
        .chain(["base-item"])
        .any(|name| in_named_record(tokens, field_index, name))
    {
        return None;
    }
    let prefix = typed.map_or("", |token| &token.text[..cursor - token.range.start]);
    let range = typed
        .or_else(|| tokens.get(end).filter(number))
        .map_or_else(
            || source.range(cursor, cursor),
            |token| source.range(token.range.start, token.range.end),
        );
    Some(
        ["0", "1"]
            .into_iter()
            .filter(|slot| slot.starts_with(prefix))
            .map(|slot| {
                json!({
                    "label": slot, "kind": 12, "detail": format!("Texture coordinate set {slot}"),
                    "textEdit": { "range": range, "newText": slot },
                })
            })
            .collect(),
    )
}

pub(in crate::completion) fn scene_string_options(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    text_len: usize,
) -> Option<Vec<Value>> {
    let end = tokens.partition_point(|token| token.range.start < cursor);
    let [field, colon, literal] = tokens.get(end.checked_sub(3)?..end)? else {
        return None;
    };
    if matches!(field.text, "first" | "second")
        && matches!(colon.text, ":" | "<-")
        && literal.text.starts_with('"')
        && literal.blocks_completion(cursor)
    {
        let prefix = &literal.text[1..cursor - literal.range.start];
        let range = source.range(
            literal.range.start + 1,
            literal.range.end - usize::from(literal.quoted()),
        );
        return joint_endpoint_options(tokens, text_len, cursor, prefix, &range);
    }
    let physics = if field.text == "shape" {
        physics_shape_argument(tokens, end - 3)
    } else {
        None
    };
    let options = string_candidates(field.text, tokens, end, physics.is_some())?;
    if !matches!(colon.text, ":" | "<-")
        || !literal.text.starts_with('"')
        || !literal.blocks_completion(cursor)
    {
        return None;
    }
    let code: Vec<_> = tokens.iter().filter(|token| token.code()).collect();
    let index = Index::new(&code, text_len);
    let role = index.scopes[index.scope_at(cursor)].role;
    let direct_light = matches!(
        role,
        Role::Element {
            kind: "Light3D",
            ..
        } | Role::Component {
            base: "Light3D",
            ..
        }
    );
    if !accepts_string_option(field.text, role, direct_light) {
        return None;
    }
    let inherit_precision = field.text == "shadow-map-precision"
        && (direct_light || matches!(role, Role::RecordValue(_)));
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    let named_outputs: BTreeSet<_> = (field.text == "attachment")
        .then(|| capture_output_declarations(tokens, end - 3))
        .flatten()
        .into_iter()
        .flatten()
        .filter_map(|name| serde_json::from_str::<String>(name.text).ok())
        .collect();
    Some(
        options
            .iter()
            .copied()
            .chain(
                named_outputs
                    .iter()
                    .map(|name| (name.as_str(), "Named capture color attachment")),
            )
            .filter(|(kind, _)| physics != Some(PhysicsFunction::AddTrigger) || *kind != "mesh")
            .chain(
                physics
                    .is_some()
                    .then_some(("convex-mesh", "Convex hull of the mesh resource")),
            )
            .chain(
                physics
                    .is_some_and(|kind| kind != PhysicsFunction::AddTrigger)
                    .then_some((
                        "heightfield",
                        "Grid of heights from a heightfield PNG for a fixed or kinematic body",
                    )),
            )
            .chain(
                (physics == Some(PhysicsFunction::AddBody))
                    .then_some(("plane", "Fixed plane, the only shape of a zero-mass body")),
            )
            .chain(inherit_precision.then_some(("inherit", "Use the viewport's shadow precision")))
            .filter(|(kind, _)| kind.starts_with(prefix))
            .map(|(kind, detail)| {
                json!({
                    "label": kind,
                    "kind": 12,
                    "detail": detail,
                    "textEdit": {"range": range, "newText": kind},
                })
            })
            .collect(),
    )
}

fn string_candidates(
    field: &str,
    tokens: &[Token<'_>],
    end: usize,
    physics: bool,
) -> Option<&'static [(&'static str, &'static str)]> {
    Some(match field {
        "mesh" | "emitter-mesh" | "particle-model" | "attractor-mesh" => {
            xrack_parser::builtins::SCENE_PRIMITIVE_MESHES
        }
        "shape" if physics || in_collision_shapes(tokens, end - 3) => {
            xrack_parser::builtins::SCENE_COLLISION_SHAPES
        }
        "shape" => xrack_parser::builtins::SCENE_PARAMETRIC_SHAPES,
        "area-shape" => xrack_parser::builtins::AREA_2D_SHAPES,
        "topology" if in_authored_geometry(tokens, end - 3) => {
            xrack_parser::builtins::SCENE_MESH_TOPOLOGIES
        }
        "body-kind" => xrack_parser::builtins::SCENE_PHYSICS_BODY_KINDS,
        "mass-mode" => xrack_parser::builtins::SCENE_PHYSICS_MASS_MODES,
        "joint-kind" => xrack_parser::builtins::SCENE_PHYSICS_JOINT_KINDS,
        "camera-kind" => xrack_parser::builtins::SCENE_CAMERA_KINDS,
        "camera-fov-axis" => xrack_parser::builtins::SCENE_CAMERA_FOV_AXES,
        "billboard-mode" => xrack_parser::builtins::ITEM_2D_BILLBOARD_MODES,
        "distance-model" => xrack_parser::builtins::SOUND_DISTANCE_MODELS,
        "spatial-mode" => xrack_parser::builtins::SOUND_SPATIAL_MODES,
        "camera-clip-space" => xrack_parser::builtins::SCENE_CAMERA_CLIP_SPACES,
        "skybox-mode" => xrack_parser::builtins::SCENE_SKYBOX_MODES,
        "material-workflow" => xrack_parser::builtins::SCENE_MATERIAL_WORKFLOWS,
        "alpha-mode" => xrack_parser::builtins::SCENE_ALPHA_MODES,
        "color-model" => xrack_parser::builtins::SCENE_RANDOM_COLOR_MODELS,
        "blend-mode" if in_named_record(tokens, end - 3, "pipeline-state") => {
            xrack_parser::builtins::SCENE_CAPTURE_BLENDS
        }
        "blend-mode" => xrack_parser::builtins::SCENE_MATERIAL_BLEND_MODES,
        "compare" if in_named_record(tokens, end - 3, "stencil") => {
            xrack_parser::builtins::SCENE_CAPTURE_DEPTH_COMPARES
        }
        "fail" | "depth-fail" | "pass" if in_named_record(tokens, end - 3, "stencil") => {
            xrack_parser::builtins::SCENE_CAPTURE_STENCIL_OPS
        }
        "color-operation" | "alpha-operation"
            if in_named_record(tokens, end - 3, "target-blend")
                || in_named_record_list(tokens, end - 3, "target-blends") =>
        {
            xrack_parser::builtins::SCENE_CAPTURE_BLEND_OPERATIONS
        }
        "source-color" | "destination-color" | "source-alpha" | "destination-alpha"
            if in_named_record(tokens, end - 3, "target-blend")
                || in_named_record_list(tokens, end - 3, "target-blends") =>
        {
            xrack_parser::builtins::SCENE_CAPTURE_BLEND_FACTORS
        }
        "depth-compare" => xrack_parser::builtins::SCENE_CAPTURE_DEPTH_COMPARES,
        "polygon-mode" => xrack_parser::builtins::SCENE_CAPTURE_POLYGON_MODES,
        "material-mode" if in_named_record_list(tokens, end - 3, "subpasses") => {
            xrack_parser::builtins::SCENE_CAPTURE_MATERIAL_MODES
        }
        "depth-draw-mode" => xrack_parser::builtins::SCENE_DEPTH_DRAW_MODES,
        "cull-mode" => xrack_parser::builtins::SCENE_CULL_MODES,
        "wrap-u" | "wrap-v" | "wrap-w" => xrack_parser::builtins::SCENE_TEXTURE_WRAP,
        "min-filter" | "mag-filter" => xrack_parser::builtins::SCENE_TEXTURE_FILTER,
        "filter" if in_shader_texture_inputs(tokens, end - 3) => {
            xrack_parser::builtins::SCENE_TEXTURE_FILTER
        }
        "attachment" if in_named_record_list(tokens, end - 3, "target-blends") => {
            xrack_parser::builtins::SCENE_CAPTURE_TARGET_BLEND_ATTACHMENTS
        }
        "attachment" if in_shader_texture_inputs(tokens, end - 3) => {
            xrack_parser::builtins::SCENE_CAPTURE_ATTACHMENTS
        }
        "color-space" if in_shader_texture_inputs(tokens, end - 3) => {
            xrack_parser::builtins::SCENE_EFFECT_COLOR_SPACES
        }
        "renderables"
            if enclosing_block(tokens, end - 3)
                .and_then(|row| enclosing_array(tokens, row))
                .and_then(|list| tokens.get(list.checked_sub(2)?..list))
                .is_some_and(|prefix| {
                    matches!(prefix[0].text, "scene-captures" | "subpasses")
                        && matches!(prefix[1].text, ":" | "<-")
                }) =>
        {
            xrack_parser::builtins::SCENE_CAPTURE_RENDERABLES
        }
        "output-format"
        | "color-format"
        | "material-data-format"
        | "material-data-1-format"
        | "material-data-2-format" => xrack_parser::builtins::SCENE_EFFECT_FORMATS,
        "format" if in_named_record_list(tokens, end - 3, "color-attachments") => {
            xrack_parser::builtins::SCENE_EFFECT_FORMATS
        }
        "format" if in_named_record(tokens, end - 3, "depth-stencil-attachment") => {
            xrack_parser::builtins::SCENE_CAPTURE_DEPTH_FORMATS
        }
        "mip-filter" => xrack_parser::builtins::SCENE_TEXTURE_MIPS,
        "refresh-mode" => xrack_parser::builtins::REFLECTION_REFRESH_MODES,
        "time-slicing" => xrack_parser::builtins::REFLECTION_TIME_SLICING,
        "kind"
            if enclosing_block(tokens, end - 3)
                .and_then(|open| tokens.get(open.checked_sub(1)?))
                .is_some_and(|kind| kind.text == "Light3D") =>
        {
            xrack_parser::builtins::SCENE_LIGHT_KINDS
        }
        "kind"
            if enclosing_block(tokens, end - 3)
                .and_then(|row| enclosing_array(tokens, row))
                .and_then(|list| tokens.get(list.checked_sub(2)?..list))
                .is_some_and(|prefix| {
                    matches!(prefix[0].text, "lights" | "particle-lights") && prefix[1].text == ":"
                }) =>
        {
            xrack_parser::builtins::SCENE_LIGHT_KINDS
        }
        "shadow-filter" => xrack_parser::builtins::SCENE_SHADOW_FILTERS,
        "shadow-sampling" => xrack_parser::builtins::SCENE_SHADOW_SAMPLING,
        "bake-mode" => xrack_parser::builtins::SCENE_LIGHT_BAKE_MODES,
        "lightmap-mode" => xrack_parser::builtins::LIGHTMAP_MODES,
        "bake-role" => xrack_parser::builtins::SCENE_BAKE_ROLES,
        "scope" => xrack_parser::builtins::SECTION_PLANE_SCOPES,
        "interpolation" => xrack_parser::builtins::PATH3D_INTERPOLATION,
        "sweep-profile" => xrack_parser::builtins::PATH3D_SWEEP_PROFILES,
        "fog-shape" => xrack_parser::builtins::FOG_VOLUME_SHAPES,
        "sprite-playback" => xrack_parser::builtins::PARTICLE_SPRITE_PLAYBACK,
        "particle-blend-mode" => xrack_parser::builtins::PARTICLE_BLEND_MODES,
        "model-blend-mode" => xrack_parser::builtins::MODEL_BLEND_MODES,
        "model-blend-order" => xrack_parser::builtins::MODEL_BLEND_ORDERS,
        "particle-sort-mode" => xrack_parser::builtins::PARTICLE_SORT_MODES,
        "follow-burst-at" => xrack_parser::builtins::FOLLOW_BURST_EVENTS,
        "trail-texcoord-mode" => xrack_parser::builtins::TRAIL_TEXCOORD_MODES,
        "emitter-shape" => xrack_parser::builtins::PARTICLE_EMITTER_SHAPES,
        "attractor-shape" => xrack_parser::builtins::PARTICLE_ATTRACTOR_SHAPES,
        "affector-kind" => xrack_parser::builtins::PARTICLE_AFFECTOR_KINDS,
        "scale-mode" => xrack_parser::builtins::PARTICLE_SCALE_MODES,
        "scale-easing" => xrack_parser::builtins::PARTICLE_SCALE_EASINGS,
        "velocity-mode" => xrack_parser::builtins::PARTICLE_VELOCITY_MODES,
        "particle-align-mode" => xrack_parser::builtins::PARTICLE_ALIGNMENT_MODES,
        "fade-in-effect" | "fade-out-effect" => xrack_parser::builtins::PARTICLE_FADE_EFFECTS,
        xrack_parser::builtins::SCENE_REPEATER_MODEL_ACCESS => {
            xrack_parser::builtins::SCENE_REPEATER_ACCESS_MODES
        }
        "temporal-aa-mode" => xrack_parser::builtins::TEMPORAL_AA_MODES,
        "render-mode" => xrack_parser::builtins::SCENE_RENDER_MODES,
        "render-format" => xrack_parser::builtins::SCENE_RENDER_FORMATS,
        "oit-method" => xrack_parser::builtins::SCENE_OIT_METHODS,
        "bloom-blend-mode" => xrack_parser::builtins::SCENE_BLOOM_BLEND_MODES,
        "material-debug" => xrack_parser::builtins::SCENE_MATERIAL_DEBUG_MODES,
        "shadow-map-precision" => xrack_parser::builtins::SCENE_SHADOW_PRECISIONS,
        "render-overrides" => xrack_parser::builtins::SCENE_RENDER_OVERRIDES,
        property if xrack_parser::builtins::SCENE_VERTEX_MASK_FIELDS.contains(&property) => {
            xrack_parser::builtins::SCENE_VERTEX_MASK_CHANNELS
        }
        property => {
            let (_, rgb) = xrack_parser::builtins::SCENE_MATERIAL_CHANNEL_FIELDS
                .iter()
                .find(|(name, _)| *name == property)?;
            if *rgb {
                xrack_parser::builtins::COLOR_TEXTURE_CHANNELS
            } else {
                xrack_parser::builtins::SCALAR_TEXTURE_CHANNELS
            }
        }
    })
}
fn accepts_string_option(field: &str, role: Role<'_>, direct_light: bool) -> bool {
    if field == xrack_parser::builtins::SCENE_REPEATER_MODEL_ACCESS {
        matches!(
            role,
            Role::Element {
                kind: "Repeater3D",
                ..
            }
        )
    } else if matches!(field, "shape" | "body-kind" | "joint-kind")
        && matches!(
            role,
            Role::Element {
                kind: "CollisionShape3D" | "RigidBody3D" | "PhysicsJoint3D",
                ..
            }
        )
    {
        true
    } else if field == "area-shape" {
        matches!(
            role,
            Role::Element { kind: "Area2D", .. } | Role::Component { base: "Area2D", .. }
        )
    } else if field == "mass-mode" {
        matches!(
            role,
            Role::Element {
                kind: "RigidBody3D",
                ..
            } | Role::Component {
                base: "RigidBody3D",
                ..
            }
        )
    } else if matches!(
        field,
        "camera-kind" | "camera-fov-axis" | "camera-clip-space"
    ) {
        matches!(
            role,
            Role::RecordValue(_)
                | Role::Element {
                    kind: "Camera3D",
                    ..
                }
                | Role::Component {
                    base: "Camera3D",
                    ..
                }
        )
    } else if field == "billboard-mode" {
        matches!(
            role,
            Role::Element { kind: "Item2D", .. } | Role::Component { base: "Item2D", .. }
        )
    } else if matches!(
        field,
        "lightmap-mode" | "bake-role" | "model-blend-mode" | "model-blend-order"
    ) {
        matches!(
            role,
            Role::RecordValue(_)
                | Role::Element {
                    kind: "Model3D",
                    ..
                }
                | Role::Component {
                    base: "Model3D",
                    ..
                }
        )
    } else if (direct_light
        && matches!(
            field,
            "kind" | "shadow-filter" | "shadow-sampling" | "shadow-map-precision" | "bake-mode"
        ))
        || (matches!(field, "refresh-mode" | "time-slicing")
            && matches!(
                role,
                Role::Element {
                    kind: "ReflectionProbe3D",
                    ..
                } | Role::Component {
                    base: "ReflectionProbe3D",
                    ..
                }
            ))
    {
        true
    } else if matches!(field, "interpolation" | "sweep-profile") {
        matches!(
            role,
            Role::Element { kind: "Path3D", .. } | Role::Component { base: "Path3D", .. }
        )
    } else if field == "scope" {
        matches!(
            role,
            Role::Element {
                kind: "SectionPlane3D",
                ..
            } | Role::Component {
                base: "SectionPlane3D",
                ..
            }
        )
    } else if field == "fog-shape"
        && matches!(
            role,
            Role::Element {
                kind: "FogVolume3D",
                ..
            } | Role::Component {
                base: "FogVolume3D",
                ..
            }
        )
    {
        true
    } else if matches!(field, "distance-model" | "spatial-mode") {
        matches!(
            role,
            Role::Element {
                kind: "SoundEffect",
                ..
            }
        )
    } else if matches!(
        field,
        "temporal-aa-mode"
            | "render-mode"
            | "render-format"
            | "render-overrides"
            | "material-debug"
            | "oit-method"
            | "bloom-blend-mode"
    ) {
        matches!(
            role,
            Role::Element {
                kind: "SceneView3D",
                ..
            }
        )
    } else {
        matches!(
            role,
            Role::RecordValue(_)
                | Role::Element {
                    kind: "ParticleEmitter3D" | "ParticleAffector3D",
                    ..
                }
        ) || field == "shadow-map-precision"
            && matches!(
                role,
                Role::Element {
                    kind: "SceneView3D",
                    ..
                }
            )
    }
}
