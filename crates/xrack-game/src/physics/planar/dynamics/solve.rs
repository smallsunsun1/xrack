use super::*;

impl Plane {
    pub(in crate::physics) fn counts(&self) -> (usize, usize) {
        (self.bodies.len(), self.joints.len())
    }
    pub(in crate::physics) fn sample(&self, e: Entity) -> Option<ConstraintSample2D> {
        let (_, _, _, id) = *self.joints.get(&e)?;
        let p = self.solver.as_ref()?;
        if !p.joint_active(id) {
            return None;
        }
        Some(ConstraintSample2D {
            position: p.joint_position(id),
            anchors: [0, 1].map(|side| {
                let a = p.joint_anchor(id, side);
                [a.x, a.y]
            }),
            linear_impulse: p.joint_linear_impulse(id),
            angular_impulse: p.joint_angular_impulse(id),
        })
    }
    pub(in crate::physics) fn step(
        &mut self,
        w: &mut World,
        step: Duration,
        owner: Option<Entity>,
        steps: u8,
    ) -> Result<(), GameError> {
        if self.bodies.is_empty() && w.query::<RigidBody2D>().next().is_none() {
            return Ok(());
        }
        let link = plans(w, false)?;
        let physics = self.solver.get_or_insert_with(|| {
            PhysicsWorld3D::new(Vector3D::new(0., 1., 0.), step.as_secs_f64())
        });
        self.bodies.retain(|&entity, b| {
            if crate::physics::spaces::owner(w, entity) == owner
                && w.has::<RigidBody2D>(entity)
                && w.get::<Collider2D>(entity).is_some_and(|c| c.enabled)
            {
                return true;
            }
            physics.remove(b.handle);
            false
        });
        if steps == 0 {
            return Ok(());
        }
        let mut moves = Vec::new();
        let mut resets = Vec::new();
        let mut impulses = Vec::new();
        for (e, rigid) in w.ordered::<RigidBody2D>() {
            if crate::physics::spaces::owner(w, e) != owner {
                continue;
            }
            let mut rigid = *rigid;
            let Some(c) = w.get::<Collider2D>(e).filter(|c| c.enabled) else {
                continue;
            };
            let pose = w
                .get::<GlobalTransform>(e)
                .ok_or_else(|| error("planar bodies need a transform"))?
                .current;
            let (_, scale) = decompose(pose)
                .ok_or_else(|| error("planar bodies cannot use a singular or sheared transform"))?;
            if rigid.kind == BodyKind2D::Dynamic
                && (pose.basis_y().y < 0.999999
                    || [scale.x, scale.y, scale.z]
                        .iter()
                        .any(|v| (v - 1.).abs() > 1e-6))
            {
                return Err(error("dynamic planar bodies need unit scale and yaw only"));
            }
            let impulse = [
                std::mem::take(&mut rigid.impulse_x),
                std::mem::take(&mut rigid.impulse_z),
            ];
            let spec = Descriptor {
                rigid,
                shape: c.footprint,
                layers: CollisionLayers::of(w, e),
            };
            let velocity = w.get::<Velocity>(e).copied().unwrap_or_default();
            let old = self.bodies.get(&e);
            let replace = old.is_none_or(|b| {
                b.spec != spec || rigid.kind == BodyKind2D::Fixed && b.pose != pose
            });
            let id = if replace {
                spec.create(physics, pose)?
            } else {
                self.bodies[&e].handle
            };
            let position = point(pose.origin());
            if impulse != [0.; 2] {
                impulses.push((e, id, impulse));
            }
            let orientation = Quaternion3D::from_euler(Vector3D::new(0., 0., angle(pose)));
            match rigid.kind {
                BodyKind2D::Dynamic
                    if replace || old.is_some_and(|p| p.pose != pose || p.velocity != velocity) =>
                {
                    resets.push(PhysicsBodyMotion3D {
                        body: id,
                        position,
                        orientation,
                        velocity: Vector3D::new(velocity.linear.x, velocity.linear.z, 0.),
                        angular_velocity: Vector3D::new(
                            0.,
                            0.,
                            if rigid.lock_rotation {
                                0.
                            } else {
                                -velocity.angular.y
                            },
                        ),
                    });
                }
                BodyKind2D::Kinematic => moves.push(PhysicsBodyDrive3D {
                    body: id,
                    position,
                    orientation,
                    kinematic: true,
                }),
                _ => {}
            }
            if let Some(prior) = self.bodies.insert(
                e,
                ActiveBody {
                    handle: id,
                    spec,
                    pose,
                    velocity,
                },
            ) && prior.handle != id
            {
                physics.remove(prior.handle);
            }
        }
        if !moves.is_empty() && !physics.drive_bodies(&moves)
            || !resets.is_empty() && !physics.restore_motion(&resets)
        {
            return Err(error("invalid planar body motion"));
        }
        self.joints.retain(|id, (desc, a, b, j)| {
            if let Some((other, target)) = link.get(id)
                && desc.target == target.target
                && desc.kind == target.kind
                && desc.anchor_x == target.anchor_x
                && desc.anchor_z == target.anchor_z
                && desc.angle == target.angle
                && self.bodies.get(id).is_some_and(|body| body.handle == *a)
                && self.bodies.get(other).is_some_and(|body| body.handle == *b)
            {
                if (desc.min, desc.max) != (target.min, target.max)
                    && !physics.set_joint_limits(*j, target.min, target.max)
                {
                    physics.remove_joint(*j);
                    return false;
                }
                if (desc.motor_speed, desc.motor_force) != (target.motor_speed, target.motor_force)
                    && !physics.set_joint_motor(*j, target.motor_speed, target.motor_force)
                {
                    physics.remove_joint(*j);
                    return false;
                }
                *desc = *target;
                return true;
            }
            physics.remove_joint(*j);
            false
        });
        for (e, (other, j)) in link {
            if self.joints.contains_key(&e) {
                continue;
            }
            let (Some(a), Some(b)) = (self.bodies.get(&e), self.bodies.get(&other)) else {
                continue;
            };
            let (a, b) = (a.handle, b.handle);
            let p = physics.position(b);
            let anchor = Point3D::new(p.x + j.anchor_x, p.y + j.anchor_z, 0.);
            let h = match j.kind {
                JointKind2D::Fixed => physics.add_fixed_joint(a, b, anchor),
                JointKind2D::Hinge => physics.add_revolute_joint(
                    a,
                    b,
                    anchor,
                    Vector3D::new(0., 0., 1.),
                    j.min,
                    j.max,
                ),
                JointKind2D::Slider => {
                    let (sin, cos) = j.angle.to_radians().sin_cos();
                    physics.add_prismatic_joint(
                        a,
                        b,
                        anchor,
                        Vector3D::new(cos, sin, 0.),
                        j.min,
                        j.max,
                    )
                }
                JointKind2D::Distance => {
                    physics.add_distance_joint(a, b, physics.position(a), p, j.min, j.max)
                }
            };
            if h == 0 {
                return Err(error("invalid planar joint"));
            }
            if j.motor_force > 0. && !physics.set_joint_motor(h, j.motor_speed, j.motor_force) {
                physics.remove_joint(h);
                return Err(error("invalid planar joint motor"));
            }
            self.joints.insert(e, (j, a, b, h));
        }
        for (e, id, [x, z]) in impulses {
            if !physics.apply_impulse(id, Vector3D::new(x, z, 0.)) {
                return Err(error("invalid planar impulse"));
            }
            if let Some(r) = w.get_mut::<RigidBody2D>(e) {
                r.impulse_x = 0.;
                r.impulse_z = 0.;
            }
        }
        let owners: BTreeMap<_, _> = self.bodies.iter().map(|(&e, v)| (v.handle, e)).collect();
        for _ in 0..steps {
            if !physics.step() {
                return Err(error("planar simulation failed"));
            }
            let mut contacts = BTreeSet::new();
            for (&e, b) in &mut self.bodies {
                for handle in physics.contact_bodies(b.handle) {
                    if let Some(&other) = owners.get(&handle) {
                        contacts.insert((e.min(other), e.max(other)));
                    }
                }
                if b.spec.rigid.kind != BodyKind2D::Dynamic {
                    continue;
                }
                let mut position = physics.position(b.handle);
                position.z = position.y;
                position.y = b.pose.origin().y;
                let spin = physics.orientation(b.handle);
                let unit = Vector3D::new(1., 1., 1.);
                let x = Transform3D::from_trs(position, spin, unit).basis_x();
                let orientation =
                    Quaternion3D::from_euler(Vector3D::new(0., -x.y.atan2(x.x).to_degrees(), 0.));
                let pose = Transform3D::from_trs(position, orientation, unit);
                let linear = physics.velocity(b.handle);
                let angular = physics.angular_velocity(b.handle);
                let velocity = Velocity {
                    linear: Vector3D::new(linear.x, 0., linear.y),
                    angular: Vector3D::new(0., -angular.z, 0.),
                };
                if pose != b.pose {
                    w.insert(e, LocalTransform(pose))
                        .map_err(|_| error("planar position write failed"))?;
                    b.pose = pose;
                }
                if w.get::<Velocity>(e) != Some(&velocity) {
                    w.insert(e, velocity)
                        .map_err(|_| error("planar velocity write failed"))?;
                }
                b.velocity = velocity;
            }
            for &(a, b) in self.touching.symmetric_difference(&contacts) {
                w.send(Contact {
                    a,
                    b,
                    touching: contacts.contains(&(a, b)),
                });
            }
            self.touching = contacts;
        }
        if self.bodies.is_empty() {
            self.solver = None
        }
        Ok(())
    }
}
