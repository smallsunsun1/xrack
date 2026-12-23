use super::*;

impl Instance {
    pub(super) fn eval_spatial_norm(
        &self,
        axes: &[usize],
        point: &Expr,
        origin: &Option<Expr>,
        args: &[Value],
    ) -> Result<Value> {
        let mut components = self.spatial_coordinates(point, args)?;
        if let Some(origin) = origin {
            let offset = self.spatial_coordinates(origin, args)?;
            for &axis in axes {
                components[axis] -= offset[axis];
            }
        }
        let mut norm = components[axes[0]];
        for &axis in &axes[1..] {
            norm = norm.hypot(components[axis]);
        }
        Ok(Value::Float(norm))
    }

    pub(super) fn eval_spatial_batch(
        &self,
        rows: &Expr,
        field: &str,
        empty: bool,
        inputs: &[Expr],
        args: &[Value],
    ) -> Result<Value> {
        let Value::RecordList(rows) = self.evaluate(rows, args)? else {
            return Err(evaluation("expected agent records"));
        };
        let centers = rows
            .into_snapshot()
            .1
            .into_iter()
            .map(|row| match row.field(field) {
                Some(Value::Point3D(point)) => Ok(*point),
                _ => Err(evaluation("invalid agent point field")),
            })
            .collect::<Result<Vec<_>>>()?;
        if centers.is_empty() {
            return Ok(Value::Int(0));
        }
        let inputs = self.arguments(inputs, args)?;
        let [
            Value::PhysicsWorld3D(world),
            Value::Vector3D(axis),
            probe,
            Value::Int(mask),
            Value::Int(ignore),
            Value::Bool(sensors),
        ] = inputs.as_slice()
        else {
            return Err(evaluation("invalid agent query inputs"));
        };
        let filter = xrack_runtime::PhysicsQueryFilter3D::new(*mask, *ignore, *sensors);
        Ok(Value::Int(match probe {
            Value::Float(distance) => {
                world.agent_ray_count(&centers, *axis, *distance, filter, empty)
            }
            Value::RecordList(rows) => {
                let collider =
                    xrack_runtime::PhysicsCollider3D::from_records_with_meshes(rows, |key| {
                        self.program().scene_assets.meshes.get(key).cloned()
                    });
                world.agent_overlap_count(&centers, *axis, collider, filter, empty)
            }
            _ => return Err(evaluation("invalid agent query probe")),
        }))
    }

    pub(super) fn eval_physics_hit_or(
        &self,
        hit: &Expr,
        fallback: &Expr,
        args: &[Value],
    ) -> Result<Value> {
        let Value::PhysicsHit3D(hit) = self.evaluate(hit, args)? else {
            return Err(evaluation("expected a physics hit"));
        };
        if hit.body == 0 {
            self.evaluate(fallback, args)
        } else {
            Ok(Value::PhysicsHit3D(hit))
        }
    }

    pub(super) fn eval_scene_measure_path(
        &self,
        scene: &Expr,
        points: &Expr,
        args: &[Value],
    ) -> Result<Value> {
        use xrack_runtime::scene3d::{MeasurePoint3D, measure_path};
        let (Value::SceneObjects(scene), Value::RecordList(rows)) =
            (self.evaluate(scene, args)?, self.evaluate(points, args)?)
        else {
            return Err(evaluation("invalid scene measurement path"));
        };
        let measured = measure_path(
            &scene,
            rows.model(),
            |row| match (
                row.field("follow"),
                row.field("position"),
                row.field("anchor"),
            ) {
                (Some(Value::Bool(true)), _, Some(Value::SurfaceAnchor3D(anchor))) => {
                    MeasurePoint3D::Surface(anchor.clone())
                }
                (Some(Value::Bool(false)), Some(Value::Point3D(point)), _) => {
                    MeasurePoint3D::Fixed(*point)
                }
                _ => MeasurePoint3D::Surface(Default::default()),
            },
            |row, measured| {
                row.with_overrides(vec![
                    ("position", Value::Point3D(measured.position)),
                    ("valid", Value::Bool(measured.valid)),
                    ("segment", Value::Float(measured.segment)),
                    ("distance", Value::Float(measured.distance)),
                ])
            },
        );
        Ok(Value::RecordList(xrack_runtime::RecordList::from_model(
            rows.name(),
            measured,
        )))
    }
}
