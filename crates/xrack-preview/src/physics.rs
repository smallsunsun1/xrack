//! Project world state and physics operations for preview requests.

use super::*;

pub(super) fn world_batch(
    instance: &Instance,
    edits: Vec<PlacementEdit>,
) -> Result<(), PreviewError> {
    use xrack_interpreter::ValueType;
    use xrack_runtime::{
        Length, Point2D, RecordList, RecordValue,
        scene3d::{Point3D, Vector3D},
    };
    const METHOD: &str = "xrack-world-batch";
    if edits.is_empty() || edits.len() > 512 {
        return Err(failure("Invalid placement batch length"));
    }
    let Some((_, [ValueType::RecordList(name)], Some(ValueType::Bool))) = instance
        .callbacks()
        .find(|(method, _, _)| *method == METHOD)
    else {
        return Err(failure("Missing layout batch method"));
    };
    let mut seen = std::collections::BTreeSet::new();
    let mut rows = Vec::with_capacity(edits.len());
    let vector = |[x, y, z]: [f64; 3]| Value::Vector3D(Vector3D::new(x, y, z));
    for edit in edits {
        let ticket = edit
            .ticket
            .parse::<i64>()
            .map_err(|_| failure("Invalid placement ticket"))?;
        if !(0..2048).contains(&edit.index)
            || !seen.insert(edit.index)
            || ticket <= 0
            || !edit
                .center
                .into_iter()
                .chain(edit.position)
                .chain(edit.rotation)
                .all(f64::is_finite)
            || !edit.scale.into_iter().all(|v| (0.01..=100.).contains(&v))
        {
            return Err(failure("Invalid or duplicate placement in batch"));
        }
        let [x, y, z] = edit.position;
        rows.push(RecordValue::new(
            name.clone(),
            [
                ("index".into(), Value::Int(edit.index)),
                ("ticket".into(), Value::Int(ticket)),
                (
                    "center".into(),
                    Value::Point2D(Point2D::new(Length(edit.center[0]), Length(edit.center[1]))),
                ),
                ("position".into(), Value::Point3D(Point3D::new(x, y, z))),
                ("rotation".into(), vector(edit.rotation)),
                ("scale".into(), vector(edit.scale)),
            ]
            .into(),
        ));
    }
    let value = Value::RecordList(RecordList::new(name.clone(), rows));
    if instance.invoke(METHOD, &[value])? != Some(Value::Bool(true)) {
        return Err(failure("The placement group is no longer active."));
    }
    Ok(())
}

pub(super) fn world_offset(
    instance: &Instance,
    child: i64,
    ticket: &str,
    parent: i64,
    parent_ticket: &str,
) -> Result<serde_json::Value, PreviewError> {
    let generation = |s: &str| {
        s.parse::<i64>()
            .ok()
            .filter(|v| *v > 0)
            .ok_or_else(|| failure("Invalid part ticket"))
    };
    if child == parent || !(0..2048).contains(&child) || !(0..2048).contains(&parent) {
        return Err(failure("Invalid part or parent"));
    }
    let Some(Value::Record(row)) = instance.invoke(
        "xrack-world-offset",
        &[
            Value::Int(child),
            Value::Int(generation(ticket)?),
            Value::Int(parent),
            Value::Int(generation(parent_ticket)?),
        ],
    )?
    else {
        return Err(failure("Missing prefab offset"));
    };
    let (
        Some(Value::Bool(true)),
        Some(Value::Point2D(c)),
        Some(Value::Point3D(p)),
        Some(Value::Quaternion3D(q)),
    ) = (
        row.field("valid"),
        row.field("center"),
        row.field("position"),
        row.field("orientation"),
    )
    else {
        return Err(failure("The part or parent changed. Select them again."));
    };
    if ![c.x.0, c.y.0, p.x, p.y, p.z]
        .into_iter()
        .all(f64::is_finite)
    {
        return Err(failure("Invalid local pose"));
    }
    Ok(
        serde_json::json!({"center":[c.x.0,c.y.0],"position":[p.x,p.y,p.z],"orientation":q.components()}),
    )
}

