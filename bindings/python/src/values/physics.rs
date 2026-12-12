use super::{Hit3D, Point3D, RecordList, Vector3D};
use pyo3::prelude::*;
use xrack_runtime as rt;

#[pyclass(frozen, eq, unsendable, from_py_object, module = "xrack._native")]
#[derive(Clone, PartialEq)]
pub(super) struct PhysicsWorld3D(pub(super) rt::PhysicsWorld3D);

#[pymethods]
impl PhysicsWorld3D {
    #[new]
    fn new(gravity: Vector3D, timestep: f64) -> Self {
        Self(rt::PhysicsWorld3D::new(gravity.into(), timestep))
    }

    #[pyo3(signature = (bodies, group=None))]
    fn sync_bodies(&self, bodies: PyRef<'_, RecordList>, group: Option<&str>) -> bool {
        self.0.sync_body_records(&bodies.0, group, |_| None)
    }

    #[pyo3(signature = (id, group=None))]
    fn body_by_id(&self, id: &str, group: Option<&str>) -> i64 {
        match group {
            Some(group) => self.0.body_by_id_in_group(id, group),
            None => self.0.body_by_id(id),
        }
    }

    #[pyo3(signature = (bodies, joints, group=None))]
    fn sync_scene(
        &self,
        bodies: PyRef<'_, RecordList>,
        joints: PyRef<'_, RecordList>,
        group: Option<&str>,
    ) -> bool {
        self.0
            .sync_scene_records(&bodies.0, &joints.0, group, |_| None)
    }

    #[pyo3(signature = (id, group=None))]
    fn joint_by_id(&self, id: &str, group: Option<&str>) -> i64 {
        match group {
            Some(group) => self.0.joint_by_id_in_group(id, group),
            None => self.0.joint_by_id(id),
        }
    }

    fn add_body(
        &self,
        center: Point3D,
        rotation: Vector3D,
        shapes: PyRef<'_, RecordList>,
        mass: f64,
        friction: f64,
        restitution: f64,
    ) -> i64 {
        self.0.add_body(
            center.into(),
            rotation.into(),
            rt::PhysicsCollider3D::from_records(&shapes.0),
            mass,
            friction,
            restitution,
        )
    }

    fn add_kinematic_body(
        &self,
        center: Point3D,
        rotation: Vector3D,
        shapes: PyRef<'_, RecordList>,
        friction: f64,
        restitution: f64,
    ) -> i64 {
        self.0.add_kinematic_body(
            center.into(),
            rotation.into(),
            rt::PhysicsCollider3D::from_records(&shapes.0),
            friction,
            restitution,
        )
    }

    fn add_trigger(
        &self,
        center: Point3D,
        rotation: Vector3D,
        shapes: PyRef<'_, RecordList>,
    ) -> i64 {
        self.0.add_trigger(
            center.into(),
            rotation.into(),
            rt::PhysicsCollider3D::from_records(&shapes.0),
        )
    }

    fn add_box(
        &self,
        center: Point3D,
        size: Vector3D,
        mass: f64,
        friction: f64,
        restitution: f64,
    ) -> i64 {
        self.0
            .add_box(center.into(), size.into(), mass, friction, restitution)
    }

    fn add_sphere(
        &self,
        center: Point3D,
        radius: f64,
        mass: f64,
        friction: f64,
        restitution: f64,
    ) -> i64 {
        self.0
            .add_sphere(center.into(), radius, mass, friction, restitution)
    }

    fn add_kinematic_box(
        &self,
        center: Point3D,
        size: Vector3D,
        rotation: Vector3D,
        friction: f64,
        restitution: f64,
    ) -> i64 {
        self.0.add_kinematic_box(
            center.into(),
            size.into(),
            rotation.into(),
            friction,
            restitution,
        )
    }

    fn is_kinematic(&self, body: i64) -> bool {
        self.0.is_kinematic(body)
    }

    fn set_kinematic(&self, body: i64, enabled: bool) -> bool {
        self.0.set_kinematic(body, enabled)
    }

    fn set_kinematic_target_with_pivot(
        &self,
        body: i64,
        position: Point3D,
        rotation: Vector3D,
        pivot: Vector3D,
    ) -> bool {
        self.0
            .set_kinematic_target_with_pivot(body, position.into(), rotation.into(), pivot.into())
    }

    fn set_kinematic_target(&self, body: i64, center: Point3D, rotation: Vector3D) -> bool {
        self.0
            .set_kinematic_target(body, center.into(), rotation.into())
    }

