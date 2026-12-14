//! Game world record layouts shared by type checking and the native runtime.
//! A record import can be renamed. Match fields recursively, never by emitted symbol.

#[macro_export]
macro_rules! world_schema {
    ($record:ident, $variants:ident) => {
        $record!(GameSpawnHandle {
            slot : i64 => "slot",
            ticket : i64 => "ticket",
        });
        $record!(GameSpawnPose {
            center : Point2D => "center",
            position : Point3D => "position",
            orientation : Quaternion3D => "orientation",
        });
        $record!(GameSpawnRequest {
            kind : String => "kind",
            pose : GameSpawnPose => "pose",
            lifetime : i64 => "lifetime",
        });
        $record!(GameSpawnSlot {
            slot : i64 => "slot",
            ticket : i64 => "ticket",
            kind : String => "kind",
            active : bool => "active",
            deadline : i64 => "deadline",
            center : Point2D => "center",
            position : Point3D => "position",
            orientation : Quaternion3D => "orientation",
        });
        $record!(GameSpawnSnapshotRow {
            kind : String => "kind",
            deadline : i64 => "deadline",
            pose : GameSpawnPose => "pose",
        });
        $record!(GameSpawnSnapshot {
            tick : i64 => "tick",
            rows : [GameSpawnSnapshotRow] => "rows",
            free : [i64] => "free",
            queued : [i64] => "queued",
            parents : [i64] => "parents",
        });
        $variants!(SpawnExitReason { Released, Queued, Expired, Cleared });
        $variants!(SpawnSensorSpace { Planar, Spatial });
        $variants!(SpawnSensorShape { Sphere, Box, Capsule });
        $record!(GameSpawnSensorVolume {
            shape : SpawnSensorShape => "shape",
            size : Vector3D => "size",
            orientation : Quaternion3D => "orientation",
            collision_layer : i64 => "collision-layer",
            collision_mask : i64 => "collision-mask",
        });
        $record!(GameSpawnSensorEvent {
            entity : GameSpawnHandle => "entity",
            sensor : i64 => "sensor",
            body : i64 => "body",
            entering : bool => "entering",
            batch : i64 => "batch",
        });
        $variants!(PoolOp { Reserve, Add, Release, Advance, Clear, Queue, Cancel, QueueTree, Flush, Attach, Reparent, Detach,
    MoveWorld, MoveLocal, MoveRoots, Restore, Snapshot, Validate, Parent, Relative, Local, Accepts, Queued, Compose, ValidPose });
        $record!(PoolRequest {
            op : PoolOp => "op",
            handle : GameSpawnHandle => "handle",
            owner : GameSpawnHandle => "owner",
            amount : i64 => "amount",
            pose : GameSpawnPose => "pose",
            base : GameSpawnPose => "base",
            handles : [GameSpawnHandle] => "handles",
            poses : [GameSpawnPose] => "poses",
            requests : [GameSpawnRequest] => "requests",
            snapshot : GameSpawnSnapshot => "snapshot",
        });
        $record!(PoolUpdate {
            ok : bool => "ok",
            count : i64 => "count",
            tick : i64 => "tick",
            capacity : i64 => "capacity",
            available : i64 => "available",
            queued : i64 => "queued",
            links : i64 => "links",
            rows : [GameSpawnSlot] => "rows",
            added : [GameSpawnHandle] => "added",
            removed : [i64] => "removed",
            retired : [GameSpawnSlot] => "retired",
            reason : SpawnExitReason => "reason",
            expired : [GameSpawnHandle] => "expired",
            reset : bool => "reset",
        });
        $record!(PoolRead {
            ok : bool => "ok",
            handle : GameSpawnHandle => "handle",
            pose : GameSpawnPose => "pose",
            snapshot : GameSpawnSnapshot => "snapshot",
        });
        $variants!(SensorOp { Sync, Clear, Deliver });
        $record!(SensorRequest {
            op : SensorOp => "op",
            group : String => "group",
            slots : [GameSpawnSlot] => "slots",
            volumes : [GameSpawnSensorVolume] => "volumes",
            space : SpawnSensorSpace => "space",
            scale : Length => "scale",
        });
        $record!(SensorUpdate {
            ok : bool => "ok",
            owns : bool => "owns",
            events : [GameSpawnSensorEvent] => "events",
        });
        $record!(RigidBodyMotion3D {
            body : i64 => "body",
            position : Point3D => "position",
            orientation : Quaternion3D => "orientation",
            velocity : Vector3D => "velocity",
            angular_velocity : Vector3D => "angular-velocity",
        });
        $variants!(SpawnBodyShape { Sphere, Box, Capsule });
        $record!(GameSpawnBodyProfile {
            shape : SpawnBodyShape => "shape",
            size : Vector3D => "size",
            mass : f64 => "mass",
            friction : f64 => "friction",
            restitution : f64 => "restitution",
            collision_layer : i64 => "collision-layer",
            collision_mask : i64 => "collision-mask",
        });
        $record!(GameSpawnBodyMotion {
            slot : i64 => "slot",
            kind : String => "kind",
            motion : RigidBodyMotion3D => "motion",
        });
        $record!(GameSpawnContactEvent {
            entity : GameSpawnHandle => "entity",
            body : i64 => "body",
            other_body : i64 => "other-body",
            entering : bool => "entering",
            batch : i64 => "batch",
        });
        $variants!(BodyOp { Sync, Rig, Drive, Sample, Clear, Capture, Restore, Deliver });
        $record!(BodyRequest {
            op : BodyOp => "op",
            group : String => "group",
            slots : [GameSpawnSlot] => "slots",
            planar : bool => "planar",
            scale : Length => "scale",
            watch : bool => "watch",
            profiles : [GameSpawnBodyProfile] => "profiles",
            targets : [i64] => "targets",
            motions : [GameSpawnBodyMotion] => "motions",
        });
        $record!(BodyUpdate {
            ok : bool => "ok",
            owns : bool => "owns",
            poses : [GameSpawnSlot] => "poses",
            motions : [GameSpawnBodyMotion] => "motions",
            events : [GameSpawnContactEvent] => "events",
        });
        $record!(GameSpawnMotionSection {
            id : String => "id",
            bodies : [GameSpawnBodyMotion] => "bodies",
        });
        $record!(GameSpawnSave {
            valid : bool => "valid",
            selected_slot : i64 => "selected-slot",
            pool : GameSpawnSnapshot => "pool",
            worlds : [GameSpawnMotionSection] => "worlds",
        });
        $variants!(WorldLifetime { World, Room, Visit });
        $record!(PrefabPart {
            id : String => "id",
            parent : String => "parent",
            kind : String => "kind",
            offset : GameSpawnPose => "offset",
            value : i64 => "value",
        });
        $record!(GamePrefab {
            id : String => "id",
            parts : [PrefabPart] => "parts",
        });
        $record!(WorldPlacement {
            id : String => "id",
            prefab : String => "prefab",
            room : String => "room",
            lifetime : WorldLifetime => "lifetime",
            pose : GameSpawnPose => "pose",
        });
        $record!(WorldTransform {
            id : String => "id",
            rotation : Vector3D => "rotation",
            scale : Vector3D => "scale",
        });
        $record!(WorldEdit {
            index : i64 => "index",
            ticket : i64 => "ticket",
            center : Point2D => "center",
            position : Point3D => "position",
            rotation : Vector3D => "rotation",
            scale : Vector3D => "scale",
        });
        $variants!(WorldShapeKind { Box, Sphere, Capsule });
        $record!(WorldShape {
            kind : WorldShapeKind => "kind",
            map_offset : Vector2D => "map-offset",
            map_size : Vector2D => "map-size",
            offset : Vector3D => "offset",
            size : Vector3D => "size",
        });
        $record!(WorldCollider {
            id : String => "id",
            part : String => "part",
            sensor : bool => "sensor",
            layer : i64 => "layer",
            mask : i64 => "mask",
            shapes : [WorldShape] => "shapes",
        });
        $record!(WorldVolume {
            index : i64 => "index",
            piece : i64 => "piece",
            kind : WorldShapeKind => "kind",
            handle : GameSpawnHandle => "handle",
            sensor : bool => "sensor",
            layer : i64 => "layer",
            mask : i64 => "mask",
            center : Point2D => "center",
            angle : f64 => "angle",
            map_size : Vector2D => "map-size",
            position : Point3D => "position",
            orientation : Quaternion3D => "orientation",
            size : Vector3D => "size",
        });
        $record!(WorldOverlap {
            sensor : GameSpawnHandle => "sensor",
            body : GameSpawnHandle => "body",
        });
        $variants!(WorldBodyMode { Fixed, Planar, Spatial });
        $record!(WorldRigidBody {
            id : String => "id",
            mode : WorldBodyMode => "mode",
            mass : f64 => "mass",
            gravity_scale : f64 => "gravity-scale",
            friction : f64 => "friction",
            restitution : f64 => "restitution",
            lock_rotation : bool => "lock-rotation",
            velocity : Vector3D => "velocity",
            angular_velocity : Vector3D => "angular-velocity",
        });
        $record!(WorldSavedMotion {
            id : String => "id",
            velocity : Vector3D => "velocity",
            angular_velocity : Vector3D => "angular-velocity",
        });
        $record!(WorldMotion {
            id : String => "id",
            handle : GameSpawnHandle => "handle",
            mode : WorldBodyMode => "mode",
            position : Point3D => "position",
            orientation : Quaternion3D => "orientation",
            velocity : Vector3D => "velocity",
            angular_velocity : Vector3D => "angular-velocity",
            sleeping : bool => "sleeping",
            mass : f64 => "mass",
        });
        $record!(WorldContactPoint {
            position : Point3D => "position",
            normal : Vector3D => "normal",
            impulse : Vector3D => "impulse",
            normal_impulse : f64 => "normal-impulse",
        });
        $record!(WorldContact {
            key : String => "key",
            body : GameSpawnHandle => "body",
            other : GameSpawnHandle => "other",
            touching : bool => "touching",
            points : [WorldContactPoint] => "points",
            normal_impulse : f64 => "normal-impulse",
        });
        $variants!(WorldJointKind { Fixed, Spherical, Revolute, Prismatic, Distance });
        $record!(WorldJoint {
            id : String => "id",
            kind : WorldJointKind => "kind",
            first : String => "first",
            second : String => "second",
            first_anchor : Point3D => "first-anchor",
            second_anchor : Point3D => "second-anchor",
            first_rotation : Vector3D => "first-rotation",
            second_rotation : Vector3D => "second-rotation",
            min : f64 => "min",
            max : f64 => "max",
        });
        $record!(WorldJointMotor {
            id : String => "id",
            target : f64 => "target",
            stiffness : f64 => "stiffness",
            damping : f64 => "damping",
            max_force : f64 => "max-force",
        });
        $record!(WorldMotorTarget {
            id : String => "id",
            target : f64 => "target",
        });
        $record!(WorldJointState {
            id : String => "id",
            kind : WorldJointKind => "kind",
            first : GameSpawnHandle => "first",
            second : GameSpawnHandle => "second",
            first_anchor : Point3D => "first-anchor",
            second_anchor : Point3D => "second-anchor",
            axis : Vector3D => "axis",
            position : f64 => "position",
            min : f64 => "min",
            max : f64 => "max",
            linear_impulse : f64 => "linear-impulse",
            angular_impulse : f64 => "angular-impulse",
            motor : bool => "motor",
            target : f64 => "target",
        });
        $record!(WorldEntity {
            id : String => "id",
            part : String => "part",
            kind : String => "kind",
            index : i64 => "index",
            handle : GameSpawnHandle => "handle",
        });
        $record!(WorldItem {
            id : String => "id",
            prefab : String => "prefab",
            part : String => "part",
            kind : String => "kind",
            parent : i64 => "parent",
            lifetime : WorldLifetime => "lifetime",
            room : String => "room",
            removed : bool => "removed",
            pose : GameSpawnPose => "pose",
            value : i64 => "value",
            data : [String] => "data",
            anchor : i64 => "anchor",
            rotation : Vector3D => "rotation",
            scale : Vector3D => "scale",
        });
        $record!(WorldSnapshot {
            world : String => "world",
            room : String => "room",
            items : [WorldItem] => "items",
            spawned : [WorldPlacement] => "spawned",
            motions : [WorldSavedMotion] => "motions",
            targets : [WorldMotorTarget] => "targets",
        });
        $variants!(WorldStatus { Ready, InvalidRoom, InvalidPrefab, InvalidPlacement, InvalidPose, Capacity, InvalidSnapshot, InvalidCollider, InvalidBody, InvalidJoint });
        $record!(WorldConfig {
            world_id : String => "world-id",
            rooms : [String] => "rooms",
            prefabs : [GamePrefab] => "prefabs",
            placements : [WorldPlacement] => "placements",
            transforms : [WorldTransform] => "transforms",
            capacity : i64 => "capacity",
            colliders : [WorldCollider] => "colliders",
            rigid_bodies : [WorldRigidBody] => "rigid-bodies",
            joints : [WorldJoint] => "joints",
            motors : [WorldJointMotor] => "motors",
            gravity : Vector3D => "gravity",
            contact_prediction : f64 => "contact-prediction",
            report_contacts : bool => "report-contacts",
        });
        $variants!(WorldOp { Start, Enter, Instantiate, Respawn, Remove, Carry, Park, SetData, SetValue, Move, Transform, Edit, Reparent, Restore, Drive, Impulse, Advance, Finish, Relative, CanReparent });
        $record!(WorldRequest {
            op : WorldOp => "op",
            name : String => "name",
            placement : WorldPlacement => "placement",
            saved : WorldSnapshot => "saved",
            edits : [WorldEdit] => "edits",
            handle : GameSpawnHandle => "handle",
            owner : GameSpawnHandle => "owner",
            keep : bool => "keep",
            data : [String] => "data",
            value : i64 => "value",
            pose : GameSpawnPose => "pose",
            vector : Vector3D => "vector",
            scale : Vector3D => "scale",
            target : f64 => "target",
        });
        $record!(WorldEvents {
            exited : [WorldEntity] => "exited",
            entered : [WorldEntity] => "entered",
            changed : bool => "changed",
            lost_map : [WorldOverlap] => "lost-map",
            lost_scene : [WorldOverlap] => "lost-scene",
            new_map : [WorldOverlap] => "new-map",
            new_scene : [WorldOverlap] => "new-scene",
            ended : [WorldContact] => "ended",
            started : [WorldContact] => "started",
            solved : [WorldContact] => "solved",
        });
        $record!(WorldFrame {
            snapshot : WorldSnapshot => "snapshot",
            defaults : [WorldItem] => "defaults",
            entities : [WorldEntity] => "entities",
            slots : [GameSpawnSlot] => "slots",
            handles : [GameSpawnHandle] => "handles",
            raw : [GameSpawnPose] => "raw",
            volumes : [WorldVolume] => "volumes",
            map_overlaps : [WorldOverlap] => "map-overlaps",
            scene_overlaps : [WorldOverlap] => "scene-overlaps",
            contacts : [WorldContact] => "contacts",
            motions : [WorldMotion] => "motions",
            joint_states : [WorldJointState] => "joint-states",
            events : WorldEvents => "events",
            visit : i64 => "visit",
            revision : i64 => "revision",
            ticket : i64 => "ticket",
            status : WorldStatus => "status",
            ok : bool => "ok",
            result : GameSpawnHandle => "result",
            relative : GameSpawnPose => "relative",
            pending : [WorldEdit] => "pending",
        });
        $record!(InventoryStack {
            id : String => "id",
            count : i64 => "count",
        });
        $record!(ObjectiveEvent {
            id : String => "id",
            key : String => "key",
            amount : i64 => "amount",
        });
        $record!(InventorySavePayload {
            valid : bool => "valid",
            stacks : [InventoryStack] => "stacks",
        });
        $record!(ObjectiveSavePayload {
            valid : bool => "valid",
            events : [ObjectiveEvent] => "events",
        });
        $record!(GameSaveSection {
            id : String => "id",
            tokens : [String] => "tokens",
        });
        $record!(GameSaveBundle {
            valid : bool => "valid",
            sections : [GameSaveSection] => "sections",
        });
    };
}

