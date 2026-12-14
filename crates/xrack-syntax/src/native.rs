//! The native function catalog is consumed by the compiler, MLIR verifier,
//! editor and both backends. An optional final layout supplies the nominal
//! return type at an import site, where record names may have been aliased.
mod schema;
use crate::{
    ast::Type,
    builtins::{Function, FunctionKind, GeometryFunction, Parameter},
};

#[macro_export]
macro_rules! native_calls {
    ($emit:ident) => { $emit! {
        StartTransition "start-transition" transition::start(state:SceneTransition,target:String,cover:f64,reveal:f64,timeout:f64) -> SceneTransition @SceneTransition "Start an idle scene transition with a fresh ticket and frozen durations.";
        AdvanceTransition "advance-transition" transition::advance(state:SceneTransition,seconds:f64) -> SceneTransition @SceneTransition "Advance one phase and stop at its signal boundary.";
        SettleTransition "settle-transition" transition::settle(state:SceneTransition,outcome:SceneTransitionResult) -> SceneTransition @SceneTransition "Start revealing at the current opacity.";
        EncodeSpawn "encode-spawn" archive::encode_spawn(key:String,save:GameSpawnSave) -> StringList "Encode logical pool slots and their named motion sections.";
        DecodeSpawn "decode-spawn" archive::decode_spawn(key:String,tokens:StringList) -> GameSpawnSave @GameSpawnSave "Validate the pool key, slot references and motion sections.";
        EncodeChunks "encode-chunks" archive::encode_chunks(world:String,save:ChunkWorldSave) -> StringList "Save the spawn and the ordered chunk checkpoints.";
        DecodeChunks "decode-chunks" archive::decode_chunks(world:String,tokens:StringList) -> ChunkWorldSave @ChunkWorldSave "Validate the world and every chunk before publishing any of them.";
        History "history" history::control_history(input:HistoryInput) -> HistoryOutput @HistoryOutput using GameHistory "Store a bounded undo branch or stage a detached restore until the host accepts it.";
        Ghost "race-ghost" racing::control_ghost(request:GhostInput) -> GhostOutput @GhostOutput using RaceGhost "Record, compare or seek an independent race ghost.";
        EncodeGhost "encode-ghost" racing::encode_ghost(key:String,recording:RaceGhostRecording) -> StringList "Write a bounded race-ghost archive.";
        DecodeGhost "decode-ghost" racing::decode_ghost(key:String,tokens:StringList) -> RaceGhostArchive @RaceGhostArchive "Validate a complete race recording for the selected course.";
        GhostSpatial "ghost-spatial" racing::spatial(pose:RaceGhostPose2D) -> RaceGhostPose3D @RaceGhostPose3D "Lift a planar ghost into the XZ plane.";
        GhostProject "ghost-project" racing::project(pose:RaceGhostPose3D) -> RaceGhostPose2D @RaceGhostPose2D "Project a ghost onto the XZ plane.";
        GhostBlend "ghost-blend" racing::blend(left:RaceGhostFrame,right:RaceGhostFrame,time:f64) -> RaceGhostPose3D @RaceGhostPose3D "Interpolate a race pose without smoothing teleports.";
        ValidGhostPose "valid-ghost-pose" racing::valid_pose(pose:RaceGhostPose3D) -> bool "Check for finite race coordinates.";
        ValidRaceSplit "valid-race-split" racing::valid_split(split:RaceSplit,prior:RaceSplit,finish:f64) -> bool "Validate gate order and lap times.";
        Audit "audit" audit::control_audit(request:AuditInput) -> AuditOutput @AuditOutput using GameReplayAudit "Capture or compare samples at replay boundaries.";
        CompareSample "compare-sample" audit::compare_sample(sample:ReplayAuditSample,actual:CheckpointFields) -> ReplayDifference @ReplayDifference "Return the first mismatch in recording order.";
        ValidFields "valid-fields" audit::valid_fields(values:CheckpointFields,limit:i64) -> bool "Require unique keys, present and finite values and a bounded field count.";
        ValidCheckpointValue "valid-checkpoint-value" replay::valid_value(value:CheckpointValue) -> bool "Check whether a value can be saved.";
        FinalBoundary "final-boundary" replay::final_boundary(tape:GameCommandTape) -> i64 "Count the optional terminal command-only frame.";
        EncodeArchive "encode-archive" audit::encode_archive(archive:GameReplayArchive,limits:ArchiveLimits) -> StringList "Write the versioned save, commands and audit sections.";
        DecodeArchive "decode-archive" audit::decode_archive(tokens:StringList,limits:ArchiveLimits) -> ReplayArchiveDocument @ReplayArchiveDocument "Check section lengths, tape and ordered audit boundaries.";
        Commands "commands" replay::control_commands(request:CommandInput) -> CommandOutput @CommandOutput using GameCommandReplay "Change or sample the command tape owned by this component.";
        Inputs "inputs" replay::control_input(request:InputControl) -> InputOutput @InputOutput using GameReplay "Control this component's run-length encoded input recording.";
        Seed "seed" game::seed(seed:i64,stream:i64) -> i64 "Initialize a deterministic 32-bit stream.";
        RandomNext "random-next" game::random_next(state:i64) -> i64 "Advance the current random stream once.";
        RandomIndex "random-index" game::random_index(state:i64,count:i64) -> i64 "Map a uniform word to an index.";
        ClockScale "clock-scale" game::clock_scale(scale:f64) -> f64 "Quantize a time scale using the fixed clock precision.";
        Lease "lease" game::lease(sequence:i64,tick:i64,reason:String,scale:f64,ticks:i64) -> GameTimeLease @GameTimeLease "Validate a time lease and issue a monotonically increasing ticket.";
        Expire "expire" game::expire(active:TimeLeases,tick:i64) -> TimeExpiry @TimeExpiry "Collect elapsed leases in registration order.";
        SpawnHealth "spawn-health" game::spawn_health(health:i64,shield:i64) -> GameHealthState @GameHealthState "Create a full health state.";
        Damage "damage" game::damage(before:GameHealthState,amount:i64,mode:DamageMode,source:String,protection:f64) -> DamageReport @DamageReport "Resolve shield and health changes atomically.";
        RestoreHealth "restore-health" game::restore_health(state:GameHealthState,health:i64,shield:i64) -> GameHealthState @GameHealthState "Restore health and shield within their limits.";
        AdvanceHealth "advance-health" game::advance_health(state:GameHealthState,seconds:f64) -> GameHealthState @GameHealthState "Advance the protection timer.";
        Schedule "schedule" game::schedule(state:GameScheduleState,capacity:i64,command:GameCommand,delay:i64,interval:i64) -> ScheduleUpdate @ScheduleUpdate "Insert an action ordered by tick and ticket.";
        Cancel "cancel" game::cancel(state:GameScheduleState,ticket:i64) -> ScheduleUpdate @ScheduleUpdate "Remove a pending action by ticket.";
        AdvanceSchedule "advance-schedule" game::advance_schedule(state:GameScheduleState,tick:i64) -> ScheduleUpdate @ScheduleUpdate "Advance one tick and detach all actions due now.";
        CheckSchedule "check-schedule" game::check_schedule(state:GameScheduleState,capacity:i64) -> bool "Validate a complete fixed-step schedule.";
        CopySchedule "copy-schedule" game::copy_schedule(state:GameScheduleState) -> GameScheduleState @GameScheduleState "Return an independent snapshot.";
        Exchange "inventory-exchange" game::exchange(request:InventoryExchange) -> InventoryDraft @InventoryDraft "Validate the catalog, costs, retained tools, rewards and stack limits before committing.";
        ObjectiveReplay "objective-replay" game::objective_replay(input:ObjectiveInput) -> ObjectiveUpdate @ObjectiveUpdate "Validate a dependency graph and replay its ordered event journal.";
        ObjectiveRecord "objective-record" game::objective_record(input:ObjectiveInput,event:ObjectiveEvent) -> ObjectiveUpdate @ObjectiveUpdate "Apply a unique objective event and unlock direct dependents.";
        ValidCommand "valid-command" replay::valid_command(command:GameCommand) -> bool "Validate a named command and its payload.";
        TapeCount "tape-count" replay::tape_count(tape:GameCommandTape,context:String,rate:i64,ticks:i64,capacity:i64) -> i64 "Return the command count or minus one for an invalid recording.";
        EncodeTape "encode-tape" replay::encode_tape(tape:GameCommandTape,limit:i64) -> String "Write the versioned command tape.";
        DecodeTape "decode-tape" replay::decode_tape(text:String,capacity:i64,ticks:i64,limit:i64) -> GameCommandDocument @GameCommandDocument "Decode and validate an entire command tape.";
        ValidFrame "valid-frame" replay::valid_frame(frame:GameInputFrame) -> bool "Validate finite input axes and nonnegative button masks.";
        ReplayLength "replay-length" replay::replay_length(input:ReplayInput) -> i64 "Validate recorded input runs and return their combined length.";
        AcceptCheckpoint "accept-checkpoint" replay::accept_checkpoint(snapshot:CheckpointSnapshot,required:bool) -> bool "Check checkpoint identity, spawn, keys and values.";
        EncodeCheckpoint "encode-checkpoint" replay::encode_checkpoint(snapshot:CheckpointSnapshot) -> StringList "Serialize a typed checkpoint.";
        DecodeCheckpoint "decode-checkpoint" replay::decode_checkpoint(tokens:StringList) -> CheckpointSnapshot @CheckpointSnapshot "Decode a checkpoint or return an empty checkpoint.";
        EncodeFields "encode-fields" replay::encode_fields(input:CheckpointFields) -> StringList "Pack typed fields without a checkpoint header.";
        DecodeFields "decode-fields" replay::decode_fields(tokens:StringList,offset:i64,count:i64) -> CheckpointFields @CheckpointFields "Decode a checked subrange of checkpoint fields.";
        Assign "assign" navigation::assign(input:Assignment) -> IntList "Minimum cost formation assignment, with negative costs denoting blocked slots.";
        Traffic "traffic" navigation::arbitrate(input:TrafficInput) -> TrafficResult @TrafficResult "Resolve priority, crossings and occupancy dependencies in grid order.";
        Turn "turn" navigation::turn(velocity:Vector3D,angle:f64) -> Vector3D "Turn a planar steering velocity in degrees.";
        Separated "separated" navigation::separated(actor:PlanarCrowdActor,velocity:Vector3D,peer:PlanarCrowdActor,other:Vector3D,seconds:f64,margin:f64) -> bool "Test swept clearance over the prediction interval.";
        Area "area" navigation::area(a:Point3D,b:Point3D,c:Point3D) -> f64 "Oriented double area in the XZ plane.";
        OnFace "on-face" navigation::on_face(face:MeshFace3D,point:Point3D) -> Point3D "Closest point on a walkable mesh triangle.";
        Intersects "intersects" navigation::intersects(face:MeshFace3D,obstacle:MeshObstacleBox3D) -> bool "Test a triangle against an obstacle box.";
        Pull "pull" navigation::pull(corridor:MeshCorridor) -> MeshPath @MeshPath "Smooth an ordered portal corridor while following the mesh surface.";
        AdvancePosition "advance-position" animation::advance_position(current:f64,duration:f64,travel:f64,looping:bool) -> f64 "Advance or wrap the sample position.";
        Markers "markers" animation::collect_markers(input:MarkerInput) -> MarkerOutput @MarkerOutput "Collect crossed clip markers in playback order.";
        ProjectBlend "project-blend" animation::project_blend(face:BlendFace,x:f64,y:f64) -> BlendProjection @BlendProjection "Project blend weights to the nearest point of the closed triangle.";
        TwoBone "two-bone" animation::two_bone(anchor:Point3D,target:Point3D,upper:f64,lower:f64,pole:Vector3D) -> TwoBonePose3D @TwoBonePose3D "Solve a two-bone chain with a preferred bend direction.";
        FollowWeight "follow-weight" animation::follow_weight(seconds:f64,half:f64) -> f64 "Exponential camera follow weight.";
        FollowAxis "follow-axis" animation::follow_axis(current:Length,target:Length,margin:Length,weight:f64) -> Length "Follow a target outside its dead zone.";
        FollowLag "follow-lag" animation::follow_lag(position:Point3D,target:Point3D,weight:f64,lag:f64) -> Point3D "Blend a bounded camera lag.";
        Lead "lead" animation::lead(velocity:Length,limit:Length,ahead:f64) -> Length "Clamp camera look-ahead.";
        MoveTo "move-to" graphics::move_to(x:Length,y:Length) -> String "Encode a canvas move.";
        LineTo "line-to" graphics::line_to(x:Length,y:Length) -> String "Encode a canvas line.";
        Quad "quadratic" graphics::quadratic(cx:Length,cy:Length,x:Length,y:Length) -> String "Encode a quadratic curve.";
        Cubic "cubic" graphics::cubic(ax:Length,ay:Length,bx:Length,by:Length,x:Length,y:Length) -> String "Encode a cubic curve.";
        ArcTo "arc-to" graphics::arc_to(rx:Length,ry:Length,angle:f64,large:bool,clockwise:bool,x:Length,y:Length) -> String "Encode an elliptical arc.";
        RectPath "rect-path" graphics::rect_path(x:Length,y:Length,width:Length,height:Length) -> String "Encode a signed rectangle.";
        RoundPath "rounded-path" graphics::rounded_path(x:Length,y:Length,width:Length,height:Length,rx:Length,ry:Length,elliptical:bool) -> String "Build a rounded outline with arc or quadratic corners.";
        EllipsePath "ellipse-path" graphics::ellipse_path(x:Length,y:Length,w:Length,h:Length) -> String "Encode a complete ellipse.";
        Clip "clip" graphics::clip(first:CanvasClip,second:CanvasClip,union:bool) -> CanvasClip @CanvasClip "Combine rectangular clips.";
        TickStep "tick-step" graphics::tick_step(span:f64,count:i64) -> f64 "Choose a numeric chart step.";
        TimeStep "time-step" graphics::time_step(span:f64,count:i64,unit:ChartTimeUnit) -> f64 "Choose a numeric or calendar tick step.";
        FirstTick "first-tick" graphics::first_tick(min:f64,step:f64) -> f64 "Find the first chart tick.";
        TickCount "tick-count" graphics::tick_count(min:f64,max:f64,step:f64,count:i64) -> i64 "Bound the chart tick count.";
        TickValue "tick-value" graphics::tick_value(min:f64,max:f64,step:f64,count:i64,index:i64) -> f64 "Sample a chart tick.";
        Axis "chart-axis" graphics::axis(axis:ChartAxis3D,low:f64,high:f64) -> ChartAxis3D @ChartAxis3D "Resolve a category, explicit or data-driven 3D axis.";
        ChartPath "chart-path" graphics::chart_path(segment:ChartSegment) -> String "Build a line, area or spline chart segment.";
        Snap "snap" graphics::snap(value:f64,step:f64) -> f64 "Snap a finite representable drag displacement.";
        AxisNormal "axis-normal" graphics::axis_normal(direction:Vector3D,axis:Vector3D) -> Vector3D "Construct an axis drag plane normal.";
        AxisDelta "axis-delta" graphics::axis_delta(delta:Vector3D,axis:Vector3D,step:f64,min:f64,max:f64) -> Vector3D "Constrain translation to a snapped axis.";
        PlaneDelta "plane-delta" graphics::plane_delta(delta:Vector3D,u:Vector3D,v:Vector3D,step:f64) -> Vector3D "Snap a displacement in the drag plane.";
        TransformMember "transform-member" graphics::transform_member(member:GizmoGroupMember3D,origin:Point3D,translation:Point3D,rotation:Quaternion3D,factor:f64) -> GizmoGroupMember3D @GizmoGroupMember3D "Map a group member around a common pivot.";
        AcceptPoint "accept-point" graphics::accept_point(point:Point3D,previous:Point3D,valid:bool,total:f64,minimum:f64) -> bool "Validate a measurement before publishing a new segment.";
    }};
}