    fn add_box_trigger(&self, center: Point3D, size: Vector3D, rotation: Vector3D) -> i64 {
        self.0
            .add_box_trigger(center.into(), size.into(), rotation.into())
    }

    fn trigger_count(&self, trigger: i64) -> i64 {
        self.0.trigger_count(trigger)
    }

    fn set_kinematic_contact_reports(
        &self,
        static_kinematic: bool,
        kinematic_kinematic: bool,
    ) -> bool {
        self.0
            .set_kinematic_contact_reports(static_kinematic, kinematic_kinematic)
    }

    fn report_static_kinematic_collisions(&self) -> bool {
        self.0.report_static_kinematic_collisions()
    }

    fn report_kinematic_kinematic_collisions(&self) -> bool {
        self.0.report_kinematic_kinematic_collisions()
    }

    fn set_contact_events(&self, body: i64, enabled: bool) -> bool {
        self.0.set_contact_events(body, enabled)
    }

    fn contact_bodies(&self, body: i64) -> Vec<i64> {
        self.0.contact_bodies(body)
    }

    fn contact_entered(&self, body: i64) -> Vec<i64> {
        self.0.contact_entered(body)
    }

    fn contact_events(&self, body: i64) -> Vec<i64> {
        self.0.contact_events(body)
    }

    fn contact_exited(&self, body: i64) -> Vec<i64> {
        self.0.contact_exited(body)
    }

    fn set_contact_reports(&self, body: i64, send: bool, receive: bool) -> bool {
        self.0.set_contact_reports(body, send, receive)
    }

    fn contacts(&self, body: i64) -> Vec<PhysicsContact3D> {
        self.0
            .contacts(body)
            .into_iter()
            .map(PhysicsContact3D)
            .collect()
    }

    fn set_collision_filter(&self, body: i64, group: i64, ignore_groups: i64) -> bool {
        self.0.set_collision_filter(body, group, ignore_groups)
    }

    fn add_fixed_joint(&self, first: i64, second: i64, anchor: Point3D) -> i64 {
        self.0.add_fixed_joint(first, second, anchor.into())
    }

    fn add_spherical_joint(&self, first: i64, second: i64, anchor: Point3D) -> i64 {
        self.0.add_spherical_joint(first, second, anchor.into())
    }

    fn add_revolute_joint(
        &self,
        first: i64,
        second: i64,
        anchor: Point3D,
        axis: Vector3D,
        min: f64,
        max: f64,
    ) -> i64 {
        self.0
            .add_revolute_joint(first, second, anchor.into(), axis.into(), min, max)
    }

    fn add_prismatic_joint(
        &self,
        first: i64,
        second: i64,
        anchor: Point3D,
        axis: Vector3D,
        min: f64,
        max: f64,
    ) -> i64 {
        self.0
            .add_prismatic_joint(first, second, anchor.into(), axis.into(), min, max)
    }

    fn add_distance_joint(
        &self,
        first: i64,
        second: i64,
        first_anchor: Point3D,
        second_anchor: Point3D,
        min: f64,
        max: f64,
    ) -> i64 {
        self.0.add_distance_joint(
            first,
            second,
            first_anchor.into(),
            second_anchor.into(),
            min,
            max,
        )
    }

    fn set_joint_limits(&self, joint: i64, min: f64, max: f64) -> bool {
        self.0.set_joint_limits(joint, min, max)
    }

    fn set_joint_motor(&self, joint: i64, velocity: f64, max_force: f64) -> bool {
        self.0.set_joint_motor(joint, velocity, max_force)
    }

    fn set_joint_position_motor(
        &self,
        joint: i64,
        target: f64,
        stiffness: f64,
        damping: f64,
        max_force: f64,
    ) -> bool {
        self.0
            .set_joint_position_motor(joint, target, stiffness, damping, max_force)
    }

    fn joint_position(&self, joint: i64) -> f64 {
        self.0.joint_position(joint)
    }

    fn set_joint_break_impulse(&self, joint: i64, linear_limit: f64, angular_limit: f64) -> bool {
        self.0
            .set_joint_break_impulse(joint, linear_limit, angular_limit)
    }

    fn joint_linear_impulse(&self, joint: i64) -> f64 {
        self.0.joint_linear_impulse(joint)
    }

    fn joint_angular_impulse(&self, joint: i64) -> f64 {
        self.0.joint_angular_impulse(joint)
    }