use crate::ast::{RecordDef, Type};
use std::collections::{BTreeMap, BTreeSet};

pub fn check_layout(ty: &Type, expected: &str, schemas: &BTreeMap<&str, &RecordDef>) -> bool {
    fn check(
        ty: &Type,
        expected: &str,
        schemas: &BTreeMap<&str, &RecordDef>,
        visited: &mut BTreeSet<(String, String)>,
    ) -> bool {
        let inner = match (
            ty,
            expected.strip_prefix('[').and_then(|v| v.strip_suffix(']')),
        ) {
            (Type::StringList, Some("String")) | (Type::IntList, Some("i64")) => return true,
            (Type::RecordList(actual), Some(item)) => {
                return check(&Type::Record(actual.clone()), item, schemas, visited);
            }
            (Type::Record(actual), None) => actual,
            _ => {
                return match expected {
                    "i64" => *ty == Type::Int,
                    "f64" => *ty == Type::Float,
                    "bool" => *ty == Type::Bool,
                    other => ty.variant_name() == other,
                };
            }
        };
        let Some(schema) = schemas.get(inner.as_ref()) else {
            return false;
        };
        if !visited.insert((inner.to_string(), expected.to_owned())) {
            return true;
        }
        macro_rules! record {
            ($name:ident { $($field:ident : $kind:tt => $key:literal,)* })=>{
                if expected==stringify!($name){
                    return schema.variants.is_empty() && schema.fields.len()==[$($key),*].len()
                    $(&&schema.fields.iter().find(|f|f.name==$key).is_some_and(|f|check(&f.ty,stringify!($kind),schemas,visited)))*;
                }
            };
        }
        macro_rules! variants {
            ($name:ident { $($variant:ident),* })=>{
                if expected==stringify!($name){
                    return schema.variants.iter().all(|v|v.shape==crate::ast::EnumShape::Unit && v.fields.is_empty()) &&
                        schema.variants.iter().map(|v|v.name.as_str()).eq([$(stringify!($variant)),*]);
                }
            };
        }
        macro_rules! payload {
            ($name:ident { $($variant:ident $(($($slot:ident:$ty:ident),+))?),+ })=>{
                if expected==stringify!($name){
                    let mut variants=schema.variants.iter();
                    $(
                        let Some(v)=variants.next() else{return false};
                        let types:&[&str]=&[$($(stringify!($ty)),+)?];
                        let shape=if types.is_empty(){crate::ast::EnumShape::Unit}else{crate::ast::EnumShape::Tuple};
                        if v.name!=stringify!($variant)||v.shape!=shape||v.fields.len()!=types.len()
                            || !v.fields.iter().zip(types).all(|(f,t)|check(&f.ty,t,schemas,visited)){
                            return false;
                        }
                    )+
                    return variants.next().is_none();
                }
            };
        }
        world_schema!(record, variants);
        crate::native_schema!(record, variants, payload);
        false
    }
    if expected == "SavePayload" {
        return [
            "GameSaveBundle",
            "InventorySavePayload",
            "ObjectiveSavePayload",
        ]
        .into_iter()
        .any(|name| check(ty, name, schemas, &mut BTreeSet::new()));
    }
    check(ty, expected, schemas, &mut BTreeSet::new())
}