fn world_motions(
    items: &mut [serde_json::Value],
    snapshot: &xrack_runtime::RecordValue,
) -> Result<(), PreviewError> {
    let Some(Value::RecordList(rows)) = snapshot.field("motions") else {
        return Ok(());
    };
    if rows.model().len() > items.len() {
        return Err(failure("Too many body samples"));
    }
    for i in 0..rows.model().len() {
        let row = rows
            .model()
            .row(i)
            .ok_or_else(|| failure("Missing body sample"))?;
        let (
            Some(Value::Int(index)),
            Some(Value::Int(ticket)),
            Some(Value::String(mode)),
            Some(Value::Float(mass)),
            Some(Value::Bool(sleeping)),
            Some(Value::Vector3D(v)),
            Some(Value::Vector3D(spin)),
            Some(Value::Vector2D(map)),
        ) = (
            row.field("index"),
            row.field("ticket"),
            row.field("mode"),
            row.field("mass"),
            row.field("sleeping"),
            row.field("velocity"),
            row.field("spin"),
            row.field("map-speed"),
        )
        else {
            return Err(failure("Invalid body sample"));
        };
        let Some(item) = usize::try_from(*index).ok().and_then(|i| items.get_mut(i)) else {
            return Err(failure("Invalid rigid body index"));
        };
        if *ticket <= 0
            || item["ticket"].as_str().and_then(|v| v.parse::<i64>().ok()) != Some(*ticket)
            || item["parent"] != -1
            || !item["motion"].is_null()
            || !matches!(mode.as_str(), "Fixed" | "Planar" | "Spatial")
            || ![
                *mass, v.x, v.y, v.z, spin.x, spin.y, spin.z, map.x.0, map.y.0,
            ]
            .into_iter()
            .all(f64::is_finite)
        {
            return Err(failure("Invalid or expired rigid body"));
        }
        item["motion"] = serde_json::json!({
            "mode":mode,"mass":mass,"sleeping":sleeping,"velocity":[v.x,v.y,v.z],
            "spin":[spin.x,spin.y,spin.z],"mapSpeed":[map.x.0,map.y.0]
        });
    }
    Ok(())
}

fn world_impacts(
    snapshot: &xrack_runtime::RecordValue,
    items: &[serde_json::Value],
    projection: Option<&scene_edit::WorldProjection<'_>>,
) -> Result<Vec<serde_json::Value>, PreviewError> {
    let Some(Value::RecordList(pairs)) = snapshot.field("impacts") else {
        return Ok(Vec::new());
    };
    if pairs.model().len() > 16384 {
        return Err(failure("Too many contact pairs to inspect"));
    }
    let mut result = Vec::with_capacity(pairs.model().len());
    let mut seen = std::collections::BTreeSet::new();
    let mut budget = 65536;
    for i in 0..pairs.model().len() {
        let pair = pairs
            .model()
            .row(i)
            .ok_or_else(|| failure("Missing contact pair"))?;
        let endpoint = |key, generation| {
            let (Some(Value::Int(index)), Some(Value::Int(ticket))) =
                (pair.field(key), pair.field(generation))
            else {
                return Err(failure("Invalid body contact endpoint"));
            };
            let Some(row) = usize::try_from(*index).ok().and_then(|at| items.get(at)) else {
                return Err(failure("Invalid contact index"));
            };
            if *ticket <= 0
                || row["motion"].is_null()
                || row["ticket"].as_str().and_then(|v| v.parse::<i64>().ok()) != Some(*ticket)
            {
                return Err(failure("Expired contact endpoint"));
            }
            Ok(*index)
        };
        let body = endpoint("body", "ticket")?;
        let other = endpoint("other", "other-ticket")?;
        let (Some(Value::Bool(touching)), Some(Value::RecordList(samples))) =
            (pair.field("touching"), pair.field("points"))
        else {
            return Err(failure("Invalid body contact"));
        };
        if body == other
            || !seen.insert((body.min(other), body.max(other)))
            || samples.model().len() > budget
            || (!touching && samples.model().is_empty())
        {
            return Err(failure("Invalid or duplicate body contact"));
        }
        budget -= samples.model().len();
        let mut points = Vec::with_capacity(samples.model().len());
        let mut total = 0.;
        for j in 0..samples.model().len() {
            let sample = samples
                .model()
                .row(j)
                .ok_or_else(|| failure("Missing contact point"))?;
            let (
                Some(Value::Point3D(p)),
                Some(Value::Point2D(center)),
                Some(Value::Vector3D(n)),
                Some(Value::Vector2D(map)),
                Some(Value::Vector3D(impulse)),
                Some(Value::Float(strength)),
            ) = (
                sample.field("position"),
                sample.field("center"),
                sample.field("normal"),
                sample.field("map-normal"),
                sample.field("impulse"),
                sample.field("strength"),
            )
            else {
                return Err(failure("Invalid contact point"));
            };
            total += *strength;
            if *strength <= 0.
                || ![
                    p.x, p.y, p.z, center.x.0, center.y.0, n.x, n.y, n.z, map.x.0, map.y.0,
                    impulse.x, impulse.y, impulse.z, total,
                ]
                .into_iter()
                .all(f64::is_finite)
            {
                return Err(failure("Invalid contact geometry"));
            }
            points.push(serde_json::json!({"position":[p.x,p.y,p.z],"normal":[n.x,n.y,n.z],
                "mapNormal":[map.x.0,map.y.0],"impulse":[impulse.x,impulse.y,impulse.z],"strength":strength,
                "handles":projection.map(|views|views.project(*center,*p))}));
        }
        result.push(serde_json::json!({"body":body,"other":other,"touching":touching,"points":points,"strength":total}));
    }
    Ok(result)
}