    fn joint_broken(&self, joint: i64) -> bool {
        self.0.joint_broken(joint)
    }

    fn broken_joints(&self) -> Vec<i64> {
        self.0.broken_joints()
    }

    fn remove_joint(&self, joint: i64) -> bool {
        self.0.remove_joint(joint)
    }

    fn trigger_overlaps(&self, trigger: i64, body: i64) -> bool {
        self.0.trigger_overlaps(trigger, body)
    }

    fn trigger_entered(&self, trigger: i64) -> Vec<i64> {
        self.0.trigger_entered(trigger)
    }

    fn trigger_exited(&self, trigger: i64) -> Vec<i64> {
        self.0.trigger_exited(trigger)
    }

    fn step(&self) -> bool {
        self.0.step()
    }

    fn advance(&self, elapsed: f64, max_steps: i64) -> i64 {
        self.0.advance(elapsed, max_steps)
    }

    fn advance_realtime(&self, max_steps: i64) -> i64 {
        self.0.advance_realtime(max_steps)
    }

    fn set_running(&self, running: bool) -> bool {
        self.0.set_running(running)
    }

    fn set_time_scale(&self, scale: f64) -> bool {
        self.0.set_time_scale(scale)
    }

    fn is_running(&self) -> bool {
        self.0.is_running()
    }

    fn time_scale(&self) -> f64 {
        self.0.time_scale()
    }

    fn simulation_time(&self) -> f64 {
        self.0.simulation_time()
    }

    fn step_batch_id(&self) -> i64 {
        self.0.step_batch_id()
    }

    fn dropped_time(&self) -> f64 {
        self.0.dropped_time()
    }

    fn interpolation_alpha(&self) -> f64 {
        self.0.interpolation_alpha()
    }

    fn set_pose_interpolation(&self, body: i64, enabled: bool) -> bool {
        self.0.set_pose_interpolation(body, enabled)
    }

    fn interpolated_position(&self, body: i64) -> Point3D {
        self.0.interpolated_position(body).into()
    }

    fn interpolated_rotation(&self, body: i64) -> Vector3D {
        self.0.interpolated_rotation(body).into()
    }

    fn clear(&self) -> bool {
        self.0.clear()
    }

    fn position(&self, body: i64) -> Point3D {
        self.0.position(body).into()
    }

    fn rotation(&self, body: i64) -> Vector3D {
        self.0.rotation(body).into()
    }

    fn velocity(&self, body: i64) -> Vector3D {
        self.0.velocity(body).into()
    }

    fn apply_impulse(&self, body: i64, impulse: Vector3D) -> bool {
        self.0.apply_impulse(body, impulse.into())
    }

    fn apply_force(&self, body: i64, force: Vector3D) -> bool {
        self.0.apply_force(body, force.into())
    }

    fn apply_force_at(&self, body: i64, force: Vector3D, point: Point3D) -> bool {
        self.0.apply_force_at(body, force.into(), point.into())
    }

    fn apply_torque(&self, body: i64, torque: Vector3D) -> bool {
        self.0.apply_torque(body, torque.into())
    }

    fn set_continuous_load(&self, body: i64, force: Vector3D, torque: Vector3D) -> bool {
        self.0
            .set_continuous_load(body, force.into(), torque.into())
    }

    fn clear_forces(&self, body: i64) -> bool {
        self.0.clear_forces(body)
    }

    fn apply_impulse_at(&self, body: i64, impulse: Vector3D, point: Point3D) -> bool {
        self.0.apply_impulse_at(body, impulse.into(), point.into())
    }

    fn apply_torque_impulse(&self, body: i64, impulse: Vector3D) -> bool {
        self.0.apply_torque_impulse(body, impulse.into())
    }

    fn set_linear_velocity(&self, body: i64, velocity: Vector3D) -> bool {
        self.0.set_linear_velocity(body, velocity.into())
    }

    fn set_angular_velocity(&self, body: i64, velocity: Vector3D) -> bool {
        self.0.set_angular_velocity(body, velocity.into())
    }

    fn angular_velocity(&self, body: i64) -> Vector3D {
        self.0.angular_velocity(body).into()
    }

    fn reset_body(&self, body: i64, center: Point3D, rotation: Vector3D) -> bool {
        self.0.reset_body(body, center.into(), rotation.into())
    }

    fn set_gravity_scale(&self, body: i64, scale: f64) -> bool {
        self.0.set_gravity_scale(body, scale)
    }

