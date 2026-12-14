//! The same schema constructs Rust records, verifies imported XR shapes and
//! emits checked conversions for both backends. Tuple variants use field _0.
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
        $payload!(GameCommandValue { None, Index(i64), Text(String), At2D(Point2D), At3D(Point3D) });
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
        $payload!(CheckpointSpawn { Unset, At2D(Point2D), At3D(Point3D) });
        $payload!(CheckpointValue { Missing, Flag(bool), Count(i64), Number(f64), Text(String), Position2D(Point2D), Position3D(Point3D) });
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