fn world_contacts(
    report: &mut serde_json::Value,
    snapshot: &xrack_runtime::RecordValue,
    projection: Option<&scene_edit::WorldProjection<'_>>,
    count: usize,
) -> Result<(), PreviewError> {
    let Some(Value::RecordList(volumes)) = snapshot.field("boxes") else {
        return Ok(());
    };
    let mut boxes = Vec::new();
    let mut roles = BTreeMap::new();
    // The inspector bounds the wireframe data independently of the
    // part limit. A compound can have many shapes but only one role.
    let mut pieces = BTreeMap::new();
    if volumes.model().len() > 16384 {
        return Err(failure("Too many world volumes"));
    }
    for i in 0..volumes.model().len() {
        let v = volumes
            .model()
            .row(i)
            .ok_or_else(|| failure("Missing world volume"))?;
        let (
            Some(Value::Int(index)),
            Some(Value::Bool(sensor)),
            Some(Value::Int(layer)),
            Some(Value::Int(mask)),
            Some(Value::Point2D(center)),
            Some(Value::Vector2D(map_size)),
            Some(Value::Float(angle)),
            Some(Value::Point3D(position)),
            Some(Value::Vector3D(size)),
            Some(Value::Quaternion3D(q)),
        ) = (
            v.field("index"),
            v.field("sensor"),
            v.field("layer"),
            v.field("mask"),
            v.field("center"),
            v.field("map-size"),
            v.field("angle"),
            v.field("position"),
            v.field("size"),
            v.field("orientation"),
        )
        else {
            return Err(failure("Invalid world volume"));
        };
        let (Some(Value::Int(piece)), Some(Value::String(kind))) =
            (v.field("piece"), v.field("kind"))
        else {
            return Err(failure("Missing collider shape"));
        };
        let expected = pieces.entry(*index).or_insert(0_i64);
        if !(0..count as i64).contains(index)
            || !matches!(kind.as_str(), "Box" | "Sphere" | "Capsule")
            || *piece != *expected
            || roles
                .insert(*index, *sensor)
                .is_some_and(|role| role != *sensor)
        {
            return Err(failure("Invalid volume owner"));
        }
        *expected += 1;
        boxes.push(serde_json::json!({
            "index":index, "piece":piece, "kind":kind, "sensor":sensor, "layer":layer, "mask":mask,
            "mapSize":[map_size.x.0,map_size.y.0], "angle":angle,
            "size":[size.x,size.y,size.z], "orientation":q.components(),
            "handles":projection.map(|views|views.project(*center,*position))
        }));
    }
    let mut contacts = Vec::new();
    if let Some(Value::RecordList(rows)) = snapshot.field("contacts") {
        if rows.model().len() > 65536 {
            return Err(failure("Too many overlapping sensor pairs to inspect"));
        }
        for i in 0..rows.model().len() {
            let r = rows
                .model()
                .row(i)
                .ok_or_else(|| failure("Missing sensor pair"))?;
            let (Some(Value::Int(sensor)), Some(Value::Int(body)), Some(Value::Bool(planar))) =
                (r.field("sensor"), r.field("body"), r.field("planar"))
            else {
                return Err(failure("Invalid sensor pair"));
            };
            if roles.get(sensor) != Some(&true) || roles.get(body) != Some(&false) {
                return Err(failure("Expired sensor pair"));
            }
            contacts.push(serde_json::json!({"sensor":sensor,"body":body,"view":if *planar {"map"} else {"scene"}}));
        }
    }
    report["boxes"] = boxes.into();
    report["contacts"] = contacts.into();
    report["sensing"] = matches!(snapshot.field("sensing"), Some(Value::Bool(true))).into();
    if let Some(views) = projection {
        report["clips"] = views.clips();
    }
    Ok(())
}