    fn set_mass(&self, body: i64, mass: f64) -> bool {
        self.0.set_mass(body, mass)
    }

    fn set_density(&self, body: i64, density: f64) -> bool {
        self.0.set_density(body, density)
    }

    fn use_default_density(&self, body: i64) -> bool {
        self.0.use_default_density(body)
    }

    fn set_default_density(&self, density: f64) -> bool {
        self.0.set_default_density(density)
    }

    fn default_density(&self) -> f64 {
        self.0.default_density()
    }

    fn set_mass_properties(
        &self,
        body: i64,
        mass: f64,
        local_center: Point3D,
        principal_inertia: Vector3D,
        principal_rotation: Vector3D,
    ) -> bool {
        self.0.set_mass_properties(
            body,
            mass,
            local_center.into(),
            principal_inertia.into(),
            principal_rotation.into(),
        )
    }

    fn set_inertia_matrix(
        &self,
        body: i64,
        mass: f64,
        local_center: Point3D,
        column_x: Vector3D,
        column_y: Vector3D,
        column_z: Vector3D,
    ) -> bool {
        self.0.set_inertia_matrix(
            body,
            mass,
            local_center.into(),
            column_x.into(),
            column_y.into(),
            column_z.into(),
        )
    }

    fn mass(&self, body: i64) -> f64 {
        self.0.mass(body)
    }

    fn center_of_mass(&self, body: i64) -> Point3D {
        self.0.center_of_mass(body).into()
    }

    fn local_center_of_mass(&self, body: i64) -> Point3D {
        self.0.local_center_of_mass(body).into()
    }

    fn principal_inertia(&self, body: i64) -> Vector3D {
        self.0.principal_inertia(body).into()
    }

    fn inertia_column(&self, body: i64, column: i64) -> Vector3D {
        self.0.inertia_column(body, column).into()
    }

    fn set_material(
        &self,
        body: i64,
        static_friction: f64,
        dynamic_friction: f64,
        restitution: f64,
    ) -> bool {
        self.0
            .set_material(body, static_friction, dynamic_friction, restitution)
    }

    fn static_friction(&self, body: i64) -> f64 {
        self.0.static_friction(body)
    }

    fn dynamic_friction(&self, body: i64) -> f64 {
        self.0.dynamic_friction(body)
    }

    fn restitution(&self, body: i64) -> f64 {
        self.0.restitution(body)
    }

    fn set_damping(&self, body: i64, linear: f64, angular: f64) -> bool {
        self.0.set_damping(body, linear, angular)
    }

    fn set_ccd_substeps(&self, maximum: i64) -> bool {
        self.0.set_ccd_substeps(maximum)
    }

    fn ccd_substeps(&self) -> i64 {
        self.0.ccd_substeps()
    }

    fn set_body_ccd(&self, body: i64, enabled: bool) -> bool {
        self.0.set_body_ccd(body, enabled)
    }

    fn body_ccd(&self, body: i64) -> bool {
        self.0.body_ccd(body)
    }

    fn set_soft_ccd(&self, body: i64, distance: f64) -> bool {
        self.0.set_soft_ccd(body, distance)
    }

    fn soft_ccd(&self, body: i64) -> f64 {
        self.0.soft_ccd(body)
    }

    fn set_length_unit(&self, length: f64) -> bool {
        self.0.set_length_unit(length)
    }

    fn length_unit(&self) -> f64 {
        self.0.length_unit()
    }

    fn set_gravity(&self, gravity: Vector3D) -> bool {
        self.0.set_gravity(gravity.into())
    }

    fn gravity(&self) -> Vector3D {
        self.0.gravity().into()
    }

    fn use_character_world_gravity(&self, body: i64) -> bool {
        self.0.use_character_world_gravity(body)
    }

    fn character_gravity(&self, body: i64) -> Vector3D {
        self.0.character_gravity(body).into()
    }

    fn set_axis_locks(&self, body: i64, linear: i64, angular: i64) -> bool {
        self.0.set_axis_locks(body, linear, angular)
    }

    fn is_sleeping(&self, body: i64) -> bool {
        self.0.is_sleeping(body)
    }

    fn add_character(&self, center: Point3D, radius: f64, segment_height: f64) -> i64 {
        self.0.add_character(center.into(), radius, segment_height)
    }

    fn set_character_movement(&self, body: i64, velocity: Vector3D) -> bool {
        self.0.set_character_movement(body, velocity.into())
    }