#[derive(Clone, Copy)]
pub struct Signature {
    pub mutates: bool,
    pub module: &'static str,
    pub function: &'static str,
    pub layouts: &'static [&'static str],
    pub template: Option<usize>,
    pub result: Option<&'static Type>,
    pub declaration: Function,
}

macro_rules! define_types {
    ($($rust:ident => $kind:ident $label:literal),*)=>{
        macro_rules! parameter {
            $(($name:ident, $rust)=>{Parameter::with_type(concat!(stringify!($name),": ",$label), &Type::$kind)};)*
            ($name:ident, $record:ident)=>{Parameter::new(concat!(stringify!($name),": ",stringify!($record)))}
        }
        macro_rules! layout {
            $(($rust)=>{""};)*
            ($record:ident)=>{stringify!($record)}
        }
        macro_rules! result {
            $(($rust)=>{Some(&Type::$kind)};)*
            ($record:ident)=>{Option::<&'static Type>::None}
        }
        macro_rules! label {
            $(($rust)=>{$label};)*
            ($record:ident)=>{stringify!($record)}
        }
    }
}
define_types! { i64=>Int "int", f64=>Float "float", bool=>Bool "bool", String=>String "string",
    Length=>Length "length", Point2D=>Point2D "point2d", Point3D=>Point3D "point3d",
    Vector2D=>Vector2D "vector2d", Vector3D=>Vector3D "vector3d", Quaternion3D=>Quaternion3D "quaternion3d",
    Color=>Color "color", IntList=>IntList "[int]", StringList=>StringList "[string]"
}
macro_rules! operation_name {
    ($name:literal) => {
        concat!("native-", $name)
    };
    ($name:literal,$service:ident) => {
        concat!("native-write-", $name)
    };
}
macro_rules! catalog {
    ($($variant:ident $name:literal $module:ident::$method:ident($($arg:ident:$ty:ident),*) -> $ret:ident $(@$out:ident)? $(using $service:ident)? $doc:literal;)+)=>{
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(usize)]
        pub enum NativeOp { $($variant),+ }
        impl NativeOp {
            pub const ALL:&'static [Self]=&[$(Self::$variant),+];
            pub const fn name(self)->&'static str {
                match self { $(Self::$variant=>operation_name!($name $(,$service)?)),+ }
            }
            pub fn parse(name:&str)->Option<Self>{
                match name { $(operation_name!($name $(,$service)?)=>Some(Self::$variant),)+ _=>None }
            }
            pub const fn signature(self)->&'static Signature {&CATALOG[self as usize]}
        }
        pub const CATALOG:&[Signature]=&[$(
            Signature {
                mutates:!stringify!($($service)?).is_empty(),
                module:stringify!($module), function:stringify!($method),
                layouts:&[$(layout!($ty),)* $(stringify!($out),)?],
                template:if result!($ret).is_some(){None}else{Some([$(stringify!($arg)),*].len())},
                result:result!($ret),
                declaration: Function {
                    namespace:"Native",member:$name,
                    parameters:&[$(parameter!($arg,$ty),)* $(parameter!(layout,$out),)?],
                    result:Some(label!($ret)),documentation:$doc,
                    kind:FunctionKind::Geometry(GeometryFunction::Native(NativeOp::$variant)),
                },
            }
        ),+];
    }
}
native_calls!(catalog);

impl Signature {
    pub fn output(self) -> Type {
        self.result
            .cloned()
            .unwrap_or_else(|| Type::Record(self.declaration.result.unwrap_or_default().into()))
    }
    pub fn direct(&self) -> bool {
        !self.mutates
            && self.result.is_some()
            && self.layouts.iter().all(|v| v.is_empty())
            && !self
                .declaration
                .parameters
                .iter()
                .any(|p| matches!(p.expected, Some(Type::StringList | Type::IntList)))
            && !matches!(self.result, Some(Type::StringList | Type::IntList))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_contract_is_unambiguous() {
        for &op in NativeOp::ALL {
            let sig = op.signature();
            assert_eq!(NativeOp::parse(op.name()), Some(op));
            assert_eq!(sig.layouts.len(), sig.declaration.parameters.len());
            assert_eq!(sig.template.is_some(), sig.result.is_none());
            if let Some(index) = sig.template {
                assert_eq!(sig.layouts.get(index).copied(), sig.declaration.result);
            }
            assert!(
                matches!(crate::builtins::function("Native",sig.declaration.member).map(|f|f.kind),
                Some(FunctionKind::Geometry(GeometryFunction::Native(found))) if found==op)
            );
        }
    }
}