fn world_joints(
    snapshot: &xrack_runtime::RecordValue,
    items: &[serde_json::Value],
    projection: Option<&scene_edit::WorldProjection<'_>>,
) -> Result<Vec<serde_json::Value>, PreviewError> {
    let Some(Value::RecordList(links)) = snapshot.field("joints") else {
        return Ok(Vec::new());
    };
    if links.model().len() > 4096 {
        return Err(failure("Too many active joints to inspect"));
    }
    let mut result = Vec::with_capacity(links.model().len());
    let mut names = std::collections::BTreeSet::new();
    for i in 0..links.model().len() {
        let link = links
            .model()
            .row(i)
            .ok_or_else(|| failure("Missing world joint"))?;
        let endpoint = |index, ticket, point, center| {
            let (
                Some(Value::Int(index)),
                Some(Value::Int(ticket)),
                Some(Value::Point3D(p)),
                Some(Value::Point2D(map)),
            ) = (
                link.field(index),
                link.field(ticket),
                link.field(point),
                link.field(center),
            )
            else {
                return Err(failure("Invalid joint endpoint"));
            };
            let Some(row) = usize::try_from(*index).ok().and_then(|at| items.get(at)) else {
                return Err(failure("Invalid joint body"));
            };
            if *ticket <= 0
                || row["motion"].is_null()
                || row["ticket"].as_str().and_then(|v| v.parse::<i64>().ok()) != Some(*ticket)
                || ![p.x, p.y, p.z, map.x.0, map.y.0]
                    .into_iter()
                    .all(f64::is_finite)
            {
                return Err(failure("Invalid or expired joint endpoint"));
            }
            Ok(
                serde_json::json!({"index":index, "ticket":ticket.to_string(), "position":[p.x,p.y,p.z],
                "handles":projection.map(|v|v.project(*map,*p))}),
            )
        };
        let a = endpoint("first", "first-ticket", "a", "map-a")?;
        let b = endpoint("second", "second-ticket", "b", "map-b")?;
        let (
            Some(Value::String(id)),
            Some(Value::String(kind)),
            Some(Value::Bool(motor)),
            Some(Value::Vector3D(axis)),
            Some(Value::Vector2D(map)),
        ) = (
            link.field("id"),
            link.field("kind"),
            link.field("motor"),
            link.field("axis"),
            link.field("map-axis"),
        )
        else {
            return Err(failure("Invalid joint data"));
        };
        if a["index"] == b["index"]
            || id.trim().is_empty()
            || !names.insert(id.clone())
            || !matches!(
                kind.as_str(),
                "Fixed" | "Spherical" | "Prismatic" | "Revolute" | "Distance"
            )
            || ![axis.x, axis.y, axis.z, map.x.0, map.y.0]
                .into_iter()
                .all(f64::is_finite)
        {
            return Err(failure("Invalid joint identity or axis"));
        }
        let mut data = serde_json::json!({"id":id,"kind":kind,"motor":motor,"first":a,"second":b,
            "axis":[axis.x,axis.y,axis.z],"mapAxis":[map.x.0,map.y.0]});
        for key in ["min", "max", "position", "target", "linear", "angular"] {
            match link.field(key) {
                Some(Value::Float(value)) if value.is_finite() => {
                    data[key] = serde_json::json!(value)
                }
                _ => return Err(failure("Invalid joint telemetry")),
            }
        }
        result.push(data);
    }
    Ok(result)
}