    fn set_character_gravity(&self, body: i64, gravity: Vector3D) -> bool {
        self.0.set_character_gravity(body, gravity.into())
    }

    fn set_character_mid_air_control(&self, body: i64, enabled: bool) -> bool {
        self.0.set_character_mid_air_control(body, enabled)
    }

    fn set_character_options(
        &self,
        body: i64,
        step_height: f64,
        snap_distance: f64,
        max_slope: f64,
        push_mass: f64,
    ) -> bool {
        self.0
            .set_character_options(body, step_height, snap_distance, max_slope, push_mass)
    }

    fn jump_character(&self, body: i64, speed: f64) -> bool {
        self.0.jump_character(body, speed)
    }

    fn teleport_character(&self, body: i64, center: Point3D) -> bool {
        self.0.teleport_character(body, center.into())
    }

    fn character_grounded(&self, body: i64) -> bool {
        self.0.character_grounded(body)
    }

    fn character_hit_wall(&self, body: i64) -> bool {
        self.0.character_hit_wall(body)
    }

    fn character_hit_ceiling(&self, body: i64) -> bool {
        self.0.character_hit_ceiling(body)
    }

    fn character_collisions(&self, body: i64) -> i64 {
        self.0.character_collisions(body)
    }

    fn character_support(&self, body: i64) -> i64 {
        self.0.character_support(body)
    }

    fn character_carried_motion(&self, body: i64) -> Vector3D {
        self.0.character_carried_motion(body).into()
    }

    fn set_character_hit_reports(&self, body: i64, enabled: bool) -> bool {
        self.0.set_character_hit_reports(body, enabled)
    }

    fn character_hits(&self, body: i64) -> Vec<PhysicsContact3D> {
        self.0
            .character_hits(body)
            .into_iter()
            .map(PhysicsContact3D)
            .collect()
    }

    #[pyo3(signature = (origin, direction, max_distance, group_mask=4294967295, ignore_body=0, include_sensors=false))]
    fn ray_cast(
        &self,
        origin: &Point3D,
        direction: &Vector3D,
        max_distance: f64,
        group_mask: i64,
        ignore_body: i64,
        include_sensors: bool,
    ) -> PhysicsHit3D {
        PhysicsHit3D(self.0.ray_cast(
            origin.0,
            direction.0,
            max_distance,
            group_mask,
            ignore_body,
            include_sensors,
        ))
    }

    #[pyo3(signature = (origin, direction, max_distance, group_mask=4294967295, ignore_body=0, include_sensors=false))]
    fn ray_cast_all(
        &self,
        origin: &Point3D,
        direction: &Vector3D,
        max_distance: f64,
        group_mask: i64,
        ignore_body: i64,
        include_sensors: bool,
    ) -> Vec<PhysicsHit3D> {
        self.0
            .ray_cast_all(
                origin.0,
                direction.0,
                max_distance,
                group_mask,
                ignore_body,
                include_sensors,
            )
            .into_iter()
            .map(PhysicsHit3D)
            .collect()
    }

    #[pyo3(signature = (center, rotation, shapes, direction, max_distance, group_mask=4294967295, ignore_body=0, include_sensors=false))]
    fn shape_cast(
        &self,
        center: Point3D,
        rotation: Vector3D,
        shapes: PyRef<'_, RecordList>,
        direction: Vector3D,
        max_distance: f64,
        group_mask: i64,
        ignore_body: i64,
        include_sensors: bool,
    ) -> PhysicsHit3D {
        PhysicsHit3D(self.0.shape_cast(
            center.into(),
            rotation.into(),
            rt::PhysicsCollider3D::from_records(&shapes.0),
            direction.into(),
            max_distance,
            rt::PhysicsQueryFilter3D::new(group_mask, ignore_body, include_sensors),
        ))
    }

    #[pyo3(signature = (center, rotation, shapes, direction, max_distance, group_mask=4294967295, ignore_body=0, include_sensors=false))]
    fn shape_cast_all(
        &self,
        center: Point3D,
        rotation: Vector3D,
        shapes: PyRef<'_, RecordList>,
        direction: Vector3D,
        max_distance: f64,
        group_mask: i64,
        ignore_body: i64,
        include_sensors: bool,
    ) -> Vec<PhysicsHit3D> {
        self.0
            .shape_cast_all(
                center.into(),
                rotation.into(),
                rt::PhysicsCollider3D::from_records(&shapes.0),
                direction.into(),
                max_distance,
                rt::PhysicsQueryFilter3D::new(group_mask, ignore_body, include_sensors),
            )
            .into_iter()
            .map(PhysicsHit3D)
            .collect()
    }

