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
        Maze "generate-maze" maze::generate(options:MazeOptions) -> MazeResult @MazeResult "Generate a reproducible tile maze, dead ends and route.";
        BakeMesh "bake-mesh" mesh::bake(input:MeshBake) -> MeshStatus @MeshStatus using NavigationMesh "Validate and atomically install a compiled navigation mesh on this component.";
        MeshObstacles "refresh-mesh" mesh::refresh(input:MeshObstacles) -> MeshStatus @MeshStatus using NavigationMesh "Update obstacle coverage without resending mesh geometry.";
        LocateMesh "locate-mesh" mesh::locate(point:Point3D,tolerance:f64) -> NavigationLocation3D @NavigationLocation3D using NavigationMesh "Project a point onto the nearest open face.";
        GroundMesh "ground-mesh" mesh::ground(point:Point3D,tolerance:f64) -> NavigationGroundLocation3D @NavigationGroundLocation3D using NavigationMesh "Resolve a vertical ground sample and its mesh revision.";
        StepMesh "step-mesh" mesh::step(origin:NavigationGroundLocation3D,displacement:Vector3D) -> bool using NavigationMesh "Validate a horizontal segment on the current mesh.";
        PlanMesh "plan-mesh" mesh::plan(start:Point3D,goal:Point3D,tolerance:f64,avoiding:StringList,partial:bool) -> NavigationPlan3D @NavigationPlan3D using NavigationMesh "Plan a full or partial route using the retained graph and per-query exclusions.";
        BeginPlatform "begin-platform" platform::begin(input:PlatformInput) -> bool using PlatformGraph "Install the stop positions for one platform planning ticket.";
        PlatformPair "platform-pair" platform::next_pair(ticket:i64) -> PlatformCandidate @PlatformCandidate using PlatformGraph "Return the next pair that can reach a physical trial.";
        PlatformLeg "platform-leg" platform::record(ticket:i64,from:i64,to:i64,ticks:i64,travel:f64,portal:bool) -> i64 using PlatformGraph "Store the fastest leg and return its stable slot.";
        PlatformPath "platform-path" platform::path(ticket:i64) -> PlatformPath @PlatformPath using PlatformGraph "Resolve the selected leg slots and prepare optional air traversal.";
        QueueAir "queue-air" platform::queue_air(ticket:i64,from:i64,to:i64) -> bool using PlatformGraph "Defer a possible double jump for the current ticket.";
        PlatformAir "platform-air" platform::next_air(ticket:i64) -> PlatformAirStep @PlatformAirStep using PlatformGraph "Expand one reachable stop or select an airborne trial.";
        JumpLift "jump-lift" platform::jump_lift(speed:Length,gravity:Length,seconds:f64) -> Length "Maximum ascent including the discrete first tick.";
        StateStart "state-start" machine::start(definition:StateDefinition,initial:String) -> StateUpdate @StateUpdate using Machine "Validate and install a hierarchical state graph.";
        StateCandidates "state-candidates" machine::candidates(event:String,tick:i64) -> StateChoices @StateChoices using Machine "List eligible transitions in declaration order for lazy guard evaluation.";
        StateEnter "state-enter" machine::enter(index:i64,tick:i64) -> StateUpdate @StateUpdate using Machine "Enter a validated path and retain shared ancestor ages.";
        StateStop "state-stop" machine::stop(ticket:i64) -> StateUpdate @StateUpdate using Machine "Stop the matching state-machine run.";
        StateRestore "state-restore" machine::restore(input:StateDefinition,state:StateMachineSnapshot,commit:bool) -> StateUpdate @StateUpdate using Machine "Validate or restore a typed path without replaying effects.";
        StateEncode "encode-machine" machine::encode(key:String,state:StateMachineSnapshot) -> StringList "Serialize state-machine ticks and path.";
        StateDecode "decode-machine" machine::decode(key:String,tokens:StringList) -> StateMachineSnapshot @StateMachineSnapshot "Check the version, key and monotonic visit times.";
        LootRoll "loot-roll" economy::roll(input:LootRequest) -> LootUpdate @LootUpdate "Sample a weighted table and commit the new stream state only on success.";
        PrepareCraft "prepare-craft" economy::stage(recipe:CraftRecipe,batches:i64) -> CraftDraft @CraftDraft "Scale ingredients and products with checked counts and reserve unique tools.";
        EncodeLayers "encode-layers" stage::encode(columns:i64,layers:StageLayers) -> String "Serialize layer cells and transforms in row order.";
        CheckLayers "check-layers" stage::check(size:i64,layers:StageLayers) -> TileStageIssue @TileStageIssue "Validate dimensions, cells and layer IDs.";
        LayerPaint "paint-layer" stage::paint(size:i64,brush:TileStageLayerBrush,before:TileStageLayer) -> PaintResult @PaintResult "Validate an edit before replacing the affected layer.";
        RouteInputs "stage-route-inputs" stage::inputs(markers:StageMarkers,opened:StageMarkers) -> TileStageRouteInputs @TileStageRouteInputs "Resolve unopened doors and their switch cells.";
        TurnNext "advance-turn" policy::turn(input:TurnSchedule) -> TurnNext @TurnNext "Select the next participant, consume effects and saturate the turn budget.";
        Selection "select-units" policy::selection(request:SelectionRequest) -> SelectionChange @SelectionChange using SelectionIndex "Validate roster identifiers and prune groups while preserving selection order.";
        ChunkChanges "chunk-changes" policy::chunks(input:ChunkWindow) -> ChunkChanges @ChunkChanges "Find cancellations, evictions and candidates in focus-first ring order.";
        OrderGoals "order-goals" policy::goals(input:TrafficGoals) -> OrderedGoals @OrderedGoals "Align unique reroute goals to the current traffic order.";
        EncodeTraffic "encode-traffic" policy::encode_traffic(header:StringList,saved:TrafficCheckpoint) -> StringList "Write an ordered fixed-width traffic checkpoint.";
        DecodeTraffic "decode-traffic" policy::decode_traffic(tokens:StringList,offset:i64) -> TrafficCheckpoint @TrafficCheckpoint "Decode a bounded traffic section.";
        ApplyEffects "effects" effects::update(command:EffectCommand) -> EffectUpdate @EffectUpdate using Effects "Advance active effects, preserving pulse and expiration order.";
        CombineStats "combine-stats" effects::combine(previous:EffectModifier,modifier:EffectModifier,stacks:i64) -> EffectModifier @EffectModifier "Combine additive and multiplicative modifiers.";
        Mixer "mix-input" input::mix(op:MixerOp,source:GameInputSource) -> MixerOutput @MixerOutput using Mixer "Merge up to 32 input devices, preserving edge transitions.";
        PadButtons "map-pad-buttons" input::buttons(data:PadBindings,buttons:i64,muted:i64) -> i64 "Fold active gamepad bindings into an action mask.";
        NormalizeAxis "normalize-axis" input::normalize(axis:Vector3D,dead:f64) -> Vector3D "Apply a radial dead zone and bound vector length.";
        DirtyUnion "dirty-union" graphics::dirty_union(first:CanvasClip,second:CanvasClip) -> CanvasClip @CanvasClip "Combine signed dirty rectangles without discarding reflected extents.";
        PixelRegion "pixel-region" graphics::pixel_region(x:f64,y:f64,width:f64,height:f64) -> CanvasImageRegion @CanvasImageRegion "Round the pixel origin and adjust the requested extents.";
        AlignedRegion "aligned-region" graphics::aligned(area:CanvasClip,width:Length,height:Length) -> CanvasClip @CanvasClip "Align dirty area to raster tiles, including negative viewport origins.";
        WriteAreas "write-areas" graphics::write_areas(tiles:CanvasClip,reused:CanvasClip,dirty:CanvasClip) -> CanvasPaintAreas @CanvasPaintAreas "Split reused and newly exposed Canvas strips without overlapping writes.";
        ChartBound "chart-bound" graphics::chart_bound(primary:f64,secondary:f64,fallback:f64,upper:bool) -> f64 "Resolve a bound from two series with finite fallbacks.";
        ChartFraction "chart-fraction" graphics::fraction(value:f64,minimum:f64,maximum:f64,clamped:bool) -> f64 "Convert a chart coordinate to its domain fraction.";
        ChartFit "chart-fit" graphics::fit(low:Point3D,high:Point3D) -> f64 "Fit a chart camera to the 3D data box.";
        CrowdClear "crowd-clear" navigation::clear_map(input:TileSweep,tiles:IntRows,blocking:IntList) -> bool "Sweep a circular footprint over the visible tile range without copying the map.";
        GameRemaining "game-remaining" gameplay::remaining(ticks:i64,elapsed:i64) -> i64 "Advance a fixed-step timer without going below zero.";
        GameReady "game-ready" gameplay::ready(enabled:bool,remaining:i64) -> bool "Check the shared availability and cooldown gates.";
        GameTicks "game-ticks" game::game_ticks(milliseconds:i64,rate:i64) -> i64 "Convert a duration to fixed steps, rounding up once. Nonpositive inputs yield zero.";
        TileInterval "tile-interval" navigation::interval(start:f64,travel:f64,low:f64,high:f64) -> TileCrowdInterval @TileCrowdInterval "Get the open time interval of an axis sweep.";
        GroundProbes "ground-probes" navigation::ground_probes(a:Point3D,b:Point3D,origin:Point3D,size:f64) -> GroundProbes @GroundProbes "Plan floor probes at grid seams and regular intervals.";
        GroundNear "ground-near" navigation::ground_near(a:Point3D,b:Point3D,radius:f64,height:f64) -> bool "Check horizontal and vertical reach independently.";
        PadAxis "pad-axis" input::movement(stick:Vector3D,buttons:i64,mode:GamepadMovement,dpad:bool,dead:f64) -> Vector3D "Resolve gamepad axis mapping with dead zone and d-pad fallback.";
        SaveCanvas "save-canvas" canvas::save(state:CanvasState) -> i64 using CanvasStack "Push a detached context state and return its depth.";
        RestoreCanvas "restore-canvas" canvas::restore() -> CanvasState @CanvasState using CanvasStack "Pop the last context state.";
        ResetCanvas "reset-canvas" canvas::reset(state:CanvasState) -> CanvasState @CanvasState using CanvasStack "Clear saved state and return the default context.";
        ComposeDrawing "compose-drawing" canvas::compose(command:DrawState,state:DrawState) -> DrawState @DrawState "Compose a draw transform, opacity, clips and blend override.";
        BindSkeleton "bind-skeleton" skeleton::bind(bones:BonesInput,root:String) -> SkeletonBind @SkeletonBind "Compute parent order, inverse bind transforms and overlay masks.";
        SampleBones "sample-bones" skeleton::sample(input:KeyTable,order:IntList,phase:f64) -> BoneSamples @BoneSamples "Sample a validated track for every bone.";
        SolveBones "solve-bones" skeleton::solve(input:PoseInput) -> PoseOutput @PoseOutput "Compose the pose with overlays and ordered absolute rotation corrections.";
        DecodeLevel "decode-level" level::decode(text:String,capacity:i64,required:bool) -> TileLevelDocument @TileLevelDocument "Read a rectangular tile grid and validate endpoints and connectivity.";
        EncodeLevel "encode-level" level::encode(level:TileLevel,capacity:i64,required:bool) -> String "Encode a validated grid using the canonical tile spellings.";
        DecodeStage "decode-stage" stage::decode_stage(text:String,settings:StageSettings) -> TileStageDocument @TileStageDocument "Validate map, marker and layer sections with source lines.";
        EncodeStage "encode-stage" stage::encode_stage(stage:TileStage,settings:StageSettings) -> String "Validate and encode map and marker sections.";
        ValidateMarkers "validate-markers" stage::validate_markers(stage:TileStage,limit:i64) -> TileStageIssue @TileStageIssue "Validate marker references before publishing a staged edit.";
        StageToken "stage-token" stage::token(value:String) -> bool "Check a marker token without splitting it.";
        StagePortals "stage-portals" stage::portals(stage:TileStage,limit:i64) -> IntList "Index doors, portal sources and destinations for path queries.";
        StageStatus "stage-status" stage::route_status(stage:TileStage,limit:i64) -> i64 "Check reachability using the shared tile path solver.";
        StageKind "stage-kind" stage::marker_kind(name:String) -> TileMarkerKind @TileMarkerKind "Decode a marker keyword.";
        StageSpelling "stage-spelling" stage::marker_spelling(kind:TileMarkerKind) -> String "Encode a marker keyword.";
        MarkerIssue "marker-issue" stage::marker_issue(level:TileLevel,marker:TileStageMarker) -> TileStageIssue @TileStageIssue "Check one marker on the given grid.";
        PortalDestination "portal-destination" stage::destination(markers:StageMarkers,source:TileStageMarker) -> TileStageMarker @TileStageMarker "Look up a portal destination by id.";
        PortalAt "portal-at" stage::portal_at(stage:TileStage,cell:i64) -> TileStagePortal @TileStagePortal "Find the first valid portal at a cell.";
        ProjectDoors "project-doors" stage::project(stage:TileStage,opened:StageMarkers) -> TileStage @TileStage "Project closed doors onto a detached collision grid.";
        EncodeTurns "encode-turns" policy::encode_turns(state:TurnSaveState) -> StringList "Serialize the turn roster and active budget in authored order.";
        DecodeTurns "decode-turns" policy::decode_turns(tokens:StringList) -> TurnSaveState @TurnSaveState "Check turn and effect identities and reject truncated or trailing fields.";
        MotorStep "motor-step" character::step(config:MotorConfig,tiles:IntRows,state:MotorState,input:MotorInput) -> MotorFrame @MotorFrame "Advance a platform character and collect its contact events.";
        MotorTrial "motor-trial" character::trial(config:MotorConfig,tiles:IntRows,input:TrialInput) -> TrialResult @TrialResult "Predict a complete walk, drop, climb, jump or double jump with the same character integrator.";
        MotorDrop "motor-drop" character::drop_through(config:MotorConfig,tiles:IntRows,state:MotorState) -> MotorState @MotorState "Pass through the current one-way surface.";
        MotorRelease "motor-release" character::release(state:MotorState,factor:f64) -> MotorState @MotorState "Shorten an open or buffered jump.";
        MotorControls "motor-controls" character::controls(input:TrialInput,position:Point2D,speed:Length,climb_speed:Length,tick:i64) -> PlatformInput2D @PlatformInput2D "Compute the same steering inputs during planning and playback.";
        GraphCandidates "animation-choices" blend::choices(input:GraphEdges) -> GraphOptions @GraphOptions "Filter transitions in declaration order before evaluating playable callbacks.";
        GraphWins "animation-prefers" blend::prefers(candidate:GraphChoice,previous:GraphChoice) -> bool "Compare edge priority and prefer an exact source over a wildcard.";
        LineSetup "configure-line" blend::line(input:BlendLine) -> bool using Line "Commit a strictly increasing animation threshold table.";
        LineSample "sample-line" blend::interval(axis:f64) -> AnimationBlendInterval1D @AnimationBlendInterval1D using Line "Find the clip interval by binary search.";
        LinePose "line-pose" blend::pose(input:AnimationBlendInterval1D,phase:f64) -> AnimationBlendSample1D @AnimationBlendSample1D "Interpolate a clip duration and wrap the cycle phase.";
        PlaneSetup "configure-plane" blend::plane(input:BlendPlane,x:f64,y:f64) -> AnimationBlendSample2D @AnimationBlendSample2D using Plane "Validate blend triangles before replacing the active set.";
        PlaneSample "sample-plane" blend::locate(x:f64,y:f64) -> AnimationBlendSample2D @AnimationBlendSample2D using Plane "Find the best animation triangle with stable seam ordering.";
        CastGate "cast-gate" gameplay::check(enabled:bool,remaining:i64,charges:i64,energy:i64,cost:i64) -> CastGate @CastGate "Check ability gates before consulting the game target callback.";
        RoomPrepare "prepare-room" rooms::prepare(input:RoomSwitch) -> RoomWrite @RoomWrite "Stage a detached room and its departure save for the host to accept.";
        RoomEncode "save-rooms" rooms::encode(world:String,archive:GameRoomArchive) -> StringList "Serialize room snapshots with a world identifier.";
        RoomDecode "read-rooms" rooms::decode(world:String,tokens:StringList,known:RoomList) -> GameRoomArchive @GameRoomArchive "Read the room archive without publishing a partial restore.";
        RouteController "route-controller" input::route(input:PadRoute) -> PadUpdate @PadUpdate using PlayerRouter "Assign devices and suppress held buttons until released.";
        ButtonIntersection "held-intersection" input::intersection(a:i64,b:i64) -> i64 "Keep common gamepad buttons.";
        TurnPlan "turn-plan" tactics::plan(map:TurnMap,tiles:IntRows,costs:IntRows) -> GridTurnPlan @GridTurnPlan "Plan a weighted move and truncate it to this turn's budget.";
        BoardRules "different-board" tactics::different(a:GridTurnStage,b:GridTurnStage) -> bool "Determine whether a staged edit changes tactical rules.";
        BoardRestore "read-board" tactics::read(tokens:StringList,stage:GridTurnStage) -> SavedBoard @SavedBoard "Validate legacy and current tactical snapshots.";
        CanStep "can-step" tactics::can_step(actor:String,active:String,winner:String,vacant:bool,points:i64,cost:i64) -> bool "Validate a turn step before the movement callback.";
        EmitParticles "emit-particles" particles::apply(input:ParticleCommand) -> ParticleChange @ParticleChange using Emitter "Advance retained particles and return only birth and expiry deltas.";
        ResetParticles "reset-particles" particles::reset() -> bool using Emitter "Reset the emission clock and serial sequence.";
        ValidParticles "valid-particles" particles::valid(at:Point2D,style:ParticleStyle2D) -> bool "Check particle style and source coordinates.";
        ParticleSample "particle-noise" particles::sample(seed:i64,index:i64,channel:i64) -> f64 "Deterministic particle variation.";
        ParticleBirth "particle-birth" particles::birth(at:Point2D,style:ParticleStyle2D,born:f64,index:i64,seed:i64) -> ParticleBirth2D @ParticleBirth2D "Create one seeded particle.";
        FlightContact "relative-contact" motion::contact(start:Vector3D,finish:Vector3D,radius:f64) -> f64 "Find relative sphere contact over one movement segment.";
        FlightSweep "flight-segment" motion::segment(current:GameProjectile,target:Point3D,seconds:f64) -> FlightSegment @FlightSegment "Prepare one swept segment for a host collision query.";
        FlightResolve "flight-result" motion::resolve(current:GameProjectile,segment:FlightSegment,obstacle:f64) -> FlightUpdate @FlightUpdate "Clip movement at the first blocking surface.";
        FlightArc "arc-motion" motion::arc(velocity:Vector3D,gravity:Vector3D,seconds:f64) -> FlightArc @FlightArc "Integrate a fixed acceleration for a bounded time step.";
        Travel "travel-toward" motion::travel(start:Point3D,goal:Point3D,speed:f64,seconds:f64,planar:bool) -> Travel3D @Travel3D "Move to a waypoint without overshooting it.";
        LiftPosition "lift-position" character::lift_position(start:Point2D,goal:Point2D,tick:i64,ticks:i64) -> Point2D "Sample the lift surface at a tick.";
        LiftFrame "lift-frame" character::lift_frame(trip:PlatformLiftTrip2D,goal:Point2D,position:Point2D,tick:i64,speed:Length,seconds:f64) -> PlatformLiftFrame2D @PlatformLiftFrame2D "Sample the lift and passenger controls together.";
        LiftTrial "lift-trial" character::lift(config:MotorConfig,tiles:IntRows,input:LiftTrial) -> LiftOutcome @LiftOutcome "Simulate boarding, riding and leaving a lift.";
        SpatialMouth "spatial-mouth" portal::mouth(input:PortalMouth2D,margin:Length) -> PortalMouth3D @PortalMouth3D "Convert a planar opening into world coordinates.";
        ArmGate "arm-gate" portal::arm(settings:PortalSettings,tick:i64,position:Point3D) -> bool using Tracker "Start observing an enabled opening.";
        SampleGate "sample-gate" portal::sample(settings:PortalSettings,tick:i64,position:Point3D) -> PortalPassage3D @PortalPassage3D using Tracker "Detect crossings between consecutive steps.";
        PortalStart "portal-start" portal::direction(input:PortalStart) -> f64 "Validate portal traversal and choose the initial direction.";
        PortalProgress "portal-progress" portal::progress(input:PortalProgress) -> PlatformPortalState2D @PlatformPortalState2D "Advance a portal traversal and check the landing deadline.";
        PortalTrial "portal-trial" portal::trial(config:MotorConfig,tiles:IntRows,input:PortalTrial) -> i64 "Predict the traversal with the player motor and portal tracker.";
        TeleportClear "teleport-clear" character::clear(config:MotorConfig,tiles:IntRows,input:TeleportPlan) -> bool "Validate both endpoints and the swept exit path.";
        CrowdBegin "crowd-begin" crowd::begin(input:CrowdInput) -> bool using CrowdSolver "Validate actors and index conservative swept bounds once per planning step.";
        CrowdNext "crowd-next" crowd::next(allow:bool) -> CrowdProbe @CrowdProbe using CrowdSolver "Reserve the last accepted velocity and yield the next world query.";
        CrowdFinish "crowd-result" crowd::finish() -> CrowdResult @CrowdResult using CrowdSolver "Collect reservations in input order.";
        BehaviorCompile "behavior-compile" behavior::compile(input:BehaviorDefinition) -> BehaviorIssue @BehaviorIssue using Tree "Validate the tree, preserving the last valid plan on failure.";
        BehaviorNext "behavior-next" behavior::visit(begin:bool,status:BehaviorStatus) -> BehaviorProbe @BehaviorProbe using Tree "Evaluate until the next leaf callback or final result.";
        CircuitConfigure "circuit-configure" circuit::configure(input:CircuitSetup) -> CircuitBuild @CircuitBuild using Circuit "Check references and compile a stable topological order.";
        CircuitTick "circuit-tick" circuit::tick(input:CircuitReadings) -> CircuitBatch @CircuitBatch using Circuit "Propagate changed inputs, preserving hold timers and latch order.";
        ValidRule "valid-rule" circuit::valid(rule:CircuitRule,count:i64) -> bool "Validate the input count of a circuit gate.";
        LightRows "light-rows" grid::light_rows(tiles:IntRows,window:ShadowWindow) -> ShadowRows @ShadowRows "Collect open row spans in a tile shadow window.";
        VisionReset "vision-reset" grid::reset_vision(map:VisionMap) -> bool using Exploration "Reset discovery and visibility on a bounded map.";
        VisionObserve "vision-observe" grid::observe(tiles:IntRows,input:VisionInput) -> i64 using Exploration "Apply visibility changes and return the discovery count.";
        VisionCells "vision-cells" grid::states() -> IntRows using Exploration "Return the live discovery model.";
        VisionSave "vision-save" grid::save(map:VisionMap) -> StringList using Exploration "Save discovered cells in ascending order.";
        VisionLoad "vision-load" grid::load(map:VisionMap,tokens:StringList,commit:bool) -> i64 using Exploration "Check and optionally commit a discovery snapshot.";
        BuildReset "build-reset" grid::reset_build(tiles:IntRows,columns:i64,protected:RouteList) -> bool using BuildGrid "Replace the occupancy grid after all protected routes pass.";
        BuildPlace "build-place" grid::place(building:GridBuilding,live:RouteList) -> GridBuildResult @GridBuildResult using BuildGrid "Try a reversible occupancy edit and check protected routes.";
        BuildRemove "build-remove" grid::remove(id:String) -> i64 using BuildGrid "Remove a building and return its row.";
        BuildCells "build-cells" grid::cells() -> IntRows using BuildGrid "Return live collision cells.";
        StageContacts "stage-contacts" contacts::stage(input:StageScan) -> StageBatch @StageBatch using StageTracker "Diff marker contacts in authored order and snapshot potential pickup recipients.";
        ClearStage "clear-stage-contacts" contacts::reset_stage() -> bool using StageTracker "Forget visits on a stage change or restore.";
        ZoneContacts "zone-contacts" contacts::zone(world:PhysicsWorld3D,input:ZoneScan) -> ZoneBatch @ZoneBatch using ZoneTracker "Check a roster and publish ordered exits, entries and pulses.";
        ClearZone "clear-zone" contacts::reset_zone() -> bool using ZoneTracker "Clear a zone's dwell timers.";
        ImpactValid "impact-valid" contacts::valid(contact:PhysicsContact3D,receiver:i64) -> bool "Validate a physics contact before applying host filters.";
        ImpactPeaks "impact-peaks" contacts::impacts(input:ImpactInput) -> ImpactBatch @ImpactBatch using ImpactTracker "Coalesce peaks and update release hysteresis.";
        ClearImpacts "clear-impacts" contacts::reset_impacts() -> bool using ImpactTracker "Release all impact latches.";
        ClipSchedule "schedule-clips" clips::schedule(input:ClipLibrary) -> ClipSchedule @ClipSchedule "Compile trim intervals, overlaps and forward or reversed cue identities.";
        ClipMix "clip-times" clips::times(previous:ClipSpan,current:ClipSpan,time:f64) -> ClipMix @ClipMix "Map timeline seconds to both local clocks and the crossfade weight.";
        TrackDuration "track-duration" clips::duration(input:TrackKeys) -> f64 "Check finite ordered keyframes and return the final timestamp.";
        CanvasFreeze "freeze-drawing" canvas::snapshot(input:CanvasBuffer,limit:i64) -> CanvasBuffer @CanvasBuffer "Detach command rows with their nested dash and clip lists, optionally keeping only a prefix.";
        CanvasPrefix "same-drawing-prefix" canvas::same_prefix(saved:CanvasBuffer,live:CanvasBuffer) -> bool "Check every field of the saved drawing before flattening it.";
        ChartSector "chart-sector" graphics::sector(cx:f64,cy:f64,radius:f64,inner:f64,angle:f64,start:f64,end:f64) -> String "Build the two arcs of a pie or donut slice.";
        ChartRibbon "chart-ribbon" graphics::ribbon(x0:f64,y0:f64,x1:f64,y1:f64,height:f64,curve:f64) -> String "Encode a Sankey ribbon in drawing order.";
        ChartRatio "chart-ratio" graphics::ratio(value:f64,total:f64,scale:f64) -> f64 "Normalize a signed or positive chart prefix to a finite range.";
        ChartPosition "chart-position" graphics::position(x:f64,y:f64,z:f64,baseline:f64,bar:bool) -> Point3D "Map normalized values to the chart volume.";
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
        BlendBones "blend-bones" skeleton::blend(source:BoneSamples,target:BoneSamples,weight:f64) -> BoneSamples @BoneSamples "Crossfade local transforms before applying a masked action and IK.";
        ClipPhaseMap "clip-phase-map" animation::phase_map(input:ClipSyncInput) -> ClipPhaseMap @ClipPhaseMap "Match named contacts between two cyclic clips in playback order.";
        ClipPhase "clip-phase" animation::sync_phase(plan:ClipPhaseMap,phase:f64) -> f64 "Map a phase through a pair of adjacent synchronization markers.";
        StepJoints3D "step-joints-3d" joint_inertia::step(pose:JointPose3D,seconds:f64,transition:f64) -> InertialPose3D @InertialPose3D using JointHistory "Carry the local position, angular velocity and signed scale of 3D joints through an interruptible handoff.";
        ClearJoints3D "clear-joints-3d" joint_inertia::clear() -> bool using JointHistory "Clear the 3D pose and velocity history for this component.";
        StepBones "step-bones" inertia::step(bones:BonesInput,pose:BoneSamples,seconds:f64,transition:f64) -> InertialPose2D @InertialPose2D using PoseHistory "Preserve local joint position and velocity at a motion cut and decay the residual over a finite interval.";
        ClearBones "clear-bones" inertia::clear() -> bool using PoseHistory "Discard the current inertial transition and all pose history.";
        TraceParticles "trace-particles" particles::along(input:ParticleCommand,path:ParticlePath2D) -> ParticleChange @ParticleChange using Emitter "Merge time and distance births along a swept emitter segment.";
        ReanchorParticles "reanchor-particles" particles::reanchor(at:Point2D) -> bool using Emitter "Move the emitter anchor without emitting across a discontinuity.";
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
define_types! { PhysicsWorld3D=>PhysicsWorld3D "physicsworld3d", PhysicsContact3D=>PhysicsContact3D "physicscontact3d", i64=>Int "int", f64=>Float "float", bool=>Bool "bool", String=>String "string",
    Length=>Length "length", Point2D=>Point2D "point2d", Point3D=>Point3D "point3d",
    Vector2D=>Vector2D "vector2d", Vector3D=>Vector3D "vector3d", Quaternion3D=>Quaternion3D "quaternion3d",
    Color=>Color "color", IntList=>IntList "[int]", IntRows=>IntList "[int]", StringList=>StringList "[string]"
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
                template:if result!($ret).is_some(){None}else{Some((&[$(stringify!($arg)),*] as &[&str]).len())},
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