pub(super) fn world_snapshot(
    instance: &Instance,
    projection: Option<&scene_edit::WorldProjection<'_>>,
) -> Result<serde_json::Value, PreviewError> {
    let Some(Value::Record(snapshot)) = instance.invoke("xrack-world-snapshot", &[])? else {
        return Err(failure("Expected a world snapshot"));
    };
    let (Some(Value::String(room)), Some(Value::Int(visit)), Some(Value::RecordList(rows))) = (
        snapshot.field("room"),
        snapshot.field("visit"),
        snapshot.field("rows"),
    ) else {
        return Err(failure("Missing world snapshot fields"));
    };
    let count = rows.model().len();
    if count > 2048 {
        return Err(failure("The world inspector supports up to 2048 parts."));
    }
    let mut items = Vec::with_capacity(count);
    for index in 0..count {
        let item = rows
            .model()
            .row(index)
            .ok_or_else(|| failure("Missing world row"))?;
        let mut fields = serde_json::Map::new();
        for name in ["id", "part", "prefab", "kind", "scope", "home"] {
            let Some(Value::String(text)) = item.field(name) else {
                return Err(failure("Invalid world identity"));
            };
            fields.insert(name.into(), serde_json::json!(text));
        }
        for name in ["parent", "slot", "ticket", "value"] {
            let Some(Value::Int(n)) = item.field(name) else {
                return Err(failure("Invalid world generation"));
            };
            fields.insert(
                name.into(),
                if matches!(name, "value" | "ticket") {
                    serde_json::json!(n.to_string())
                } else {
                    serde_json::json!(n)
                },
            );
        }
        let (
            Some(Value::Bool(removed)),
            Some(Value::Point2D(center)),
            Some(Value::Point3D(position)),
        ) = (
            item.field("removed"),
            item.field("center"),
            item.field("position"),
        )
        else {
            return Err(failure("Invalid world pose"));
        };
        fields.insert("removed".into(), serde_json::json!(removed));
        fields.insert("center".into(), serde_json::json!([center.x.0, center.y.0]));
        fields.insert(
            "position".into(),
            serde_json::json!([position.x, position.y, position.z]),
        );
        if fields["parent"] == -1 {
            for key in ["rotation", "scale"] {
                if let Some(Value::Vector3D(v)) = item.field(key) {
                    fields.insert(key.into(), serde_json::json!([v.x, v.y, v.z]));
                }
            }
        }
        if let Some(views) = projection
            && fields["ticket"] != "0"
            && fields["parent"] == -1
        {
            fields.insert("handles".into(), views.project(*center, *position));
        }
        items.push(serde_json::Value::Object(fields));
    }
    world_motions(&mut items, &snapshot)?;
    let impacts = world_impacts(&snapshot, &items, projection)?;
    let joints = world_joints(&snapshot, &items, projection)?;
    let mut report = serde_json::json!({"room":room,"visit":visit.to_string(),"rows":items});
    if let Some(Value::Bool(ready)) = snapshot.field("physics-ready") {
        report["physicsReady"] = serde_json::json!(ready);
    }
    if projection.is_some()
        && let Some(Value::RecordList(spaces)) = snapshot.field("spaces")
    {
        let mut bases = serde_json::Map::new();
        for i in 0..spaces.model().len().min(512) {
            let row = spaces
                .model()
                .row(i)
                .ok_or_else(|| failure("Missing map basis"))?;
            let Some(Value::String(name)) = row.field("name") else {
                return Err(failure("Missing map name"));
            };
            let axis = |key| match row.field(key) {
                Some(Value::Vector2D(v)) => Ok([v.x.0, v.y.0]),
                _ => Err(failure("Invalid map basis")),
            };
            bases.insert(
                name.to_string(),
                serde_json::json!([axis("x")?, axis("y")?, axis("z")?]),
            );
        }
        report["spaces"] = serde_json::Value::Object(bases);
    }
    world_contacts(&mut report, &snapshot, projection, count)?;
    report["joints"] = joints.into();
    if let Some(Value::Bool(enabled)) = snapshot.field("reporting") {
        report["reporting"] = serde_json::json!(enabled);
        report["impacts"] = impacts.into();
    }
    Ok(report)
}