    #[pyo3(signature = (center, rotation, shapes, group_mask=4294967295, ignore_body=0, include_sensors=false))]
    fn shape_overlap(
        &self,
        center: Point3D,
        rotation: Vector3D,
        shapes: PyRef<'_, RecordList>,
        group_mask: i64,
        ignore_body: i64,
        include_sensors: bool,
    ) -> Vec<i64> {
        self.0.shape_overlap(
            center.into(),
            rotation.into(),
            rt::PhysicsCollider3D::from_records(&shapes.0),
            rt::PhysicsQueryFilter3D::new(group_mask, ignore_body, include_sensors),
        )
    }

    fn remove(&self, body: i64) -> bool {
        self.0.remove(body)
    }
}

#[pyclass(frozen, eq, unsendable, from_py_object, module = "xrack._native")]
#[derive(Clone, PartialEq)]
pub(super) struct WalkResult3D(pub(super) rt::WalkResult3D);

owned_value!(PhysicsContact3D, rt::PhysicsContact3D);

#[pymethods]
impl PhysicsContact3D {
    #[new]
    fn new() -> Self {
        Self(rt::PhysicsContact3D::default())
    }

    #[getter]
    fn body(&self) -> i64 {
        self.0.body
    }

    #[getter]
    fn position(&self) -> Point3D {
        self.0.position.into()
    }

    #[getter]
    fn normal(&self) -> Vector3D {
        self.0.normal.into()
    }

    #[getter]
    fn impulse(&self) -> Vector3D {
        self.0.impulse.into()
    }

    #[getter]
    fn normal_impulse(&self) -> f64 {
        self.0.normal_impulse
    }
}

owned_value!(PhysicsHit3D, rt::PhysicsHit3D);

#[pymethods]
impl PhysicsHit3D {
    #[new]
    fn new() -> Self {
        Self(rt::PhysicsHit3D::default())
    }

    #[getter]
    fn body(&self) -> i64 {
        self.0.body
    }

    #[getter]
    fn position(&self) -> Point3D {
        self.0.position.into()
    }

    #[getter]
    fn normal(&self) -> Vector3D {
        self.0.normal.into()
    }

    #[getter]
    fn distance(&self) -> f64 {
        self.0.distance
    }

    #[getter]
    fn sensor(&self) -> bool {
        self.0.sensor
    }
}

#[pymethods]
impl WalkResult3D {
    #[new]
    #[pyo3(signature = (position, crossings, *, grounded = false, hit_wall = false, hit_ceiling = false, contacts = None, support = None))]
    fn new(
        position: Point3D,
        crossings: Vec<Hit3D>,
        grounded: bool,
        hit_wall: bool,
        hit_ceiling: bool,
        contacts: Option<Vec<Hit3D>>,
        support: Option<Hit3D>,
    ) -> Self {
        Self(rt::WalkResult3D {
            support: support.map(Into::into).unwrap_or_default(),
            collision_contacts: contacts
                .filter(|hits| !hits.is_empty())
                .map(|hits| hits.into_iter().map(Into::into).collect::<Vec<_>>().into()),
            grounded,
            hit_wall,
            hit_ceiling,
            position: position.into(),
            crossings: crossings
                .into_iter()
                .map(Into::into)
                .collect::<Vec<_>>()
                .into(),
        })
    }

    #[getter]
    fn position(&self) -> Point3D {
        self.0.position.into()
    }

    #[getter]
    fn crossings(&self) -> Vec<Hit3D> {
        self.0.crossings.snapshot().into_iter().map(Hit3D).collect()
    }

    #[getter]
    fn contacts(&self) -> Vec<Hit3D> {
        self.0
            .collision_contacts
            .as_ref()
            .map_or_else(Vec::new, |contacts| {
                contacts.snapshot().into_iter().map(Hit3D).collect()
            })
    }

    #[getter]
    fn support(&self) -> Hit3D {
        self.0.support.clone().into()
    }

    #[getter]
    fn grounded(&self) -> bool {
        self.0.grounded
    }

    #[getter]
    fn hit_wall(&self) -> bool {
        self.0.hit_wall
    }

    #[getter]
    fn hit_ceiling(&self) -> bool {
        self.0.hit_ceiling
    }
}
