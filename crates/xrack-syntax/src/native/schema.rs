//! The same schema constructs Rust records, verifies imported XR shapes and
//! emits checked conversions for both backends. Tuple fields are numbered _0, _1 and so on.
#[macro_export]
macro_rules! native_schema {
    ($record:ident, $variants:ident, $payload:ident) => {
        $variants!(SceneTransitionPhase { Idle, Covering, Loading, Revealing });
        $variants!(SceneTransitionResult { Shown, Failed, TimedOut, Cancelled });
        $record!(SceneTransition {
            phase: SceneTransitionPhase => "phase",
            target: String => "target",
            ticket: i64 => "ticket",
            opacity: f64 => "opacity",
            cover: f64 => "cover",
            reveal: f64 => "reveal",
            timeout: f64 => "timeout",
            elapsed: f64 => "elapsed",
            reveal_from: f64 => "reveal-from",
            outcome: SceneTransitionResult => "outcome",
        });
        $variants!(HistoryOp { BeginState, RecordState, BeginSave, RecordSave, Seek, Complete, Clear });
        $record!(HistoryInput {
            op: HistoryOp => "op",
            state: CheckpointSnapshot => "state",
            tokens: [String] => "tokens",
            label: String => "label",
            capacity: i64 => "capacity",
            index: i64 => "index",
            applied: bool => "applied",
        });
        $record!(HistoryStatus {
            count: i64 => "count",
            index: i64 => "index",
            label: String => "label",
        });
        $record!(HistoryOutput {
            ok: bool => "ok",
            status: HistoryStatus => "status",
            state: CheckpointSnapshot => "state",
            tokens: [String] => "tokens",
        });
        $record!(ChunkWorldSave {
            valid: bool => "valid",
            spawn: CheckpointSpawn => "spawn",
            checkpoints: [CheckpointSnapshot] => "checkpoints",
        });
        $record!(RaceSplit {
            gate: String => "gate",
            lap: i64 => "lap",
            elapsed: f64 => "elapsed",
            lap_time: f64 => "lap-time",
            lap_ended: bool => "lap-ended",
            finished: bool => "finished",
        });
        $record!(RaceGhostPose3D {
            position: Point3D => "position",
            orientation: Quaternion3D => "orientation",
        });
        $record!(RaceGhostPose2D {
            position: Point2D => "position",
            angle: f64 => "angle",
        });
        $record!(RaceGhostGap {
            available: bool => "available",
            seconds: f64 => "seconds",
        });
        $record!(RaceGhostFrame {
            time: f64 => "time",
            pose: RaceGhostPose3D => "pose",
            cut: bool => "cut",
        });
        $record!(RaceGhostRecording {
            frames: [RaceGhostFrame] => "frames",
            splits: [RaceSplit] => "splits",
        });
        $record!(RaceGhostArchive {
            valid: bool => "valid",
            recording: RaceGhostRecording => "recording",
        });
        $variants!(GhostOp { Begin, Cancel, Clear, Capture, Mark, Seek, Restore, RestorePlanar, Snapshot });
        $record!(GhostInput {
            op: GhostOp => "op",
            limit: i64 => "limit",
            frame: RaceGhostFrame => "frame",
            split: RaceSplit => "split",
            tape: RaceGhostRecording => "tape",
        });
        $record!(GhostStatus {
            recording: bool => "recording",
            best_time: f64 => "best-time",
            has_pose: bool => "has-pose",
            pose: RaceGhostPose3D => "pose",
            gap: RaceGhostGap => "gap",
        });
        $record!(GhostOutput {
            ok: bool => "ok",
            status: GhostStatus => "status",
            tape: RaceGhostRecording => "tape",
        });
        $record!(GameHealthState {
            health : i64 => "health",
            max_health : i64 => "max-health",
            shield : i64 => "shield",
            max_shield : i64 => "max-shield",
            protection : f64 => "protection",
        });
        $variants!(DamageMode { ShieldFirst, BypassShield });
        $variants!(DamageOutcome { Invalid, Invulnerable, AlreadyDefeated, Hit, Defeated });
        $record!(DamageReport {
            outcome : DamageOutcome => "outcome",
            source : String => "source",
            health_lost : i64 => "health-lost",
            shield_lost : i64 => "shield-lost",
            remaining : GameHealthState => "remaining",
        });
        $record!(GameTimeLease {
            ticket : String => "ticket",
            reason : String => "reason",
            max_scale : f64 => "max-scale",
            expires_at : i64 => "expires-at",
        });
        $record!(TimeLeases {
            leases : [GameTimeLease] => "leases",
        });
        $record!(TimeExpiry {
            removed : [i64] => "removed",
            expired : [GameTimeLease] => "expired",
        });
        $payload!(GameCommandValue { None, Index(_0:i64), Text(_0:String), At2D(_0:Point2D), At3D(_0:Point3D) });
        $record!(GameCommand {
            name : String => "name",
            value : GameCommandValue => "value",
        });
        $record!(GameScheduledAction {
            ticket : i64 => "ticket",
            due : i64 => "due",
            interval : i64 => "interval",
            command : GameCommand => "command",
        });
        $record!(GameScheduleState {
            tick : i64 => "tick",
            sequence : i64 => "sequence",
            actions : [GameScheduledAction] => "actions",
        });
        $record!(ScheduleUpdate {
            ok : bool => "ok",
            ticket : i64 => "ticket",
            state : GameScheduleState => "state",
            fired : [GameScheduledAction] => "fired",
        });
        $record!(GameCommandBatch {
            tick : i64 => "tick",
            commands : [GameCommand] => "commands",
        });
        $variants!(CommandReplayMode { Idle, Recording, Playing, Paused, Finished });
        $record!(GameCommandFrame {
            available : bool => "available",
            simulate : bool => "simulate",
            tick : i64 => "tick",
            commands : [GameCommand] => "commands",
        });
        $variants!(CommandOp { Record, Stop, Submit, Tick, Load, Play, Pause, Resume, Branch, Next, Step, Sample, Snapshot });
        $record!(CommandInput {
            op : CommandOp => "op",
            context : String => "context",
            rate : i64 => "rate",
            capacity : i64 => "capacity",
            ticks : i64 => "ticks",
            command : GameCommand => "command",
            tape : GameCommandTape => "tape",
        });
        $record!(CommandStatus {
            mode : CommandReplayMode => "mode",
            cursor : i64 => "cursor",
            total : i64 => "total",
            boundary : i64 => "boundary",
            commands : i64 => "commands",
            full : bool => "full",
            interrupted : bool => "interrupted",
            context : String => "context",
            rate : i64 => "rate",
        });
        $record!(CommandOutput {
            ok : bool => "ok",
            status : CommandStatus => "status",
            frame : GameCommandFrame => "frame",
            tape : GameCommandTape => "tape",
        });
        $variants!(GameReplayMode { Live, Recording, Playback, Finished, Paused });
        $record!(GameReplaySample {
            available : bool => "available",
            input : GameInputFrame => "input",
        });
        $variants!(ReplayOp { Record, Stop, Load, Play, Pause, Resume, Next, Step, Sample, Snapshot });
        $record!(InputControl {
            op : ReplayOp => "op",
            rate : i64 => "rate",
            capacity : i64 => "capacity",
            input : GameInputFrame => "input",
            tape : [GameReplayRun] => "tape",
            recorded_rate : i64 => "recorded-rate",
        });
        $record!(InputStatus {
            mode : GameReplayMode => "mode",
            rate : i64 => "rate",
            ticks : i64 => "ticks",
            cursor : i64 => "cursor",
            runs : i64 => "runs",
        });
        $record!(InputOutput {
            ok : bool => "ok",
            status : InputStatus => "status",
            sample : GameReplaySample => "sample",
            tape : [GameReplayRun] => "tape",
        });
        $record!(GameCommandDocument {
            valid: bool => "valid",
            tape: GameCommandTape => "tape",
        });
        $record!(GameCommandTape {
            context : String => "context",
            rate : i64 => "rate",
            ticks : i64 => "ticks",
            batches : [GameCommandBatch] => "batches",
        });
        $payload!(CheckpointSpawn { Unset, At2D(_0:Point2D), At3D(_0:Point3D) });
        $payload!(CheckpointValue { Missing, Flag(_0:bool), Count(_0:i64), Number(_0:f64), Text(_0:String), Position2D(_0:Point2D), Position3D(_0:Point3D) });
        $record!(CheckpointField {
            key : String => "key",
            value : CheckpointValue => "value",
        });
        $record!(CheckpointFields { fields: [CheckpointField] => "fields", });
        $record!(CheckpointSnapshot {
            id : String => "id",
            spawn : CheckpointSpawn => "spawn",
            fields : [CheckpointField] => "fields",
        });
        $record!(ReplayAuditSample {
            tick: i64 => "tick",
            fields: [CheckpointField] => "fields",
        });
        $record!(GameReplayArchive {
            initial: [String] => "initial",
            tape: GameCommandTape => "tape",
            samples: [ReplayAuditSample] => "samples",
        });
        $record!(ReplayArchiveDocument {
            valid: bool => "valid",
            archive: GameReplayArchive => "archive",
        });
        $record!(ArchiveLimits {
            tokens: i64 => "tokens",
            text: i64 => "text",
            commands: i64 => "commands",
            ticks: i64 => "ticks",
            samples: i64 => "samples",
            fields: i64 => "fields",
        });
        $variants!(ReplayAuditMode { Idle, Recording, Checking, Passed, Diverged });
        $variants!(ReplayDifferenceKind { None, InvalidTick, SkippedSample, InvalidFields, MissingField, ChangedField, ExtraField });
        $record!(ReplayDifference {
            kind: ReplayDifferenceKind => "kind",
            tick: i64 => "tick",
            key: String => "key",
            expected: CheckpointValue => "expected",
            actual: CheckpointValue => "actual",
        });
        $variants!(AuditOp { Record, Capture, Snapshot, CanLoad, Load, Check, Verify, Finish, Matches, Branch });
        $record!(AuditInput {
            op: AuditOp => "op",
            tick: i64 => "tick",
            values: [CheckpointField] => "values",
            samples: [ReplayAuditSample] => "samples",
            capacity: i64 => "capacity",
            limit: i64 => "limit",
        });
        $record!(AuditStatus {
            mode: ReplayAuditMode => "mode",
            count: i64 => "count",
            matched: i64 => "matched",
            checked: i64 => "checked",
            last: i64 => "last",
            current: bool => "current",
            difference: ReplayDifference => "difference",
        });
        $record!(AuditOutput {
            ok: bool => "ok",
            diverged: bool => "diverged",
            status: AuditStatus => "status",
            samples: [ReplayAuditSample] => "samples",
        });
        $record!(InventoryItem {
            id : String => "id",
            stack_limit : i64 => "stack-limit",
        });
        $variants!(InventoryResult { Applied, Invalid, MissingItems, NoSpace });
        $record!(InventoryContents {
            stacks : [InventoryStack] => "stacks",
            slots : i64 => "slots",
        });
        $record!(InventoryDraft {
            contents : InventoryContents => "contents",
            result : InventoryResult => "result",
        });
        $record!(InventoryExchange {
            catalog : [InventoryItem] => "catalog",
            capacity : i64 => "capacity",
            before : [InventoryStack] => "before",
            costs : [InventoryStack] => "costs",
            tools : [InventoryStack] => "tools",
            rewards : [InventoryStack] => "rewards",
            unique : bool => "unique",
        });
        $record!(ObjectiveDefinition {
            id : String => "id",
            title : String => "title",
            target : i64 => "target",
            requires : [String] => "requires",
        });
        $variants!(ObjectiveState { Missing, Locked, Active, Complete });
        $variants!(ObjectiveResult { Recorded, Invalid, Locked, Complete, Duplicate, Stale });
        $record!(ObjectiveProgress {
            id : String => "id",
            title : String => "title",
            count : i64 => "count",
            target : i64 => "target",
            state : ObjectiveState => "state",
        });
        $record!(ObjectiveInput {
            graph : [ObjectiveDefinition] => "graph",
            rows : [ObjectiveProgress] => "rows",
            events : [ObjectiveEvent] => "events",
        });
        $record!(ObjectiveUpdate {
            result : ObjectiveResult => "result",
            state : ObjectiveInput => "state",
            completed : i64 => "completed",
        });
        $record!(GameInputFrame {
            movement : Vector3D => "movement",
            look : Vector3D => "look",
            held : i64 => "held",
            pressed : i64 => "pressed",
            released : i64 => "released",
        });
        $record!(GameReplayRun {
            ticks : i64 => "ticks",
            input : GameInputFrame => "input",
        });
        $record!(ReplayInput {
            runs : [GameReplayRun] => "runs",
            rate : i64 => "rate",
            limit : i64 => "limit",
        });
        $record!(TwoBonePose3D {
            valid : bool => "valid",
            reached : bool => "reached",
            joint : Point3D => "joint",
            end : Point3D => "end",
            upper_orientation : Quaternion3D => "upper-orientation",
            lower_orientation : Quaternion3D => "lower-orientation",
        });
        $record!(TimelineMarker {
            clip : String => "clip",
            name : String => "name",
            position : f64 => "position",
        });
        $record!(ClipSyncInput {
            source: String => "source",
            target: String => "target",
            source_duration: f64 => "source-duration",
            target_duration: f64 => "target-duration",
            markers: [TimelineMarker] => "markers",
        });
        $record!(ClipPhaseAnchor {
            source: f64 => "source",
            target: f64 => "target",
        });
        $record!(ClipPhaseMap {
            anchors: [ClipPhaseAnchor] => "anchors",
            valid: bool => "valid",
        });
        $record!(MarkerInput {
            clip : String => "clip",
            start : f64 => "start",
            end : f64 => "end",
            duration : f64 => "duration",
            travel : f64 => "travel",
            looping : bool => "looping",
            markers : [TimelineMarker] => "markers",
            remaining : i64 => "remaining",
        });
        $record!(MarkerOutput {
            markers : [TimelineMarker] => "markers",
            overflow : bool => "overflow",
        });
        $record!(FormationScalar {
            value : f64 => "value",
        });
        $record!(Assignment {
            costs : [FormationScalar] => "costs",
            count : i64 => "count",
        });
        $record!(MeshGate3D {
            left : Point3D => "left",
            right : Point3D => "right",
        });
        $record!(NavigationPoint3D {
            position : Point3D => "position",
        });
        $record!(MeshCorridor {
            gates : [MeshGate3D] => "gates",
            start : Point3D => "start",
            end : Point3D => "end",
        });
        $record!(MeshPath {
            points : [NavigationPoint3D] => "points",
        });
        $variants!(GridMoveStatus { Moved, Stayed, InvalidStep, Blocked, Contested, Crossing, Occupied, Cycle });
        $record!(GridMoveIntent {
            id : String => "id",
            from : i64 => "from",
            to : i64 => "to",
            priority : i64 => "priority",
        });
        $record!(GridMove {
            id : String => "id",
            from : i64 => "from",
            requested : i64 => "requested",
            cell : i64 => "cell",
            status : GridMoveStatus => "status",
        });
        $record!(TrafficCandidate {
            intent : GridMoveIntent => "intent",
            status : GridMoveStatus => "status",
        });
        $record!(TrafficInput {
            columns : i64 => "columns",
            cells : i64 => "cells",
            rotation : bool => "rotation",
            turn : i64 => "turn",
            entries : [TrafficCandidate] => "entries",
        });
        $record!(TrafficResult {
            valid : bool => "valid",
            moves : [GridMove] => "moves",
            turn : i64 => "turn",
        });
        $record!(PlanarCrowdActor {
            id : String => "id",
            position : Point3D => "position",
            preferred : Vector3D => "preferred",
            radius : f64 => "radius",
            segment_height : f64 => "segment-height",
        });
        $record!(CanvasClip {
            enabled : bool => "enabled",
            x : Length => "x",
            y : Length => "y",
            width : Length => "width",
            height : Length => "height",
        });
        $variants!(ChartTimeUnit { Numeric, Days, Seconds });
        $record!(ChartPoint {
            x : f64 => "x",
            y : f64 => "y",
            label : String => "label",
        });
        $variants!(SegmentKind { Line, Area, Spline });
        $record!(ChartSegment {
            kind : SegmentKind => "kind",
            left : f64 => "left",
            top : f64 => "top",
            dx : f64 => "dx",
            dy : f64 => "dy",
            width : Length => "width",
            height : Length => "height",
            base : Length => "base",
            smoothness : f64 => "smoothness",
            previous : ChartPoint => "previous",
            a : ChartPoint => "a",
            b : ChartPoint => "b",
            following : ChartPoint => "following",
        });
        $record!(GizmoPose3D {
            position : Point3D => "position",
            orientation : Quaternion3D => "orientation",
            scale : Vector3D => "scale",
        });
        $record!(GizmoGroupMember3D {
            reference : String => "reference",
            pose : GizmoPose3D => "pose",
        });
        $record!(TileLevel {
            columns: i64 => "columns",
            cells: [i64] => "cells",
            entrance: i64 => "entrance",
            exit: i64 => "exit",
        });
        $variants!(MazeIssue { Valid, Dimensions, Shortcuts });
        $record!(MazeOptions {
            seed: i64 => "seed",
            rooms_wide: i64 => "rooms-wide",
            rooms_high: i64 => "rooms-high",
            shortcuts: i64 => "shortcuts",
        });
        $record!(MazeResult {
            issue: MazeIssue => "issue",
            level: TileLevel => "level",
            route: [i64] => "route",
            dead_ends: [i64] => "dead-ends",
        });
        $variants!(NavigationMeshIssue { Valid, Empty, InvalidSettings, InvalidVertex, InvalidTriangle, NonManifold, InvalidLink });
        $record!(NavigationTriangle3D {
            a: i64 => "a",
            b: i64 => "b",
            c: i64 => "c",
            enabled: bool => "enabled",
        });
        $record!(NavigationLocation3D {
            valid: bool => "valid",
            face: i64 => "face",
            position: Point3D => "position",
        });
        $record!(NavigationGroundLocation3D {
            valid: bool => "valid",
            face: i64 => "face",
            position: Point3D => "position",
            revision: i64 => "revision",
        });
        $record!(NavigationMeshLink3D {
            id: String => "id",
            from: Point3D => "from",
            to: Point3D => "to",
            tolerance: f64 => "tolerance",
            two_way: bool => "two-way",
            enabled: bool => "enabled",
            penalty: f64 => "penalty",
        });
        $record!(NavigationMeshLinkCost3D {
            id: String => "id",
            cost: f64 => "cost",
        });
        $record!(NavigationMeshObstacle3D {
            center: Point3D => "center",
            size: Vector3D => "size",
            enabled: bool => "enabled",
        });
        $record!(NavigationTransfer3D {
            id: String => "id",
            departure: i64 => "departure",
            arrival: i64 => "arrival",
            from: Point3D => "from",
            to: Point3D => "to",
            reversed: bool => "reversed",
        });
        $record!(NavigationRoute3D {
            found: bool => "found",
            faces: [i64] => "faces",
            points: [NavigationPoint3D] => "points",
            transfers: [NavigationTransfer3D] => "transfers",
        });
        $record!(NavigationPlan3D {
            route: NavigationRoute3D => "route",
            complete: bool => "complete",
        });
        $record!(MeshObstacles {
            obstacles: [NavigationMeshObstacle3D] => "obstacles",
            padding: f64 => "padding",
            agent_height: f64 => "agent-height",
        });
        $record!(MeshBake {
            vertices: [NavigationPoint3D] => "vertices",
            triangles: [NavigationTriangle3D] => "triangles",
            links: [NavigationMeshLink3D] => "links",
            costs: [NavigationMeshLinkCost3D] => "costs",
            max_slope: f64 => "max-slope",
            min_portal_width: f64 => "min-portal-width",
            obstacles: MeshObstacles => "obstacles",
        });
        $record!(MeshStatus {
            ok: bool => "ok",
            issue: NavigationMeshIssue => "issue",
            walkable_count: i64 => "walkable-count",
            portal_count: i64 => "portal-count",
            traversal_link_count: i64 => "traversal-link-count",
            blocked_face_count: i64 => "blocked-face-count",
            revision: i64 => "revision",
        });
        $record!(PlatformMotionProfile2D {
            speed: Length => "speed",
            jump_speed: Length => "jump-speed",
            climb_speed: Length => "climb-speed",
            gravity: Length => "gravity",
            max_fall_speed: Length => "max-fall-speed",
        });
        $record!(PlatformInput {
            ticket: i64 => "ticket",
            start: i64 => "start",
            goal: i64 => "goal",
            points: [NavigationPoint3D] => "points",
            width: Length => "width",
            height: Length => "height",
            profile: PlatformMotionProfile2D => "profile",
            seconds: f64 => "seconds",
            max_ticks: i64 => "max-ticks",
            slopes: bool => "slopes",
            double_jump: bool => "double-jump",
            air_speed: Length => "air-speed",
        });
        $record!(PlatformCandidate {
            from: i64 => "from",
            to: i64 => "to",
            walk: bool => "walk",
            climb: bool => "climb",
            drop: bool => "drop",
            jump: bool => "jump",
            double: bool => "double",
            done: bool => "done",
        });
        $record!(PlatformPath {
            found: bool => "found",
            slots: [i64] => "slots",
            has_air: bool => "has-air",
        });
        $record!(PlatformAirStep {
            from: i64 => "from",
            to: i64 => "to",
            active: bool => "active",
            done: bool => "done",
        });
        $payload!(AnimationTransitionOn { Signal(_0:String), Finished });
        $payload!(BehaviorNodeKind { Selector, Sequence, Inverter, Condition(_0:String), Action(_0:String) });
        $payload!(CircuitRule { Input, All, Any, Not, AtLeast(_0:i64), Hold(_0:i64), Latch });
        $payload!(StateTrigger { Event(_0:String), After(_0:i64) });
        $payload!(LootOutcome { Nothing, Item(_0:String, _1:i64, _2:i64) });
        $record!(GameState {
            id: String => "id",
            parent: String => "parent",
            initial: String => "initial",
        });
        $record!(GameTransition {
            from: String => "from",
            to: String => "to",
            on: StateTrigger => "on",
            guard: String => "guard",
            priority: i64 => "priority",
        });
        $variants!(StateGraphIssue { Valid, UnknownStart, DuplicateId, InvalidParent, InvalidInitial, InvalidTransition, InvalidTrigger });
        $record!(StateVisit {
            id: String => "id",
            since: i64 => "since",
        });
        $record!(StateMachineSnapshot {
            tick: i64 => "tick",
            ticket: i64 => "ticket",
            path: [StateVisit] => "path",
        });
        $record!(StateDefinition {
            states: [GameState] => "states",
            transitions: [GameTransition] => "transitions",
        });
        $record!(StateChoice {
            index: i64 => "index",
            rank: i64 => "rank",
            guard: String => "guard",
        });
        $record!(StateChoices {
            choices: [StateChoice] => "choices",
            due: i64 => "due",
        });
        $record!(StateUpdate {
            ok: bool => "ok",
            issue: StateGraphIssue => "issue",
            snapshot: StateMachineSnapshot => "snapshot",
            shared: i64 => "shared",
            due: i64 => "due",
        });
        $variants!(LootDrawMode { WithReplacement, WithoutReplacement });
        $variants!(LootResult { InvalidTable, InvalidDraws, Overflow, Rolled });
        $record!(LootEntry {
            weight: i64 => "weight",
            outcome: LootOutcome => "outcome",
        });
        $record!(LootRoll {
            result: LootResult => "result",
            rewards: [InventoryStack] => "rewards",
            draws: i64 => "draws",
            empty: i64 => "empty",
        });
        $record!(LootRequest {
            entries: [LootEntry] => "entries",
            mode: LootDrawMode => "mode",
            draws: i64 => "draws",
            state: i64 => "state",
        });
        $record!(LootUpdate {
            roll: LootRoll => "roll",
            state: i64 => "state",
        });
        $record!(CraftRecipe {
            id: String => "id",
            ingredients: [InventoryStack] => "ingredients",
            tools: [InventoryStack] => "tools",
            products: [InventoryStack] => "products",
        });
        $record!(CraftDraft {
            valid: bool => "valid",
            costs: [InventoryStack] => "costs",
            tools: [InventoryStack] => "tools",
            rewards: [InventoryStack] => "rewards",
        });
        $variants!(TileStageIssue { Valid, TooLarge, InvalidMap, InvalidSection, InvalidMarker, UnknownKind, DuplicateId, InvalidCell, WallCell, InvalidPortal, InvalidCheckpoint, InvalidDoor, InvalidSwitch });
        $variants!(TileMarkerKind { Spawn, Pickup, Trigger, Waypoint, Unknown, Portal, Checkpoint, Door, Switch });
        $variants!(TileStageLayerPlane { Below, Above });
        $record!(TileStageLayer {
            id: String => "id",
            plane: TileStageLayerPlane => "plane",
            frames: [i64] => "frames",
            transforms: [i64] => "transforms",
        });
        $record!(TileMarkerLine {
            text: String => "text",
            line: i64 => "line",
        });
        $record!(TileStageLayerDocument {
            issue: TileStageIssue => "issue",
            line: i64 => "line",
            layers: [TileStageLayer] => "layers",
        });
        $record!(TileStageMarker {
            id: String => "id",
            kind: TileMarkerKind => "kind",
            cell: i64 => "cell",
            tag: String => "tag",
        });
        $record!(TileStageRouteInputs {
            doors: [i64] => "doors",
            switches: [i64] => "switches",
        });
        $record!(TileStageLayerPaint {
            id: String => "id",
            plane: TileStageLayerPlane => "plane",
            frame: i64 => "frame",
            cells: [i64] => "cells",
        });
        $record!(TileStageLayerBrush {
            paint: TileStageLayerPaint => "paint",
            transform: i64 => "transform",
        });
        $record!(StageLayers {
            layers: [TileStageLayer] => "layers",
        });
        $record!(StageRows {
            lines: [TileMarkerLine] => "lines",
        });
        $record!(StageMarkers {
            markers: [TileStageMarker] => "markers",
        });
        $record!(PaintResult {
            valid: bool => "valid",
            changed: bool => "changed",
            layer: TileStageLayer => "layer",
        });
        $record!(TurnParticipant {
            id: String => "id",
            initiative: i64 => "initiative",
            action_points: i64 => "action-points",
        });
        $record!(GameTurn {
            participant: TurnParticipant => "participant",
            ticket: i64 => "ticket",
            budget: i64 => "budget",
            remaining: i64 => "remaining",
        });
        $record!(TurnBudgetEffect {
            id: String => "id",
            adjustment: i64 => "adjustment",
            turns: i64 => "turns",
        });
        $record!(TurnSavedParticipant {
            id: String => "id",
            participant: TurnParticipant => "participant",
            next_round: i64 => "next-round",
            effects: [TurnBudgetEffect] => "effects",
        });
        $record!(SelectableUnit {
            id: String => "id",
            enabled: bool => "enabled",
        });
        $record!(SelectedUnit {
            id: String => "id",
        });
        $record!(SelectionGroup {
            name: String => "name",
            members: [SelectedUnit] => "members",
        });
        $record!(ChunkTicket {
            key: String => "key",
            coordinate: ChunkCoordinate => "coordinate",
            ticket: i64 => "ticket",
        });
        $record!(ChunkCoordinate {
            column: i64 => "column",
            row: i64 => "row",
        });
        $variants!(GridPlanStatus { Idle, Ready, NoRoute, BudgetExceeded, Invalid });
        $record!(TrafficReservation {
            id: String => "id",
            start: i64 => "start",
            goal: i64 => "goal",
            current: i64 => "current",
            next: i64 => "next",
            requested: i64 => "requested",
        });
        $record!(TrafficCheckpoint {
            status: GridPlanStatus => "status",
            actors: [TrafficReservation] => "actors",
            plan_slot: i64 => "plan-slot",
            tick: i64 => "tick",
            duration: i64 => "duration",
            completed: i64 => "completed",
            waits: i64 => "waits",
            pending: bool => "pending",
        });
        $record!(GridTrafficActor {
            id: String => "id",
            cell: i64 => "cell",
            goal: i64 => "goal",
        });
        $record!(GridTrafficGoal {
            id: String => "id",
            goal: i64 => "goal",
        });
        $record!(Bone2D {
            name: String => "name",
            parent: i64 => "parent",
            anchor: Point2D => "anchor",
            angle: f64 => "angle",
        });
        $record!(BoneKey2D {
            bone: i64 => "bone",
            phase: f64 => "phase",
            offset: Vector2D => "offset",
            angle: f64 => "angle",
        });
        $record!(BoneInterval2D {
            first: i64 => "first",
            last: i64 => "last",
            seen: i64 => "seen",
        });
        $record!(TurnSchedule {
            round: i64 => "round",
            sequence: i64 => "sequence",
            entries: [TurnSavedParticipant] => "entries",
        });
        $record!(TurnNext {
            row: i64 => "row",
            round: i64 => "round",
            entry: TurnSavedParticipant => "entry",
            turn: GameTurn => "turn",
        });
        $record!(SelectionChange {
            valid: bool => "valid",
            selected: [SelectedUnit] => "selected",
            groups: [SelectionGroup] => "groups",
            roster: [SelectableUnit] => "roster",
        });
        $record!(SelectionRequest {
            sync: bool => "sync",
            roster: [SelectableUnit] => "roster",
            groups: [SelectionGroup] => "groups",
            ids: [String] => "ids",
        });
        $record!(ChunkWindow {
            center: ChunkCoordinate => "center",
            radius: i64 => "radius",
            retain: i64 => "retain",
            pending: [ChunkTicket] => "pending",
            loaded: [ChunkTicket] => "loaded",
            budget: i64 => "budget",
            maximum: i64 => "maximum",
        });
        $record!(ChunkChanges {
            cancel: [i64] => "cancel",
            evict: [i64] => "evict",
            candidates: [ChunkCoordinate] => "candidates",
            budget: i64 => "budget",
        });
        $record!(TrafficGoals {
            actors: [GridTrafficActor] => "actors",
            goals: [GridTrafficGoal] => "goals",
        });
        $record!(OrderedGoals {
            valid: bool => "valid",
            goals: [GridTrafficGoal] => "goals",
        });
        $record!(BonesInput {
            bones: [Bone2D] => "bones",
        });
        $record!(KeyTable {
            keys: [BoneKey2D] => "keys",
        });
        $record!(BoneIntervals {
            rows: [BoneInterval2D] => "rows",
        });
        $variants!(EffectStacking { Ignore, Refresh, StackAndRefresh });
        $variants!(EffectApply { Applied, Refreshed, Stacked, Ignored, Unknown, Invalid, Busy });
        $variants!(EffectEventKind { Applied, Refreshed, Stacked, Pulse, Expired, Removed });
        $record!(EffectSpec {
            id: String => "id",
            duration: i64 => "duration",
            interval: i64 => "interval",
            pulse: i64 => "pulse",
            stacking: EffectStacking => "stacking",
            max_stacks: i64 => "max-stacks",
            modifiers: [EffectModifier] => "modifiers",
        });
        $record!(EffectModifier {
            stat: String => "stat",
            add: f64 => "add",
            multiplier: f64 => "multiplier",
        });
        $record!(EffectEvent {
            id: String => "id",
            kind: EffectEventKind => "kind",
            stacks: i64 => "stacks",
            amount: i64 => "amount",
        });
        $record!(ActiveGameEffect {
            id: String => "id",
            remaining: i64 => "remaining",
            stacks: i64 => "stacks",
            until_pulse: i64 => "until-pulse",
            spec: EffectSpec => "spec",
        });
        $record!(GameInputSource {
            id: String => "id",
            dead_zone: f64 => "dead-zone",
            input: GameInputFrame => "input",
        });
        $record!(GameInputDevice {
            id: String => "id",
            movement: Vector3D => "movement",
            look: Vector3D => "look",
            held: i64 => "held",
        });
        $record!(GamepadButtonBinding {
            button: i64 => "button",
            action: i64 => "action",
        });
        $variants!(GamepadMovement { Horizontal, XY, XZ, Disabled });
        $variants!(EffectOp { Apply, Remove, Tick, Clear });
        $record!(EffectCommand {
            op: EffectOp => "op",
            id: String => "id",
            matches: i64 => "matches",
            spec: EffectSpec => "spec",
        });
        $record!(EffectRow {
            row: i64 => "row",
            remaining: i64 => "remaining",
            stacks: i64 => "stacks",
            until_pulse: i64 => "until-pulse",
        });
        $record!(EffectUpdate {
            outcome: EffectApply => "outcome",
            added: ActiveGameEffect => "added",
            updates: [EffectRow] => "updates",
            removed: [i64] => "removed",
            events: [EffectEvent] => "events",
            stats: [EffectModifier] => "stats",
            rebuild: bool => "rebuild",
        });
        $variants!(MixerOp { Submit, Disconnect, Release, Consume, Reset });
        $record!(MixerOutput {
            ok: bool => "ok",
            frame: GameInputFrame => "frame",
            movement_source: String => "movement-source",
            look_source: String => "look-source",
        });
        $record!(PadBindings {
            bindings: [GamepadButtonBinding] => "bindings",
        });
        $record!(CanvasImageRegion {
            x: i64 => "x",
            y: i64 => "y",
            width: i64 => "width",
            height: i64 => "height",
        });
        $record!(ShadowWindow {
            columns: i64 => "columns", first_x: i64 => "first-x", first_y: i64 => "first-y",
            width: i64 => "width", height: i64 => "height", blocking: [i64] => "blocking",
        });
        $record!(ShadowRun {
            column: i64 => "column", row: i64 => "row", cells: i64 => "cells",
        });
        $record!(ShadowRows {
            runs: [ShadowRun] => "runs",
        });
        $record!(TileCrowdInterval {
            enter: f64 => "enter",
            leave: f64 => "leave",
        });
        $record!(CanvasPaintAreas {
            areas: [CanvasClip] => "areas",
        });
        $record!(GroundProbe {
            fraction: f64 => "fraction",
        });
        $record!(GroundProbes {
            samples: [GroundProbe] => "samples",
        });
        $record!(TileSweep {
            columns: i64 => "columns",
            width: Length => "width",
            height: Length => "height",
            position: Point3D => "position",
            radius: f64 => "radius",
            velocity: Vector3D => "velocity",
            seconds: f64 => "seconds",
        });
        $record!(CanvasState {
            transform: Transform2D => "transform",
            opacity: f64 => "opacity",
            clip: CanvasClip => "clip",
            clip_paths: [String] => "clip-paths",
            blend: CanvasBlend => "blend",
            style: CanvasStyle => "style",
            line_dash: [CanvasLineDash] => "line-dash",
        });
        $record!(CanvasStyle {
            fill: CanvasPaint => "fill",
            stroke: CanvasPaint => "stroke",
            fill_rule: CanvasFillRule => "fill-rule",
            line_width: Length => "line-width",
            line_cap: CanvasLineCap => "line-cap",
            line_join: CanvasLineJoin => "line-join",
            miter_limit: f64 => "miter-limit",
            line_dash_offset: f64 => "line-dash-offset",
            font: Font => "font",
            font_style: CanvasFontStyle => "font-style",
            small_caps: bool => "small-caps",
            text_align: CanvasTextAlign => "text-align",
            text_baseline: CanvasTextBaseline => "text-baseline",
            image_sampling: ImageRendering => "image-sampling",
            shadow_color: Color => "shadow-color",
            shadow_blur: Length => "shadow-blur",
            shadow_x: Length => "shadow-x",
            shadow_y: Length => "shadow-y",
        });
        $variants!(CanvasBlend { Inherit, SourceOver, SourceIn, SourceOut, SourceAtop, DestinationOver, DestinationIn, DestinationOut, DestinationAtop, Lighter, Copy, Xor, Multiply, Screen, Overlay, Darken, Lighten, ColorDodge, ColorBurn, HardLight, SoftLight, Difference, Exclusion, Clear, Destination });
        $record!(CanvasPaint {
            mode: CanvasFillMode => "mode",
            brush: Brush => "brush",
            source: Image => "source",
            x: Length => "x",
            y: Length => "y",
            end_x: Length => "end-x",
            end_y: Length => "end-y",
            inner_radius: Length => "inner-radius",
            outer_radius: Length => "outer-radius",
            angle: f64 => "angle",
            pixels: TextureData2D => "pixels",
            hatch: CanvasHatch => "hatch",
        });
        $record!(CanvasLineDash {
            factor: f64 => "factor",
        });
        $variants!(CanvasFillMode { Regular, Conic, NoRepeat, RepeatX, RepeatY, Repeat, Linear, Radial, Brush });
        $variants!(CanvasLineCap { Butt, Round, Square });
        $variants!(CanvasLineJoin { Miter, Round, Bevel });
        $variants!(CanvasHatch { None, Solid, Horizontal, Vertical, Cross, ForwardDiagonal, BackwardDiagonal, DiagonalCross, Dense1, Dense2, Dense3, Dense4, Dense5, Dense6, Dense7 });
        $variants!(CanvasTextAlign { Left, Center, Right, Start, End });
        $variants!(CanvasTextBaseline { Top, Middle, Alphabetic, Bottom, Hanging });
        $variants!(CanvasFontStyle { Normal, Italic, Oblique });
        $variants!(CanvasFillRule { NonZero, EvenOdd });
        $record!(Joint2D {
            valid: bool => "valid",
            name: String => "name",
            parent: i64 => "parent",
            position: Point2D => "position",
            transform: Transform2D => "transform",
            skin: Transform2D => "skin",
        });
        $record!(JointRotation2D {
            bone: String => "bone",
            angle: f64 => "angle",
            weight: f64 => "weight",
        });
        $variants!(ActionBlend { Override, Additive, Blend });
        $variants!(TileLevelIssue { Valid, Empty, TooLarge, Shape, UnknownTile, Entrance, Exit, Unreachable });
        $record!(TileLevelDocument {
            issue: TileLevelIssue => "issue",
            level: TileLevel => "level",
        });
        $record!(TileStage {
            level: TileLevel => "level",
            markers: [TileStageMarker] => "markers",
        });
        $record!(TileStageDocument {
            issue: TileStageIssue => "issue",
            map_issue: TileLevelIssue => "map-issue",
            line: i64 => "line",
            stage: TileStage => "stage",
            layers: [TileStageLayer] => "layers",
        });
        $record!(DrawState {
            transform: Transform2D => "transform",
            opacity: f64 => "opacity",
            clip: CanvasClip => "clip",
            paths: [String] => "paths",
            blend: CanvasBlend => "blend",
        });
        $record!(BoundBone {
            bone: Bone2D => "bone",
            inverse: Transform2D => "inverse",
            masked: bool => "masked",
        });
        $record!(SkeletonBind {
            order: [i64] => "order",
            joints: [BoundBone] => "joints",
        });
        $record!(BoneSample {
            offset: Vector2D => "offset",
            angle: f64 => "angle",
            keyed: bool => "keyed",
        });
        $record!(BoneSamples {
            keys: [BoneSample] => "keys",
        });
        $record!(RootMotionPoseOverride3D {
            node: String => "node",
            translation: Vector3D => "translation",
            rotation: Quaternion3D => "rotation",
            scale: Vector3D => "scale",
        });
        $record!(JointPose3D {
            rig: String => "rig",
            joints: [RootMotionPoseOverride3D] => "joints",
        });
        $record!(InertialPose3D {
            valid: bool => "valid",
            active: bool => "active",
            pose: JointPose3D => "pose",
        });
        $record!(InertialPose2D {
            valid: bool => "valid",
            active: bool => "active",
            pose: BoneSamples => "pose",
        });
        $record!(PoseInput {
            bind: SkeletonBind => "bind",
            motion: BoneSamples => "motion",
            overlay: BoneSamples => "overlay",
            rotations: [JointRotation2D] => "rotations",
            weight: f64 => "weight",
            mode: ActionBlend => "mode",
        });
        $record!(PoseOutput {
            joints: [Joint2D] => "joints",
        });
        $record!(StageSettings {
            cells: i64 => "cells",
            markers: i64 => "markers",
            require_route: bool => "require-route",
        });
        $record!(TileStagePortal {
            found: bool => "found",
            source: TileStageMarker => "source",
            destination: TileStageMarker => "destination",
        });
        $record!(TurnSaveState {
            valid: bool => "valid",
            round: i64 => "round",
            active_id: String => "active-id",
            budget: i64 => "budget",
            remaining: i64 => "remaining",
            participants: [TurnSavedParticipant] => "participants",
        });
        $record!(PlatformTop2D {
            id: String => "id",
            previous: Point2D => "previous",
            position: Point2D => "position",
            width: Length => "width",
        });
        $record!(LadderRegion2D {
            id: String => "id",
            origin: Point2D => "origin",
            width: Length => "width",
            height: Length => "height",
        });
        $record!(PlatformInput2D {
            horizontal: f64 => "horizontal",
            vertical: f64 => "vertical",
            jump: bool => "jump",
            drop: bool => "drop",
        });
        $record!(MotorConfig {
            map_columns: i64 => "map-columns",
            tile_width: Length => "tile-width",
            tile_height: Length => "tile-height",
            blocking: [i64] => "blocking",
            one_way: [i64] => "one-way",
            rise_right: [i64] => "rise-right",
            rise_left: [i64] => "rise-left",
            moving_platforms: [PlatformTop2D] => "moving-platforms",
            inherit_platform_velocity: bool => "inherit-platform-velocity",
            ladders: [LadderRegion2D] => "ladders",
            climb_speed: Length => "climb-speed",
            body_width: Length => "body-width",
            body_height: Length => "body-height",
            speed: Length => "speed",
            step_height: Length => "step-height",
            gravity: Length => "gravity",
            jump_speed: Length => "jump-speed",
            jump_cut_factor: f64 => "jump-cut-factor",
            air_jumps: i64 => "air-jumps",
            air_jump_speed: Length => "air-jump-speed",
            jump_buffer_seconds: f64 => "jump-buffer-seconds",
            coyote_seconds: f64 => "coyote-seconds",
            wall_slide_speed: Length => "wall-slide-speed",
            wall_jump_speed: Length => "wall-jump-speed",
            wall_jump_lock_seconds: f64 => "wall-jump-lock-seconds",
            max_fall_speed: Length => "max-fall-speed",
            drop_speed: Length => "drop-speed",
        });
        $record!(MotorState {
            position: Point2D => "position",
            velocity: Vector2D => "velocity",
            ignored_platform_row: i64 => "ignored-platform-row",
            ignored_platform: String => "ignored-platform",
            supported_at: Point2D => "supported-at",
            platform_velocity: Vector2D => "platform-velocity",
            departure_velocity: Vector2D => "departure-velocity",
            ground_age: f64 => "ground-age",
            pending_jump_age: f64 => "pending-jump-age",
            pending_jump_window: f64 => "pending-jump-window",
            pending_jump_factor: f64 => "pending-jump-factor",
            jump_release_open: bool => "jump-release-open",
            air_jumps_used: i64 => "air-jumps-used",
            wall_kick: Length => "wall-kick",
            wall_lock: f64 => "wall-lock",
            ignored_ladder: String => "ignored-ladder",
            climbing_ladder: String => "climbing-ladder",
            supporting_platform: String => "supporting-platform",
            carried_motion: Vector2D => "carried-motion",
            hit_wall: bool => "hit-wall",
            hit_ceiling: bool => "hit-ceiling",
            wall_side: i64 => "wall-side",
            wall_sliding: bool => "wall-sliding",
            jump_count: i64 => "jump-count",
            air_jump_count: i64 => "air-jump-count",
        });
        $record!(MotorInput {
            seconds: f64 => "seconds",
            horizontal: f64 => "horizontal",
            vertical: f64 => "vertical",
            jump: bool => "jump",
            jump_released: bool => "jump-released",
        });
        $record!(MotorFrame {
            state: MotorState => "state",
            jumped: bool => "jumped",
            air: bool => "air",
            side: i64 => "side",
            landed: bool => "landed",
            cell: i64 => "cell",
        });
        $record!(TrialInput {
            start: Point2D => "start",
            goal: Point2D => "goal",
            climb: bool => "climb",
            drop: bool => "drop",
            jump: bool => "jump",
            second: i64 => "second",
            air_speed: Length => "air-speed",
            seconds: f64 => "seconds",
            ticks: i64 => "ticks",
        });
        $record!(TrialResult {
            arrival: i64 => "arrival",
            reached: bool => "reached",
        });
        $record!(AnimationState {
            id: String => "id",
            clip: String => "clip",
            looping: bool => "looping",
            rate: f64 => "rate",
        });
        $record!(AnimationTransition {
            from: String => "from",
            to: String => "to",
            on: AnimationTransitionOn => "on",
            enabled: bool => "enabled",
            priority: i64 => "priority",
            blend: f64 => "blend",
        });
        $record!(AnimationBlendPoint1D {
            threshold: f64 => "threshold",
            clip: String => "clip",
            cycle_seconds: f64 => "cycle-seconds",
        });
        $record!(AnimationBlendInterval1D {
            from: AnimationBlendPoint1D => "from",
            to: AnimationBlendPoint1D => "to",
            weight: f64 => "weight",
        });
        $record!(AnimationBlendSample1D {
            from_clip: String => "from-clip",
            to_clip: String => "to-clip",
            weight: f64 => "weight",
            phase: f64 => "phase",
            cycle_seconds: f64 => "cycle-seconds",
        });
        $record!(AnimationBlendTriangle2D {
            a: i64 => "a",
            b: i64 => "b",
            c: i64 => "c",
        });
        $record!(AnimationBlendSample2D {
            valid: bool => "valid",
            triangle: i64 => "triangle",
            x: f64 => "x",
            y: f64 => "y",
            clip_a: String => "clip-a",
            clip_b: String => "clip-b",
            clip_c: String => "clip-c",
            weight_a: f64 => "weight-a",
            weight_b: f64 => "weight-b",
            weight_c: f64 => "weight-c",
            dominant_clip: String => "dominant-clip",
            phase: f64 => "phase",
            cycle_seconds: f64 => "cycle-seconds",
        });
        $record!(BlendLine {
            points: [AnimationBlendPoint1D] => "points",
        });
        $record!(BlendPlane {
            points: [AnimationBlendPoint2D] => "points",
            triangles: [AnimationBlendTriangle2D] => "triangles",
        });
        $record!(GraphEdges {
            states: [AnimationState] => "states",
            edges: [AnimationTransition] => "edges",
            current: String => "current",
            on: AnimationTransitionOn => "on",
        });
        $record!(GraphChoice {
            index: i64 => "index",
            state: AnimationState => "state",
            priority: i64 => "priority",
            specific: bool => "specific",
            blend: f64 => "blend",
        });
        $record!(GraphOptions {
            choices: [GraphChoice] => "choices",
        });
        $variants!(CastGate { Ready, Disabled, CoolingDown, Empty, Insufficient });
        $record!(GameRoom {
            id: String => "id",
            title: String => "title",
        });
        $record!(GameRoomSnapshot {
            valid: bool => "valid",
            tokens: [String] => "tokens",
        });
        $record!(GameRoomEntry {
            room: String => "room",
            entrance: String => "entrance",
            saved: bool => "saved",
            tokens: [String] => "tokens",
        });
        $record!(GameRoomArchive {
            valid: bool => "valid",
            room: String => "room",
            entrance: String => "entrance",
            rooms: [GameSaveSection] => "rooms",
        });
        $record!(RoutedGamepad {
            id: String => "id",
            device: i64 => "device",
            slot: String => "slot",
            player: i64 => "player",
            buttons: i64 => "buttons",
            muted: i64 => "muted",
        });
        $record!(GamepadSnapshot {
            device: i64 => "device",
            connected: bool => "connected",
            left_stick: Vector3D => "left-stick",
            right_stick: Vector3D => "right-stick",
            buttons: i64 => "buttons",
            left_trigger: f64 => "left-trigger",
            right_trigger: f64 => "right-trigger",
        });
        $variants!(GridTurnPlanKind { Wait, Move, AtGoal });
        $record!(GridTurnGoal {
            id: String => "id",
            cell: i64 => "cell",
            priority: i64 => "priority",
            arrival_cost: i64 => "arrival-cost",
        });
        $record!(GridTurnPlan {
            kind: GridTurnPlanKind => "kind",
            goal: GridTurnGoal => "goal",
            destination: i64 => "destination",
            path: [i64] => "path",
            movement_cost: i64 => "movement-cost",
            ready_to_act: bool => "ready-to-act",
        });
        $record!(GridTurnStage {
            issue: GridTurnStageIssue => "issue",
            line: i64 => "line",
            columns: i64 => "columns",
            rows: i64 => "rows",
            tiles: [i64] => "tiles",
            costs: [i64] => "costs",
            pilot: i64 => "pilot",
            scout: i64 => "scout",
            signal: i64 => "signal",
            gate: i64 => "gate",
            switch_cell: i64 => "switch-cell",
        });
        $variants!(GridTurnStageIssue { Valid, InvalidStage, ScoutSpawn, Gate, DuplicateCell, Cost, Unreachable });
        $record!(RoomSwitch {
            source: String => "source",
            target: String => "target",
            entrance: String => "entrance",
            departure: GameRoomSnapshot => "departure",
            incoming: GameRoomArchive => "incoming",
            cached: [GameSaveSection] => "cached",
        });
        $record!(RoomWrite {
            entry: GameRoomEntry => "entry",
            rooms: [GameSaveSection] => "rooms",
        });
        $record!(RoomList {
            rooms: [GameRoom] => "rooms",
        });
        $variants!(PadRouteOp { Assign, Release, Submit });
        $record!(PadRoute {
            op: PadRouteOp => "op",
            device: i64 => "device",
            player: i64 => "player",
            limit: i64 => "limit",
            join: i64 => "join",
            snapshot: GamepadSnapshot => "snapshot",
        });
        $record!(PadUpdate {
            accepted: bool => "accepted",
            changed: bool => "changed",
            devices: [RoutedGamepad] => "devices",
            disconnect: i64 => "disconnect",
            device: i64 => "device",
            deliver: i64 => "deliver",
            output: GamepadSnapshot => "output",
        });
        $record!(TurnMap {
            start: i64 => "start",
            points: i64 => "points",
            columns: i64 => "columns",
            blocking: [i64] => "blocking",
            goals: [GridTurnGoal] => "goals",
        });
        $record!(SavedBoard {
            valid: bool => "valid",
            pilot: i64 => "pilot",
            scout: i64 => "scout",
            winner: String => "winner",
            fog: bool => "fog",
            view: bool => "view",
            last: i64 => "last",
            open: bool => "open",
        });
        $record!(ProjectileLaunch {
            source: String => "source",
            target: String => "target",
            origin: Point3D => "origin",
            speed: f64 => "speed",
            impact_radius: f64 => "impact-radius",
            lifetime: f64 => "lifetime",
            damage: i64 => "damage",
            mode: DamageMode => "mode",
        });
        $record!(GameProjectile {
            id: String => "id",
            launch: ProjectileLaunch => "launch",
            position: Point3D => "position",
            target_position: Point3D => "target-position",
            remaining: f64 => "remaining",
        });
        $record!(ParticleStyle2D {
            amount: i64 => "amount",
            lifetime: f64 => "lifetime",
            lifetime_variation: f64 => "lifetime-variation",
            direction: f64 => "direction",
            spread: f64 => "spread",
            speed_min: Length => "speed-min",
            speed_max: Length => "speed-max",
            acceleration: Vector2D => "acceleration",
            start_size: Length => "start-size",
            end_size: Length => "end-size",
            tint: Color => "tint",
        });
        $record!(ParticleBirth2D {
            born: f64 => "born",
            variation: f64 => "variation",
            lifetime: f64 => "lifetime",
            position: Point2D => "position",
            velocity: Vector2D => "velocity",
            acceleration: Vector2D => "acceleration",
            start_size: Length => "start-size",
            end_size: Length => "end-size",
            tint: Color => "tint",
        });
        $record!(ParticlePath2D {
            spacing: Length => "spacing",
            teleport: Length => "teleport",
            inheritance: f64 => "inheritance",
        });
        $record!(ParticleWindow {
            at: Point2D => "at",
            style: ParticleStyle2D => "style",
            count: i64 => "count",
            rate: f64 => "rate",
            tail: f64 => "tail",
            seed: i64 => "seed",
            limit: i64 => "limit",
        });
        $record!(ParticleChange {
            removed: [i64] => "removed",
            born: [ParticleBirth2D] => "born",
            sequence: i64 => "sequence",
            remainder: f64 => "remainder",
            time: f64 => "time",
            size: i64 => "size",
        });
        $record!(ParticleCommand {
            advance: bool => "advance",
            seconds: f64 => "seconds",
            window: ParticleWindow => "window",
        });
        $record!(FlightSegment {
            valid: bool => "valid",
            end: Point3D => "end",
            goal: Point3D => "goal",
            duration: f64 => "duration",
            travel: f64 => "travel",
            impact: bool => "impact",
        });
        $record!(FlightUpdate {
            projectile: GameProjectile => "projectile",
            blocked: bool => "blocked",
            ended: bool => "ended",
        });
        $record!(FlightArc {
            delta: Vector3D => "delta",
            distance: f64 => "distance",
            velocity: Vector3D => "velocity",
        });
        $record!(Travel3D {
            valid: bool => "valid",
            arrived: bool => "arrived",
            position: Point3D => "position",
            velocity: Vector3D => "velocity",
        });
        $record!(PlatformLiftTrip2D {
            id: String => "id",
            departure: Point2D => "departure",
            arrival: Point2D => "arrival",
            width: Length => "width",
            board_ticks: i64 => "board-ticks",
            travel_ticks: i64 => "travel-ticks",
        });
        $record!(PlatformLiftFrame2D {
            platform: Point2D => "platform",
            horizontal: f64 => "horizontal",
            riding: bool => "riding",
        });
        $variants!(PlatformPortalState2D { Idle, Crossing, Landing, Arrived, Failed });
        $record!(PortalMouth2D {
            center: Point2D => "center",
            angle: f64 => "angle",
            aperture: Length => "aperture",
        });
        $record!(PortalMouth3D {
            center: Point3D => "center",
            orientation: Quaternion3D => "orientation",
            width: f64 => "width",
            height: f64 => "height",
        });
        $record!(PortalPassage3D {
            transit: PortalTransit => "transit",
            arrival: Point3D => "arrival",
            destination: Point3D => "destination",
            rotation: Quaternion3D => "rotation",
        });
        $variants!(PortalTransit { NoCrossing, Forward, Reverse, Rejected });
        $record!(PlatformPortalTrip2D {
            link: PlatformPortalLink2D => "link",
            reversed: bool => "reversed",
        });
        $record!(PlatformPortalLink2D {
            id: String => "id",
            from: Point2D => "from",
            to: Point2D => "to",
            entrance: PortalMouth2D => "entrance",
            exit: PortalMouth2D => "exit",
            aperture_margin: Length => "aperture-margin",
            exit_offset: Length => "exit-offset",
            enabled: bool => "enabled",
            two_way: bool => "two-way",
        });
        $record!(LiftOutcome {
            board: i64 => "board",
            total: i64 => "total",
        });
        $record!(LiftTrial {
            start: Point2D => "start",
            goal: Point2D => "goal",
            trip: PlatformLiftTrip2D => "trip",
            ticks: i64 => "ticks",
            seconds: f64 => "seconds",
        });
        $record!(PortalSettings {
            entrance: PortalMouth3D => "entrance",
            exit: PortalMouth3D => "exit",
            enabled: bool => "enabled",
            two_way: bool => "two-way",
            margin: f64 => "margin",
            offset: f64 => "offset",
        });
        $record!(PortalProgress {
            before: Point2D => "before",
            position: Point2D => "position",
            goal: Point2D => "goal",
            grounded: bool => "grounded",
            ticks: i64 => "ticks",
            limit: i64 => "limit",
            transit: PortalTransit => "transit",
            state: PlatformPortalState2D => "state",
        });
        $record!(PortalStart {
            trip: PlatformPortalTrip2D => "trip",
            position: Point2D => "position",
            grounded: bool => "grounded",
            speed: Length => "speed",
            seconds: f64 => "seconds",
            ticks: i64 => "ticks",
        });
        $record!(PortalTrial {
            trip: PlatformPortalTrip2D => "trip",
            seconds: f64 => "seconds",
            ticks: i64 => "ticks",
        });
        $record!(TeleportPlan {
            arrival: Point2D => "arrival",
            destination: Point2D => "destination",
            velocity: Vector2D => "velocity",
        });
        $record!(PlanarCrowdMove {
            id: String => "id",
            velocity: Vector3D => "velocity",
            diverted: bool => "diverted",
        });
        $record!(CrowdInput {
            actors: [PlanarCrowdActor] => "actors",
            seconds: f64 => "seconds",
            margin: f64 => "margin",
            lookahead: f64 => "lookahead",
        });
        $record!(CrowdProbe {
            index: i64 => "index",
            velocity: Vector3D => "velocity",
        });
        $record!(CrowdResult {
            moves: [PlanarCrowdMove] => "moves",
        });
        $record!(BehaviorNode {
            id: String => "id",
            depth: i64 => "depth",
            kind: BehaviorNodeKind => "kind",
        });
        $variants!(BehaviorStatus { Failure, Running, Success });
        $variants!(BehaviorIssue { Valid, Empty, InvalidRoot, DuplicateId, InvalidDepth, InvalidChildren, MissingArgument });
        $record!(BehaviorDefinition {
            nodes: [BehaviorNode] => "nodes",
        });
        $record!(BehaviorProbe {
            done: bool => "done",
            index: i64 => "index",
            status: BehaviorStatus => "status",
        });
        $variants!(CircuitBuild { Applied, Size, DuplicateId, InvalidRule, InvalidLink, Cycle });
        $record!(CircuitNode {
            id: String => "id",
            rule: CircuitRule => "rule",
            inputs: [String] => "inputs",
        });
        $record!(CircuitSignal {
            id: String => "id",
            active: bool => "active",
        });
        $record!(CircuitStep {
            accepted: bool => "accepted",
            edges: [CircuitSignal] => "edges",
        });
        $record!(CircuitSetup {
            nodes: [CircuitNode] => "nodes",
        });
        $record!(CircuitReadings {
            inputs: [CircuitSignal] => "inputs",
        });
        $record!(CircuitBatch {
            step: CircuitStep => "step",
            indices: [i64] => "indices",
            tick: i64 => "tick",
        });
        $record!(TileSightSource2D {
            position: Point2D => "position",
            radius: Length => "radius",
        });
        $variants!(GridBuildResult { Placed, Invalid, Duplicate, Occupied, Unreachable });
        $record!(GridBuilding {
            id: String => "id",
            cell: i64 => "cell",
            width: i64 => "width",
            height: i64 => "height",
        });
        $record!(GridRoute {
            start: i64 => "start",
            goal: i64 => "goal",
        });
        $record!(VisionMap {
            key: String => "key",
            size: i64 => "size",
            columns: i64 => "columns",
        });
        $record!(VisionInput {
            map: VisionMap => "map",
            width: Length => "width",
            height: Length => "height",
            blocking: [i64] => "blocking",
            sources: [TileSightSource2D] => "sources",
        });
        $record!(RouteList {
            routes: [GridRoute] => "routes",
        });
        $record!(StageActorCell {
            id: String => "id",
            cell: i64 => "cell",
        });
        $record!(StageObjectEvent {
            kind: StageObjectEventKind => "kind",
            actor: String => "actor",
            marker: TileStageMarker => "marker",
        });
        $variants!(StageObjectEventKind { Entered, Exited, PickedUp, CheckpointReached, SwitchReached });
        $variants!(TriggerZoneEventKind { Entered, Exited, Pulse });
        $record!(TriggerZoneEvent {
            sensor: i64 => "sensor",
            step: i64 => "step",
            kind: TriggerZoneEventKind => "kind",
            occupant: TriggerZoneOccupant => "occupant",
        });
        $record!(TriggerZoneTarget {
            id: String => "id",
            body: i64 => "body",
        });
        $record!(TriggerZoneOccupant {
            target: TriggerZoneTarget => "target",
            dwell_ticks: i64 => "dwell-ticks",
        });
        $record!(StageScan {
            markers: [TileStageMarker] => "markers",
            actors: [StageActorCell] => "actors",
        });
        $record!(StageBatch {
            inside: i64 => "inside",
            triggers: [StageObjectEvent] => "triggers",
            pickups: [StageObjectEvent] => "pickups",
            activations: [StageObjectEvent] => "activations",
        });
        $record!(ZoneScan {
            sensor: i64 => "sensor",
            step: i64 => "step",
            delay: i64 => "delay",
            repeat: i64 => "repeat",
            same: bool => "same",
            enabled: bool => "enabled",
            targets: [TriggerZoneTarget] => "targets",
        });
        $record!(ZoneBatch {
            valid: bool => "valid",
            occupants: [TriggerZoneOccupant] => "occupants",
            events: [TriggerZoneEvent] => "events",
        });
        $record!(ImpactEvent {
            receiver: i64 => "receiver",
            step: i64 => "step",
            contact: PhysicsContact3D => "contact",
        });
        $record!(ImpactInput {
            step: i64 => "step",
            receiver: i64 => "receiver",
            threshold: f64 => "threshold",
            release: f64 => "release",
            quiet: i64 => "quiet",
            accepted: [ImpactEvent] => "accepted",
        });
        $record!(ImpactBatch {
            latched: i64 => "latched",
            events: [ImpactEvent] => "events",
        });
        $variants!(TrackCurve { Hold, Linear, Smooth, Cubic });
        $record!(CurveKey {
            time: f64 => "time",
            value: f64 => "value",
            curve: TrackCurve => "curve",
            incoming: f64 => "incoming",
            outgoing: f64 => "outgoing",
        });
        $record!(AnimationCue {
            time: f64 => "time",
            name: String => "name",
        });
        $record!(ClipChannel {
            name: String => "name",
            keys: [CurveKey] => "keys",
        });
        $record!(AnimationClip {
            name: String => "name",
            duration: f64 => "duration",
            channels: [ClipChannel] => "channels",
            cues: [AnimationCue] => "cues",
        });
        $record!(ClipSegment {
            clip: String => "clip",
            from: f64 => "from",
            to: f64 => "to",
            speed: f64 => "speed",
            overlap: f64 => "overlap",
        });
        $variants!(ClipStatus { Ready, Empty, InvalidClip, DuplicateClip, InvalidChannel, InvalidCue, MissingClip, InvalidTrim, InvalidSpeed, InvalidOverlap, InvalidRate });
        $record!(ClipSpan {
            index: i64 => "index",
            source: i64 => "source",
            start: f64 => "start",
            end: f64 => "end",
            segment: ClipSegment => "segment",
        });
        $record!(ClipEvent {
            segment: i64 => "segment",
            clip: String => "clip",
            name: String => "name",
            reversed: bool => "reversed",
        });
        $record!(ClipSchedule {
            status: ClipStatus => "status",
            row: i64 => "row",
            duration: f64 => "duration",
            spans: [ClipSpan] => "spans",
            cues: [AnimationCue] => "cues",
            events: [ClipEvent] => "events",
        });
        $record!(ClipLibrary {
            clips: [AnimationClip] => "clips",
            segments: [ClipSegment] => "segments",
        });
        $record!(ClipMix {
            blend: bool => "blend",
            weight: f64 => "weight",
            current: f64 => "current",
            previous: f64 => "previous",
        });
        $record!(TrackKeys {
            keys: [CurveKey] => "keys",
        });
        $variants!(CanvasShape { Rectangle, Ellipse, Line, Path, Text, Image, Pixels, Bitmap, StrokePath, StrokeText });
        $record!(CanvasDash {
            length: Length => "length",
        });
        $record!(CanvasSourceRegion {
            enabled: bool => "enabled",
            x: f64 => "x",
            y: f64 => "y",
            width: f64 => "width",
            height: f64 => "height",
        });
        $record!(CanvasCommand {
            shape: CanvasShape => "shape",
            x: Length => "x",
            y: Length => "y",
            width: Length => "width",
            height: Length => "height",
            end_x: Length => "end-x",
            end_y: Length => "end-y",
            radius: Length => "radius",
            fill: Brush => "fill",
            stroke: Brush => "stroke",
            stroke_width: Length => "stroke-width",
            fill_paint: CanvasPaint => "fill-paint",
            stroke_paint: CanvasPaint => "stroke-paint",
            line_cap: CanvasLineCap => "line-cap",
            line_join: CanvasLineJoin => "line-join",
            miter_limit: f64 => "miter-limit",
            dashes: [i64] => "dashes",
            dash_lengths: [CanvasDash] => "dash-lengths",
            dash_offset: Length => "dash-offset",
            even_odd: bool => "even-odd",
            path: String => "path",
            path_in_canvas_space: bool => "path-in-canvas-space",
            text: String => "text",
            text_color: Color => "text-color",
            font_size: Length => "font-size",
            font_family: String => "font-family",
            font_weight: i64 => "font-weight",
            font_italic: bool => "font-italic",
            font_small_caps: bool => "font-small-caps",
            font_oblique: bool => "font-oblique",
            text_align: CanvasTextAlign => "text-align",
            text_baseline: CanvasTextBaseline => "text-baseline",
            text_outline_color: Color => "text-outline-color",
            source: Image => "source",
            texture_input: String => "texture-input",
            source_region: CanvasImageRegion => "source-region",
            sampling: ImageRendering => "sampling",
            natural_image_size: bool => "natural-image-size",
            source_sample: CanvasSourceRegion => "source-sample",
            pixel_data: TextureData2D => "pixel-data",
            pixel_region: bool => "pixel-region",
            transform: Transform2D => "transform",
            opacity: f64 => "opacity",
            clip: CanvasClip => "clip",
            clip_paths: [String] => "clip-paths",
            blend: CanvasBlend => "blend",
            shadow_color: Color => "shadow-color",
            shadow_blur: Length => "shadow-blur",
            shadow_x: Length => "shadow-x",
            shadow_y: Length => "shadow-y",
            viewport_write_owner: String => "viewport-write-owner",
        });
        $record!(CanvasBuffer {
            commands: [CanvasCommand] => "commands",
        });
        $record!(MeshFace3D {
            a : Point3D => "a",
            b : Point3D => "b",
            c : Point3D => "c",
            normal : Vector3D => "normal",
            normal_squared : f64 => "normal-squared",
            walkable : bool => "walkable",
            lower : Point3D => "lower",
            upper : Point3D => "upper",
        });
        $record!(MeshObstacleBox3D {
            center : Point3D => "center",
            half : Vector3D => "half",
        });
        $record!(AnimationBlendPoint2D {
            x : f64 => "x",
            y : f64 => "y",
            clip : String => "clip",
            cycle_seconds : f64 => "cycle-seconds",
        });
        $record!(BlendFace {
            a : AnimationBlendPoint2D => "a",
            b : AnimationBlendPoint2D => "b",
            c : AnimationBlendPoint2D => "c",
            determinant : f64 => "determinant",
        });
        $record!(BlendProjection {
            a : f64 => "a",
            b : f64 => "b",
            c : f64 => "c",
            distance : f64 => "distance",
        });
        $record!(ChartAxis3D {
            title : String => "title",
            minimum : f64 => "minimum",
            maximum : f64 => "maximum",
            segments : i64 => "segments",
            labels : [String] => "labels",
        });
    };
}
