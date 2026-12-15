import base64
import runpy
import struct
import sys
import tempfile
import threading
import unittest
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import xrack
from xrack.stubgen import generate

HOST_VALUES_UI = """
export struct SearchRow { label: string, color: color, direction: LayoutDirection }
struct BoxActor {
    id: string, mesh: string, x: float, y: float, z: float,
    scale-x: float, scale-y: float, scale-z: float, yaw: float, pitch: float, roll: float,
    color: color, trigger: bool,
}

export component HostValues inherits Window {
    in-out property <color> ink: #123456;
    in-out property <brush> fill: #234567;
    in-out property <length> offset: 12px;
    in-out property <point3d> world: Point3D.new(1, 2, 0);
    in-out property <bounds2d> screen-box;
    in-out property <viewray3d> cursor-ray;
    out property <projectedpoint3d> projection <- Scene3D.project(
        0, 0, 8, Point2D.new(200px, 200px), root.world);
    property <[BoxActor]> scene: [BoxActor {
        id: "cube", mesh: "primitive:box", x: 0, y: 0, z: 0,
        scale-x: 1, scale-y: 1, scale-z: 1, yaw: 0, pitch: 0, roll: 0,
        color: #ffffff, trigger: false,
    }];
    out property <hit3d> hit <- Scene3D.ray-hit(
        root.scene, Point3D.new(0, 0, 3), Vector3D.new(0, 0, -2), 5);
    out property <[hit3d]> hits <- Scene3D.ray-hit-all(
        root.scene, Point3D.new(0, 0, 3), Vector3D.new(0, 0, -2), 5);
    property <[BoxActor]> zones: [BoxActor {
        id: "zone", mesh: "primitive:box", x: 0, y: 0, z: 0,
        scale-x: 1, scale-y: 1, scale-z: 1, yaw: 0, pitch: 0, roll: 0,
        color: #ffffff, trigger: true,
    }];
    out property <[hit3d]> crossings <- Scene3D.capsule-trigger-crossings(
        root.zones, Point3D.new(-2, 0, 0), Point3D.new(2, 0, 0), 0.25, 0.5);
    out property <walkresult3d> movement <- Scene3D.capsule-walk-result(
        root.zones, Point3D.new(-2, 0, 0), Vector3D.new(4, 0, 0), 0.25, 0.5, 0, 0, 45);
    out property <walkresult3d> collision <- Scene3D.capsule-walk-with-contacts(
        root.scene, Point3D.new(-2, 0, 0), Vector3D.new(2, 0, 0), 0.25, 0.5, 0, 0, 45);
    out property <walkresult3d> standing <- Scene3D.capsule-walk-with-contacts(
        root.scene, Point3D.new(0, 1, 0), Vector3D.new(0, 0, 0), 0.25, 0.5, 0, 0, 45);
    in-out property <walkresult3d> saved-movement;
    in-out property <[hit3d]> saved-hits: [];
    in-out property <LayoutDirection> direction: LayoutDirection.left-to-right;
    in-out property <ButtonDisplay> presentation;
    in-out property <InputType> input-mode: InputType.email;
    in-out property <InputPurpose> input-hint: InputPurpose.username;
    in-out property <KeyboardCapitalization> keyboard-case: KeyboardCapitalization.words;
    in-out property <ReturnKey> enter-action: ReturnKey.next;
    in-out property <AccessibleLive> status-priority: AccessibleLive.polite;
    in-out property <SceneToneMap> tone;
    in-out property <Date> date;
    in-out property <Time> time;
    in-out property <Font> font;
    in-out property <styled-text> label: @markdown("**XRack**");
    in-out property <image> icon: @image-url("");
    in-out property <texturedata2d> pixel-data;
    in-out property <texturedata3d> volume-data;
    in-out property <[SearchRow]> rows: [];
    in-out property <[TouchPoint]> contacts;
    in-out property <[string]> names: ["one"];
    out property <int> count <- Model.count(root.names);
    callback inspect-key(KeyEvent) -> EventResult;
    callback recolor(color) -> color;
    callback reflect-hits([hit3d]) -> [hit3d];
}
"""


class BindingTest(unittest.TestCase):
    def setUp(self) -> None:
        self.program = xrack.load_file(sys.argv[1])
        self.ui = self.program.create("AsyncDemo")

    def test_typed_signals_have_independent_lifetimes(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            source = Path(directory) / "arena.xr"
            source.write_text(
                """export struct Hit { amount: int }
                export component Arena inherits Window {
                    signal damaged(report: Hit);
                    public function hit(n: int) { root.damaged.emit(Hit { amount: n }); }
                }""",
                encoding="utf-8",
            )
            result, _ = generate(source, Path(directory) / "arena.py")
            arena = runpy.run_path(str(result))["Arena"]()
            self.assertFalse(hasattr(arena, "on_hit"))
            self.assertFalse(hasattr(arena, "damaged"))
            hits: list[int] = []
            first = arena.connect_damaged(lambda report: hits.append(report.amount))
            with arena.connect_damaged(lambda report: hits.append(-report.amount)):
                arena.hit(4)
            arena.hit(3)
            self.assertTrue(first.is_connected())
            first.disconnect()
            first.disconnect()
            arena.hit(2)
            self.assertFalse(first.is_connected())
            self.assertEqual(hits, [4, -4, 3])
            with self.assertRaises(RuntimeError):
                arena.connect("hit", lambda: None)

    def test_load_properties_and_callback_round_trip(self) -> None:
        self.assertEqual(self.program.components(), ["AsyncDemo"])
        self.ui.set("query", "汉字")
        self.ui.on("search", lambda query: self.ui.set("results", [query]))
        self.ui.invoke("search", self.ui.get("query"))
        self.assertEqual(self.ui.get("results"), ["汉字"])
        self.assertEqual(self.program.create("AsyncDemo").get("results"), [])
        with self.assertRaises(TypeError):
            self.ui.set("selection", True)
        with self.assertRaises(TypeError):
            self.ui.invoke("search")
        with self.assertRaises(ValueError):
            self.program.create("Missing")

    def test_migrated_sdk_modules_and_reactive_output(self) -> None:
        source = """
            import { GameMaze } from "xrack/ui/tile_level.xr";
            import { ChunkWorldSaveCodec } from "xrack/ui/chunk_stream.xr";
            export component Probe inherits Window {
                in-out property <int> count: 9;
                out property <int> initial: root.count * 2;
                out property <int> doubled <- root.count * 2;
                maze := GameMaze {}
                store := ChunkWorldSaveCodec {}
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            app = Path(temporary) / "modules.xr"
            app.write_text(source, encoding="utf-8")
            ui = xrack.load_file(app).create("Probe")
            self.assertEqual(ui.get("initial"), 18)
            self.assertEqual(ui.get("doubled"), 18)
            ui.set("count", 15)
            self.assertEqual(ui.get("initial"), 18)
            self.assertEqual(ui.get("doubled"), 30)

    def test_packaged_chart_and_canvas_modules(self) -> None:
        source = """
            import { AnimationPlayer3D } from "xrack/ui/animation3d.xr";
            import { Canvas, Canvas2D, CanvasCommand } from "xrack/ui/canvas.xr";
            import { BarGroup, BarValue, DonutChart, PieValue, StackedBarChart } from "xrack/ui/charts.xr";
            import { Surface3D, SurfacePoint3D, SurfaceSeries3D } from "xrack/ui/charts3d.xr";
            import { SceneMeasure3D } from "xrack/ui/measure3d.xr";
            import { SceneMinimap3D } from "xrack/ui/minimap3d.xr";
            import { PdfView } from "xrack/ui/pdf.xr";
            import { RemoteImage } from "xrack/ui/remote_image.xr";

            export component Dashboard inherits Window {
                in-out property <float> online: 40;
                out property <float> total <- Model.sum-prefix([
                    BarValue { name: "Online", value: root.online, color: #2563eb },
                    BarValue { name: "Store", value: 20, color: #0d9488 },
                ], "value", 2, 1);
                private property <CanvasCommand> bar <- Canvas2D.rectangle(0px, 0px, 20px, 4px, #0d9488);
                out property <length> bar-width <- root.bar.width;
                Canvas { commands: [root.bar]; }
                StackedBarChart {
                    groups <- [BarGroup { name: "Orders", values: [
                        BarValue { name: "Online", value: root.online, color: #2563eb },
                        BarValue { name: "Store", value: 20, color: #0d9488 },
                    ] }];
                }
                DonutChart {
                    weights <- [PieValue { name: "Online", value: root.online, color: #2563eb }];
                }
                AnimationPlayer3D {}
                ruler := SceneMeasure3D {}
                out property <float> distance <- ruler.total-distance;
                out property <float> angle <- ruler.last-angle;
                callback measure() => {
                    ruler.add-point(Point3D.new(0, 0, 0));
                    ruler.add-point(Point3D.new(3, 0, 0));
                    ruler.add-point(Point3D.new(3, 4, 0));
                }
                SceneMinimap3D {}
                PdfView {}
                RemoteImage {}
                Surface3D {
                    series: [SurfaceSeries3D { id: "samples", name: "Samples", color: #2563eb,
                        columns: 2, points: [
                            SurfacePoint3D { position: Point3D.new(0, 0, 0) },
                            SurfacePoint3D { position: Point3D.new(1, 0, 0) },
                            SurfacePoint3D { position: Point3D.new(0, 1, 1) },
                            SurfacePoint3D { position: Point3D.new(1, 1, 1) },
                        ],
                    }];
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            app = directory / "dashboard.xr"
            app.write_text(source, encoding="utf-8")
            ui = xrack.load_file(app).create("Dashboard")
            self.assertEqual(ui.get("bar-width"), xrack.Length(20))
            self.assertEqual(ui.get("total"), 60.0)
            ui.set("online", 55.0)
            self.assertEqual(ui.get("total"), 75.0)
            ui.invoke("measure")
            self.assertEqual(ui.get("distance"), 7.0)
            self.assertEqual(ui.get("angle"), 90.0)

    def test_character_carried_motion_reports_actual_batch_displacement(self) -> None:
        world = xrack.PhysicsWorld3D(xrack.Vector3D(0, -9.81, 0), 0.016)
        platform = world.add_box(xrack.Point3D(0, -0.2, 0), xrack.Vector3D(3.2, 0.4, 2), 1, 0.5, 0)
        self.assertTrue(world.set_kinematic(platform, True))
        rider = world.add_character(xrack.Point3D(0.55, 0.606, 0), 0.2, 0.8)
        self.assertGreater(rider, 0)
        for _ in range(10):
            self.assertTrue(world.step())
        self.assertTrue(
            world.set_kinematic_target(
                platform, xrack.Point3D(0.2, -0.2, 0), xrack.Vector3D(90, 0, 0)
            )
        )
        self.assertEqual(world.advance(0.032, 2), 2)
        carried = world.character_carried_motion(rider)
        self.assertAlmostEqual(carried.x, -0.35, places=5)
        self.assertAlmostEqual(carried.z, -0.55, places=5)

    def test_packaged_character_gait_subtracts_platform_carry(self) -> None:
        source = """
            import { CharacterGait2D } from "xrack/ui/biped_gait.xr";

            export component Walker inherits Window {
                private property <length> position-x: 0px;
                in property <bool> locomoting: true;
                gait := CharacterGait2D {
                    anchor <- Point2D.new(root.position-x, 0px);
                    locomoting <- root.locomoting;
                }
                out property <float> phase <- gait.phase;
                callback reset() => { gait.reset(true); }
                callback travel(distance: length, carried: length) => {
                    root.position-x += distance;
                    gait.observe(true, Vector2D.new(carried, 0px));
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            app = Path(temporary) / "walker.xr"
            app.write_text(source, encoding="utf-8")
            ui = xrack.load_file(app).create("Walker")
            ui.invoke("reset")
            ui.invoke("travel", xrack.Length(10), xrack.Length(10))
            self.assertEqual(ui.get("phase"), 0.0)
            ui.invoke("travel", xrack.Length(8), xrack.Length(0))
            self.assertAlmostEqual(ui.get("phase"), 0.1)
            ui.set("locomoting", False)
            ui.invoke("travel", xrack.Length(8), xrack.Length(0))
            self.assertEqual(ui.get("phase"), 0.0)

    def test_packaged_race_ghost_replays_the_finished_pose(self) -> None:
        source = """
            import { RaceSplit } from "xrack/ui/race_course.xr";
            import { RaceGhost2D, RaceGhostPose2D, RaceGhostArchiveCodec } from "xrack/ui/race_ghost.xr";

            export component Sprint inherits Window {
                out property <float> position-x <- ghost.pose.position.x / 1px;
                out property <float> best-time <- ghost.best-time;
                ghost := RaceGhost2D {}
                archive := RaceGhostArchiveCodec {}
                callback save() -> [string] => { archive.encode("sprint/v1", ghost.snapshot()) }
                callback opened(tokens: [string]) -> bool => {
                    let decoded = archive.decode("sprint/v1", tokens);
                    decoded.valid && ghost.restore(decoded.recording) && ghost.seek(0.4)
                }
                callback run() -> bool => {
                    ghost.begin(RaceGhostPose2D { position: Point2D.new(0px, 0px), angle: 0 })
                        && ghost.capture(1, RaceGhostPose2D { position: Point2D.new(100px, 0px), angle: 90 }, false)
                        && ghost.mark(RaceSplit { gate: "Finish", lap: 1, elapsed: 0.8, lap-time: 0.8,
                            lap-ended: true, finished: true })
                        && ghost.seek(0.4)
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            app = Path(temporary) / "sprint-ghost.xr"
            app.write_text(source, encoding="utf-8")
            ui = xrack.load_file(app).create("Sprint")
            self.assertTrue(ui.invoke("run"))
            self.assertAlmostEqual(ui.get("position-x"), 40.0)
            self.assertEqual(ui.get("best-time"), 0.8)
            tokens = ui.invoke("save")
            restored = xrack.load_file(app).create("Sprint")
            self.assertTrue(restored.invoke("opened", tokens))
            self.assertAlmostEqual(restored.get("position-x"), 40.0)
            self.assertEqual(restored.get("best-time"), 0.8)

    def test_packaged_state_machine_expires_the_parent_across_child_changes(self) -> None:
        source: str = """
            import { GameState, GameStateMachine, GameTransition, StateMachineCodec, StateTrigger } from "xrack/ui/state_machine.xr";
            export component Gate inherits Window {
                out property <string> phase <- fsm.current;
                out property <int> ticket <- fsm.ticket;
                archive := StateMachineCodec {}
                callback save() -> [string] => { archive.encode("gate/v1", fsm.snapshot()) }
                callback load(tokens: [string]) -> bool => { fsm.restore(archive.decode("gate/v1", tokens)) }
                fsm := GameStateMachine {
                    states: [
                        GameState { id: "run", parent: "", initial: "wait" },
                        GameState { id: "wait", parent: "run", initial: "" },
                        GameState { id: "ready", parent: "run", initial: "" },
                        GameState { id: "end", parent: "", initial: "" },
                    ];
                    transitions: [
                        GameTransition { from: "wait", to: "ready", on: StateTrigger::Event("go"), guard: "", priority: 0 },
                        GameTransition { from: "run", to: "end", on: StateTrigger::After(2), guard: "", priority: 0 },
                    ];
                }
                callback begin() -> bool => { fsm.start("run") }
                callback advance() -> bool => { fsm.step() }
                callback signal(ticket: int) -> bool => { fsm.send-if(ticket, "go") }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            app: Path = Path(temporary) / "gate.xr"
            app.write_text(source, encoding="utf-8")
            ui: xrack.Component = xrack.load_file(app).create("Gate")
            self.assertTrue(ui.invoke("begin"))
            self.assertTrue(ui.invoke("advance"))
            self.assertFalse(ui.invoke("signal", 0))
            self.assertTrue(ui.invoke("signal", ui.get("ticket")))
            self.assertEqual(ui.get("phase"), "ready")
            tokens = ui.invoke("save")
            restored: xrack.Component = xrack.load_file(app).create("Gate")
            self.assertTrue(restored.invoke("load", tokens))
            self.assertNotEqual(restored.get("ticket"), ui.get("ticket"))
            self.assertEqual(restored.get("phase"), "ready")
            self.assertTrue(restored.invoke("advance"))
            self.assertEqual(restored.get("phase"), "end")
            self.assertTrue(ui.invoke("advance"))
            self.assertEqual(ui.get("phase"), "end")

    def test_packaged_marked_chain_waits_for_a_clip_marker(self) -> None:
        source = """
            import { AttackAction, AttackMarkerTrack } from "xrack/ui/attack.xr";
            import { AttackChainMarkedMove, AttackChainMarkerLink, GameAttackChain } from "xrack/ui/attack_chain.xr";
            import { DamageMode } from "xrack/ui/health.xr";

            export component MarkedCombo inherits Window {
                out property <string> move <- chain.move;
                chain := GameAttackChain {}
                pure function node(id: string) -> AttackChainMarkedMove {
                    AttackChainMarkedMove { id: id,
                        action: AttackAction { attacker: "tester", team: "green", friendly-fire: false,
                            damage: 1, damage-mode: DamageMode::ShieldFirst },
                        track: AttackMarkerTrack { clip: "swing", open-marker: "hit-on", close-marker: "hit-off" } }
                }
                callback queue() -> bool => {
                    chain.configure-marked([root.node("jab"), root.node("surge")], [
                        AttackChainMarkerLink { from: "", command: "light", to: "jab",
                            open-marker: "", close-marker: "", require-hit: false },
                        AttackChainMarkerLink { from: "jab", command: "heavy", to: "surge",
                            open-marker: "chain-open", close-marker: "chain-close", require-hit: false },
                    ]) && chain.request("light") && chain.request("heavy") && chain.step()
                }
                callback open() -> bool => {
                    chain.animation-marker(chain.ticket, "swing", "chain-open", 0.25) && chain.step()
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            app = Path(temporary) / "marked-combo.xr"
            app.write_text(source, encoding="utf-8")
            ui = xrack.load_file(app).create("MarkedCombo")
            self.assertTrue(ui.invoke("queue"))
            self.assertEqual(ui.get("move"), "jab")
            self.assertTrue(ui.invoke("open"))
            self.assertEqual(ui.get("move"), "surge")

    def test_packaged_attack_chain_releases_a_confirmed_followup(self) -> None:
        source = """
            import { AttackAction, AttackTarget, AttackTickSpec } from "xrack/ui/attack.xr";
            import { AttackChainLink, AttackChainMove, GameAttackChain } from "xrack/ui/attack_chain.xr";
            import { DamageMode } from "xrack/ui/health.xr";

            export component Combo inherits Window {
                out property <string> move <- chain.move;
                out property <string> queued <- chain.buffered;
                chain := GameAttackChain { hit(strike) => { chain.confirm-hit(strike.ticket); } }
                pure function spec() -> AttackTickSpec {
                    AttackTickSpec { windup: 0, active-ticks: 2, recovery: 1,
                        action: AttackAction { attacker: "tester", team: "green", friendly-fire: false,
                            damage: 1, damage-mode: DamageMode::ShieldFirst } }
                }
                callback queue() -> bool => {
                    chain.configure([
                        AttackChainMove { id: "jab", spec: root.spec() },
                        AttackChainMove { id: "surge", spec: root.spec() },
                    ], [
                        AttackChainLink { from: "", command: "light", to: "jab", open-tick: 0, close-tick: 0, require-hit: false },
                        AttackChainLink { from: "jab", command: "heavy", to: "surge", open-tick: 1, close-tick: 2, require-hit: true },
                    ]) && chain.request("light") && chain.request("heavy")
                }
                callback confirm() => {
                    chain.contact(chain.ticket, AttackTarget { id: "dummy", team: "orange" });
                    chain.step();
                    chain.step();
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            app = Path(temporary) / "combo.xr"
            app.write_text(source, encoding="utf-8")
            ui = xrack.load_file(app).create("Combo")
            self.assertTrue(ui.invoke("queue"))
            self.assertEqual(ui.get("queued"), "heavy")
            ui.invoke("confirm")
            self.assertEqual(ui.get("move"), "surge")
            self.assertEqual(ui.get("queued"), "")

    def test_packaged_guard_parries_in_front_and_passes_a_rear_hit(self) -> None:
        source = """
            import { GameHealth } from "xrack/ui/health.xr";
            import { GameGuard2D, GuardImpact, GuardOutcome } from "xrack/ui/guard.xr";

            export component GuardTarget inherits Window {
                out property <int> stamina <- guard.stamina;
                health := GameHealth {}
                guard := GameGuard2D {}
                callback exercise() -> bool => {
                    let raised = guard.raise();
                    let strike = GuardImpact { damage: 3, chip: 1, cost: 2, parryable: true };
                    let rear = guard.intercept(strike, Vector2D.new(-1px, 0px), health.state);
                    let front = guard.intercept(strike, Vector2D.new(1px, 0px), health.state);
                    raised && rear.outcome == GuardOutcome::Unblocked && rear.damage == 3
                        && front.outcome == GuardOutcome::Parried && front.damage == 0
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            app = Path(temporary) / "guard-target.xr"
            app.write_text(source, encoding="utf-8")
            ui = xrack.load_file(app).create("GuardTarget")
            self.assertTrue(ui.invoke("exercise"))
            self.assertEqual(ui.get("stamina"), 5)

    def test_packaged_hit_reaction_drains_poise_and_consumes_impulse(self) -> None:
        source = """
            import { DamageMode, GameHealth } from "xrack/ui/health.xr";
            import { GameHitReaction2D, HitReactionSpec, HitReactionKind } from "xrack/ui/hit_reaction.xr";

            export component Target inherits Window {
                out property <bool> controlled <- reaction.controlled;
                out property <bool> consumed;
                health := GameHealth {}
                reaction := GameHitReaction2D {}
                callback hit() -> bool => {
                    let damage = health.apply-damage(1, DamageMode::ShieldFirst, "training");
                    let result = reaction.hit(damage, HitReactionSpec {
                        poise-damage: 8, stagger-ticks: 2, stop-ticks: 1,
                    }, Vector2D.new(100px, 0px));
                    result.kind == HitReactionKind::Staggered && result.stop-ticks == 1
                }
                callback check-impulse() => {
                    let first = reaction.take-impulse();
                    let next = reaction.take-impulse();
                    root.consumed = first.x == 100px && next.x == 0px;
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            app = Path(temporary) / "target.xr"
            app.write_text(source, encoding="utf-8")
            ui = xrack.load_file(app).create("Target")
            self.assertTrue(ui.invoke("hit"))
            self.assertFalse(ui.get("controlled"))
            ui.invoke("check-impulse")
            self.assertTrue(ui.get("consumed"))

    def test_packaged_cooperative_motion_queues_a_mid_slot_goal(self) -> None:
        source = """
            import { GridTrafficRequest } from "xrack/ui/cooperative_grid.xr";
            import { CooperativeGridMotion, GridTrafficGoal } from "xrack/ui/cooperative_motion.xr";
            import { GridRoutePose } from "xrack/ui/grid_route.xr";

            export component Shuttle inherits Window {
                out property <bool> queued <- motion.pending;
                out property <bool> arrived <- motion.arrived;
                out property <float> progress <- motion.progress;
                out property <int> cell <- root.pose.from;
                private property <GridRoutePose> pose <- motion.pose("A");
                motion := CooperativeGridMotion {
                    columns: 4; tiles: [0, 0, 0, 0]; ticks-per-slot: 4;
                }
                callback setup() -> bool => {
                    motion.place([GridTrafficRequest { id: "A", start: 0, goal: 3 }])
                }
                callback frame() -> bool => { motion.step() }
                callback reverse() -> bool => {
                    motion.reroute([GridTrafficGoal { id: "A", goal: 0 }])
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            app = Path(temporary) / "shuttle.xr"
            app.write_text(source, encoding="utf-8")
            ui = xrack.load_file(app).create("Shuttle")
            self.assertTrue(ui.invoke("setup"))
            for _ in range(2):
                self.assertTrue(ui.invoke("frame"))
            self.assertTrue(ui.invoke("reverse"))
            self.assertTrue(ui.get("queued"))
            self.assertEqual((ui.get("cell"), ui.get("progress")), (0, 0.5))
            for _ in range(2):
                self.assertTrue(ui.invoke("frame"))
            self.assertEqual(ui.get("cell"), 1)
            for _ in range(4):
                self.assertTrue(ui.invoke("frame"))
            self.assertTrue(ui.get("arrived"))
            self.assertEqual(ui.get("cell"), 0)

    def test_packaged_cooperative_grid_plans_a_passing_bay(self) -> None:
        source = """
            import { CooperativeGridPlan, GridTrafficRequest } from "xrack/ui/cooperative_grid.xr";

            export component PassingBay inherits Window {
                planner := CooperativeGridPlan {
                    columns: 7; horizon: 9;
                    tiles: [1, 1, 1, 0, 1, 1, 1, 1, 0, 0, 0, 0, 0, 1];
                }
                callback plan() -> bool => {
                    planner.plan([
                        GridTrafficRequest { id: "A", start: 8, goal: 12 },
                        GridTrafficRequest { id: "B", start: 12, goal: 8 },
                    ])
                }
                out property <int> exit-a <- planner.cell-at("A", 9);
                out property <int> exit-b <- planner.cell-at("B", 9);
                out property <[int]> default-budget <- Tiles2D.plan-traffic([0, 0], 2, [0], [1], [], 2);
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            app = Path(temporary) / "passing-bay.xr"
            app.write_text(source, encoding="utf-8")
            ui = xrack.load_file(app).create("PassingBay")
            self.assertTrue(ui.invoke("plan"))
            self.assertEqual((ui.get("exit-a"), ui.get("exit-b")), (12, 8))
            self.assertEqual(ui.get("default-budget"), [1, 0, 1, 1])

    def test_packaged_race_driver_brakes_before_a_corner(self) -> None:
        source = """
            import { RaceDriver3D, RaceDriverWaypoint3D } from "xrack/ui/race_driver.xr";

            export component Rival inherits Window {
                out property <float> steer <- driver.steering;
                out property <float> brake <- driver.brake;
                driver := RaceDriver3D { look-ahead: 2; reaction-time: 0; }
                callback corner() -> bool => {
                    driver.configure([
                        RaceDriverWaypoint3D { position: Point3D.new(0, 0, 0), speed: 6 },
                        RaceDriverWaypoint3D { position: Point3D.new(0, 1, 10), speed: 6 },
                        RaceDriverWaypoint3D { position: Point3D.new(10, 1, 10), speed: 6 },
                    ], false)
                    && driver.update(Point3D.new(0, 1, 9), Vector3D.new(0, 0, 1), 6)
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            app = Path(temporary) / "rival.xr"
            app.write_text(source, encoding="utf-8")
            ui = xrack.load_file(app).create("Rival")
            self.assertTrue(ui.invoke("corner"))
            steer = ui.get("steer")
            brake = ui.get("brake")
            assert isinstance(steer, float) and isinstance(brake, float)
            self.assertGreater(steer, 0.0)
            self.assertGreater(brake, 0.0)

    def test_packaged_race_course_interpolates_a_finish(self) -> None:
        source = """
            import { RaceCourse2D, RaceGate2D } from "xrack/ui/race_course.xr";

            export component Sprint inherits Window {
                out property <bool> finished <- course.finished;
                out property <float> seconds <- course.elapsed;
                course := RaceCourse2D {}
                callback run() -> bool => {
                    course.configure([RaceGate2D { id: "Finish", center: Point2D.new(40px, 20px),
                        forward: Vector2D.new(1px, 0px), half-width: 15px }], 1)
                        && course.start(Point2D.new(0px, 20px), 0)
                        && course.sample(Point2D.new(80px, 20px), 1)
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            app = Path(temporary) / "sprint.xr"
            app.write_text(source, encoding="utf-8")
            ui = xrack.load_file(app).create("Sprint")
            self.assertTrue(ui.invoke("run"))
            self.assertTrue(ui.get("finished"))
            self.assertEqual(ui.get("seconds"), 0.5)

    def test_packaged_vehicle_reports_suspension_load(self) -> None:
        source = """
            import { RaycastVehicle3D, VehicleStep3D, VehicleWheel3D, VehicleWheelContact3D } from "xrack/ui/vehicle3d.xr";

            export component Rover inherits Window {
                private property <physicsworld3d> world: Physics3D.new(Vector3D.new(0, -9.81, 0), 0.016);
                private property <int> chassis;
                private property <VehicleWheelContact3D> empty;
                out property <int> grounded <- rover.grounded-wheels;
                private property <VehicleWheelContact3D> contact <- Model.at(rover.contacts, 0, root.empty);
                out property <float> load <- root.contact.load;
                rover := RaycastVehicle3D {
                    world <- root.world; chassis <- root.chassis;
                    wheels: [VehicleWheel3D { mount: Point3D.new(0, -0.1, 0), radius: 0.25,
                        rest-length: 0.45, spring: 200, damper: 5, grip: 1, steering-angle: 0, driven: true }];
                }
                callback setup() -> bool => {
                    Physics3D.add-box(root.world, Point3D.new(0, -0.1, 0), Vector3D.new(4, 0.2, 4), 0, 0.5, 0);
                    root.chassis = Physics3D.add-box(root.world, Point3D.new(0, 0.6, 0), Vector3D.new(1, 0.2, 1), 2, 0.5, 0);
                    rover.prepare(0, 0, 0) == VehicleStep3D::Prepared && Physics3D.step(root.world)
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            app = Path(temporary) / "rover.xr"
            app.write_text(source, encoding="utf-8")
            ui = xrack.load_file(app).create("Rover")
            self.assertTrue(ui.invoke("setup"))
            self.assertEqual(ui.get("grounded"), 1)
            self.assertAlmostEqual(ui.get("load"), 40.0, places=4)

    def test_packaged_biped_gait_advances_a_shared_phase(self) -> None:
        source = """
            import { BipedGait2D } from "xrack/ui/biped_gait.xr";

            export component Walker inherits Window {
                gait := BipedGait2D {}
                out property <float> phase <- gait.phase;
                callback advance() -> bool => { gait.advance(0.25) }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            app = Path(temporary) / "walker.xr"
            app.write_text(source, encoding="utf-8")
            ui = xrack.load_file(app).create("Walker")
            self.assertTrue(ui.invoke("advance"))
            self.assertEqual(ui.get("phase"), 0.25)

    def test_packaged_foot_plant_follows_the_target_without_a_support(self) -> None:
        source = """
            import { FootPlant2D } from "xrack/ui/foot_plant.xr";
            import { PhysicsWorld2D } from "xrack/ui/game2d.xr";

            export component Leg inherits Window {
                planar := PhysicsWorld2D {}
                foot := FootPlant2D {
                    world <- planar.physics-world;
                    target: Point2D.new(20px, 30px);
                }
                out property <length> foot-y <- foot.contact.position.y;
                out property <int> support <- foot.contact.support;
                callback plant() -> bool => { foot.step(true) }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            app = Path(temporary) / "leg.xr"
            app.write_text(source, encoding="utf-8")
            ui = xrack.load_file(app).create("Leg")
            self.assertFalse(ui.invoke("plant"))
            self.assertEqual(ui.get("foot-y"), xrack.Length(30))
            self.assertEqual(ui.get("support"), 0)

    def test_packaged_two_bone_ik_clamps_a_target(self) -> None:
        source = """
            import { TwoBoneIK2D } from "xrack/ui/two_bone_ik.xr";

            export component Rig inherits Window {
                arm := TwoBoneIK2D {
                    target: Point2D.new(60px, 0px);
                    upper-length: 20px;
                    lower-length: 10px;
                }
                out property <bool> reached <- arm.pose.reached;
                out property <length> tip-x <- arm.pose.end.x;
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            app = Path(temporary) / "rig.xr"
            app.write_text(source, encoding="utf-8")
            ui = xrack.load_file(app).create("Rig")
            self.assertFalse(ui.get("reached"))
            self.assertEqual(ui.get("tip-x"), xrack.Length(30))

    def test_packaged_planar_blend_space_uses_shared_clip_phase(self) -> None:
        source: str = """
            import { AnimationBlendPoint2D, AnimationBlendSpace2D, AnimationBlendTriangle2D } from "xrack/ui/animation_graph.xr";
            import { AnimationBlendPose3D } from "xrack/ui/animation_blend3d.xr";
            export component Pilot inherits Window {
                gait := AnimationBlendSpace2D {}
                pose := AnimationBlendPose3D { sample <- gait.sample; }
                out property <string> sprite <- gait.sample.dominant-clip;
                out property <float> progress <- gait.sample.phase;
                out property <bool> rig-ready <- pose.valid;
                callback begin() -> bool => {
                    gait.configure([
                        AnimationBlendPoint2D { x: 0, y: 0, clip: "Rest", cycle-seconds: 2 },
                        AnimationBlendPoint2D { x: 1, y: 0, clip: "Right", cycle-seconds: 1 },
                        AnimationBlendPoint2D { x: 0, y: 1, clip: "Forward", cycle-seconds: 0.5 },
                    ], [AnimationBlendTriangle2D { a: 1, b: 0, c: 2 }])
                }
                callback move(x: float, y: float, seconds: float) -> bool => { gait.advance(x, y, seconds) }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            app: Path = Path(temporary) / "pilot.xr"
            app.write_text(source, encoding="utf-8")
            ui: xrack.Component = xrack.load_file(app).create("Pilot")
            self.assertTrue(ui.invoke("begin"))
            self.assertTrue(ui.invoke("move", 0.25, 0.5, 0.25))
            self.assertEqual(ui.get("sprite"), "Forward")
            self.assertAlmostEqual(ui.get("progress"), 0.25)
            self.assertFalse(ui.get("rig-ready"))
            self.assertTrue(ui.invoke("move", 2.0, 0.0, 0.0))
            self.assertEqual(ui.get("sprite"), "Right")
            self.assertAlmostEqual(ui.get("progress"), 0.25)

    def test_packaged_directional_root_motion_reads_loaded_mesh_tracks(self) -> None:
        source: str = """
            import { AnimationBlendPoint2D, AnimationBlendSpace2D, AnimationBlendTriangle2D } from "xrack/ui/animation_graph.xr";
            import { AnimationBlendSpaceMotion3D } from "xrack/ui/animation_blend3d.xr";
            export component Pilot inherits Window {
                in property <meshasset3d> rig;
                gait := AnimationBlendSpace2D {}
                motion := AnimationBlendSpaceMotion3D { step <- gait.last-step; asset <- root.rig; }
                out property <vector3d> delta <- motion.sample.displacement;
                callback begin() -> bool => {
                    gait.configure([
                        AnimationBlendPoint2D { x: 0, y: 0, clip: "Still", cycle-seconds: 1 },
                        AnimationBlendPoint2D { x: 1, y: 0, clip: "East", cycle-seconds: 1 },
                        AnimationBlendPoint2D { x: 0, y: 1, clip: "North", cycle-seconds: 1 },
                    ], [AnimationBlendTriangle2D { a: 0, b: 1, c: 2 }])
                }
                callback move(seconds: float) -> bool => { gait.advance(0.25, 0.5, seconds) && motion.sample.valid }
            }
        """
        # Three linear clips share the same two timestamps. Their starting
        # positions differ so that blending absolute positions would be visible.
        values: bytes = struct.pack(
            "<20f", 0, 1, 0, 0, 0, 0, 0, 0, 4, 0, 0, 6, 0, 0, 0, 0, 8, 0, 0, 4
        )
        mesh: str = """
            {
                "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0]}],
                "nodes":[{"name":"Root","camera":0}],
                "cameras":[{"type":"perspective","perspective":{"yfov":1,"znear":0.1}}],
                "buffers":[{"byteLength":80,"uri":"data:application/octet-stream;base64,DATA"}],
                "bufferViews":[{"buffer":0,"byteLength":80}],
                "accessors":[
                    {"bufferView":0,"componentType":5126,"count":2,"type":"SCALAR","min":[0],"max":[1]},
                    {"bufferView":0,"byteOffset":8,"componentType":5126,"count":2,"type":"VEC3"},
                    {"bufferView":0,"byteOffset":32,"componentType":5126,"count":2,"type":"VEC3"},
                    {"bufferView":0,"byteOffset":56,"componentType":5126,"count":2,"type":"VEC3"}
                ],
                "animations":[
                    {"name":"Still","samplers":[{"input":0,"output":1}],"channels":[{"sampler":0,"target":{"node":0,"path":"translation"}}]},
                    {"name":"East","samplers":[{"input":0,"output":2}],"channels":[{"sampler":0,"target":{"node":0,"path":"translation"}}]},
                    {"name":"North","samplers":[{"input":0,"output":3}],"channels":[{"sampler":0,"target":{"node":0,"path":"translation"}}]}
                ]
            }
        """.replace("DATA", base64.b64encode(values).decode("ascii"))
        with tempfile.TemporaryDirectory() as directory:
            root: Path = Path(directory)
            scene: Path = root / "scene.xr"
            scene.write_text(source, encoding="utf-8")
            asset: Path = root / "rig.gltf"
            asset.write_text(mesh, encoding="utf-8")
            ui: xrack.Component = xrack.load_file(scene).create("Pilot")
            ui.set("rig", xrack.load_mesh_file(asset))
            self.assertTrue(ui.invoke("begin"))
            for seconds in [0.75, 0.5, -2.0]:
                self.assertTrue(ui.invoke("move", seconds))
                self.assertEqual(ui.get("delta"), xrack.Vector3D(0.5 * seconds, 0, -2 * seconds))

    def test_packaged_blended_root_motion_imports_its_timeline(self) -> None:
        source = """
            import { AnimationBlendPoint1D, AnimationBlendSpace1D } from "xrack/ui/animation_graph.xr";
            import { AnimationBlendRootMotion3D } from "xrack/ui/animation_blend3d.xr";

            export component Game inherits Window {
                gait := AnimationBlendSpace1D {}
                drive := AnimationBlendRootMotion3D { step <- gait.last-step; }
                out property <float> phase <- gait.sample.phase;
                out property <bool> valid-motion <- drive.sample.valid;

                callback advance() -> bool => {
                    gait.configure([
                        AnimationBlendPoint1D { threshold: 0, clip: "Walk", cycle-seconds: 1 },
                        AnimationBlendPoint1D { threshold: 1, clip: "Run", cycle-seconds: 0.5 },
                    ]) && gait.advance(0.5, 0.375)
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            app = Path(temporary) / "game.xr"
            app.write_text(source, encoding="utf-8")
            ui = xrack.load_file(app).create("Game")
            self.assertTrue(ui.invoke("advance"))
            self.assertEqual(ui.get("phase"), 0.5)
            self.assertFalse(ui.get("valid-motion"))

    def test_packaged_equipment_moves_an_item_and_updates_the_stat(self) -> None:
        source = """
            import { EquipmentItem, EquipmentResult, EquipmentSlot, GameEquipment } from "xrack/ui/equipment.xr";
            import { GameInventory, InventoryItem } from "xrack/ui/inventory.xr";
            import { EffectModifier } from "xrack/ui/status_effects.xr";
            export component Rig inherits Window {
                out property <float> speed <- gear.stat("speed", 2);
                out property <int> stock <- bag.quantity("coil");
                bag := GameInventory {
                    catalog: [InventoryItem { id: "coil", stack-limit: 1 }];
                }
                gear := GameEquipment {
                    slots: [EquipmentSlot { id: "drive", kind: "motor" }];
                    items: [EquipmentItem { id: "coil", kind: "motor",
                        modifiers: [EffectModifier { stat: "speed", add: 1, multiplier: 2 }] }];
                    exchange(costs, rewards) => { bag.exchange(costs, rewards) }
                }
                callback install() -> bool => {
                    bag.add("coil", 1);
                    gear.equip("drive", "coil") == EquipmentResult::Applied
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "rig.xr"
            path.write_text(source, encoding="utf-8")
            ui = xrack.load_file(path).create("Rig")
            self.assertTrue(ui.invoke("install"))
            self.assertEqual(ui.get("speed"), 6.0)
            self.assertEqual(ui.get("stock"), 0)

    def test_packaged_audio_zones_share_a_feathered_overlap(self) -> None:
        source = """
            import { AudioZone, AudioZoneListener, AudioZoneShape, GameAudioZones } from "xrack/ui/audio_zones.xr";
            export component Lab inherits Window {
                out property <float> open <- zones.gain("open");
                out property <float> room <- zones.gain("room");
                zones := GameAudioZones { listener: AudioZoneListener::At2D(Point2D.new(1px, 0px)); }
                callback run() -> bool => {
                    let configured = zones.configure([
                        AudioZone { id: "open", priority: 0, low-pass-cutoff: 0,
                            shape: AudioZoneShape::Circle(Point2D.new(0px, 0px), 4px, 2px) },
                        AudioZone { id: "room", priority: 2, low-pass-cutoff: 800,
                            shape: AudioZoneShape::Circle(Point2D.new(0px, 0px), 2px, 2px) },
                    ]);
                    zones.snap();
                    configured
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "audio-zones.xr"
            path.write_text(source, encoding="utf-8")
            ui = xrack.load_file(path).create("Lab")
            self.assertTrue(ui.invoke("run"))
            self.assertAlmostEqual(ui.get("open"), 2**-0.5)
            self.assertAlmostEqual(ui.get("room"), 2**-0.5)

    def test_packaged_controls_codec_combines_keyboard_and_gamepad_profiles(self) -> None:
        source = """
            import { GameControlsCodec, GameKeyboardMapper, GameKeyBinding } from "xrack/ui/game_controls.xr";
            import { GamepadButtonBinding, GamepadInputMapper } from "xrack/ui/replay.xr";
            export component Game inherits Window {
                out property <string> pulse <- keys.primary-key("pulse");
                keys := GameKeyboardMapper { default-bindings: [GameKeyBinding { action: "pulse", key: " " }]; }
                pad := GamepadInputMapper { default-bindings: [GamepadButtonBinding { button: 2, action: 1 }]; }
                codec := GameControlsCodec {}
                callback save() -> [string] => { codec.encode(keys.save-profile(), pad.save-profile()) }
                callback restore(tokens: [string]) -> bool => {
                    let profile = codec.decode(tokens);
                    profile.valid && keys.can-load-profile(profile.keyboard) && pad.can-load-profile(profile.gamepad)
                        && keys.load-profile(profile.keyboard) && pad.load-profile(profile.gamepad)
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "combined-controls.xr"
            path.write_text(source, encoding="utf-8")
            app = xrack.load_file(path)
            stored = app.create("Game").invoke("save")
            assert isinstance(stored, list)
            restored = app.create("Game")
            self.assertTrue(restored.invoke("restore", stored))
            self.assertEqual(restored.get("pulse"), "Space")
            self.assertFalse(restored.invoke("restore", stored[:-1]))
            self.assertEqual(restored.get("pulse"), "Space")

    def test_packaged_stage_encounter_uses_the_marker_tag_and_waits_for_the_slot(self) -> None:
        source = r"""
            import { GameStageEncounter, StageSpawn, StageWave } from "xrack/ui/stage_encounter.xr";
            import { TileStage3D, TileStageCodec, TileStageEdit } from "xrack/ui/tile_stage.xr";
            export component Depot inherits Window {
                out property <bool> blocked <- queue.spawn-blocked;
                out property <int> live <- queue.alive-count;
                out property <string> kind: "";
                codec := TileStageCodec {}
                yard := TileStage3D {}
                queue := GameStageEncounter {
                    waves: [StageWave { id: "delivery", title: "Delivery", delay: 0, spawns: [
                        StageSpawn { marker: "dock", kind: "", time: 0 },
                        StageSpawn { marker: "dock", kind: "", time: 0 },
                    ] }];
                    placement(id) => { yard.placement(id) }
                    spawned(actor) => { root.kind = actor.kind; }
                }
                callback boot() -> bool => {
                    let doc = codec.decode("S . G\n. . .\n[markers]\nspawn dock 1 1 carrier");
                    let ready = yard.apply(doc.stage) == TileStageEdit::Applied && queue.start();
                    if ready { queue.advance(0); }
                    ready
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            app = Path(temporary) / "stage-encounter.xr"
            app.write_text(source, encoding="utf-8")
            ui = xrack.load_file(app).create("Depot")
            self.assertTrue(ui.invoke("boot"))
            self.assertEqual(ui.get("kind"), "carrier")
            self.assertEqual(ui.get("live"), 1)
            self.assertTrue(ui.get("blocked"))

    def test_packaged_stage_objects_retries_rejected_pickups_once_space_is_free(self) -> None:
        source = r"""
            import { GameStageObjects, StageActorCell, StageObjectEventKind } from "xrack/ui/stage_objects.xr";
            import { TileStage, TileStageCodec } from "xrack/ui/tile_stage.xr";
            export component Workshop inherits Window {
                in-out property <bool> accept: false;
                out property <int> claims: 0;
                out property <int> taken <- objects.taken-count;
                private property <TileStage> map;
                codec := TileStageCodec {}
                objects := GameStageObjects {
                    stage <- root.map;
                    grant(actor, marker) => { root.accept }
                    event(event) => { if event.kind == StageObjectEventKind::PickedUp { root.claims += 1; } }
                }
                callback setup() => {
                    let result = codec.decode("S . G\n. . .\n[markers]\npickup cache 1 1 battery");
                    root.map = result.stage;
                }
                callback advance() => { objects.sample([StageActorCell { id: "rover", cell: 4 }]); }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            app = Path(temporary) / "stage-objects.xr"
            app.write_text(source, encoding="utf-8")
            ui = xrack.load_file(app).create("Workshop")
            ui.invoke("setup")
            ui.invoke("advance")
            self.assertEqual(ui.get("taken"), 0)
            ui.set("accept", True)
            ui.invoke("advance")
            ui.invoke("advance")
            self.assertEqual(ui.get("taken"), 1)
            self.assertEqual(ui.get("claims"), 1)

    def test_packaged_stage_markers_keep_identity_after_a_move(self) -> None:
        source = r"""
            import { TileStage3D, TileStageCodec, TileStageEdit, TileStageIssue, TileStagePlacement } from "xrack/ui/tile_stage.xr";
            export component Workshop inherits Window {
                out property <TileStagePlacement> cargo <- stage.placement("cache");
                out property <int> cell <- root.cargo.marker.cell;
                out property <string> tag <- root.cargo.marker.tag;
                codec := TileStageCodec {}
                stage := TileStage3D {}
                callback load() -> bool => {
                    let map = codec.decode("S . G\n. . .\n[markers]\npickup cache 1 1 电芯");
                    map.issue == TileStageIssue::Valid && stage.apply(map.stage) == TileStageEdit::Applied
                }
                callback move() -> bool => {
                    stage.move-marker("cache", 5) == TileStageEdit::Applied
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            app = Path(temporary) / "tile-stage.xr"
            app.write_text(source, encoding="utf-8")
            ui = xrack.load_file(app).create("Workshop")
            self.assertTrue(ui.invoke("load"))
            self.assertEqual(ui.get("cell"), 4)
            self.assertEqual(ui.get("tag"), "电芯")
            self.assertTrue(ui.invoke("move"))
            self.assertEqual(ui.get("cell"), 5)
            self.assertEqual(ui.get("tag"), "电芯")

    def test_packaged_tile_world_updates_a_route_and_collider(self) -> None:
        source = r"""
            import { TileLevelCodec } from "xrack/ui/tile_level.xr";
            import { TileWorld3D, TileWorldResult } from "xrack/ui/tile_world3d.xr";
            export component Game inherits Window {
                out property <int> route <- Model.count(yard.route);
                yard := TileWorld3D {}
                codec := TileLevelCodec {}
                callback run() -> bool => {
                    let map = codec.decode("S . G\n. . .\n# # #");
                    yard.apply(map.level) == TileWorldResult::Applied
                        && yard.set-wall(1, true) == TileWorldResult::Applied
                }
                callback collision() -> bool => {
                    let hit = Physics3D.ray-cast(yard.world, Point3D.new(1.5, 2, 0.5),
                        Vector3D.new(0, -1, 0), 4);
                    hit.body > 0 && hit.body == yard.body-at(1)
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            app = Path(temporary) / "tile-world.xr"
            app.write_text(source, encoding="utf-8")
            ui = xrack.load_file(app).create("Game")
            self.assertTrue(ui.invoke("run"))
            self.assertEqual(ui.get("route"), 5)
            self.assertTrue(ui.invoke("collision"))

    def test_packaged_replay_archive_retains_the_start_and_audit_samples(self) -> None:
        source = """
            import { CheckpointField, CheckpointValue } from "xrack/ui/checkpoints.xr";
            import { GameCommandTape } from "xrack/ui/command_replay.xr";
            import { GameReplayArchive, GameReplayArchiveCodec } from "xrack/ui/replay_archive.xr";
            import { ReplayAuditSample } from "xrack/ui/replay_audit.xr";
            export component Game inherits Window {
                files := GameReplayArchiveCodec {}
                callback write() -> [string] => {
                    let data = [CheckpointField { key: "energy", value: CheckpointValue::Count(1) }];
                    files.encode(GameReplayArchive {
                        initial: ["arena", "选手"], tape: GameCommandTape { context: "arena", rate: 60, ticks: 1, batches: [] },
                        samples: [ReplayAuditSample { tick: 0, fields: data }, ReplayAuditSample { tick: 1, fields: data }],
                    })
                }
                callback read(tokens: [string]) -> bool => {
                    let report = files.decode(tokens);
                    report.valid && Model.at(report.archive.initial, 1, "") == "选手" && Model.count(report.archive.samples) == 2
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "reproduction.xr"
            path.write_text(source, encoding="utf-8")
            ui = xrack.load_file(path).create("Game")
            tokens = ui.invoke("write")
            assert isinstance(tokens, list)
            self.assertTrue(ui.invoke("read", tokens))
            self.assertFalse(ui.invoke("read", tokens[:-1]))

    def test_packaged_replay_audit_reports_the_first_changed_field(self) -> None:
        source = """
            import { CheckpointField, CheckpointValue } from "xrack/ui/checkpoints.xr";
            import { GameReplayAudit, ReplayAuditMode } from "xrack/ui/replay_audit.xr";
            export component Game inherits Window {
                out property <string> different <- audit.difference.key;
                out property <bool> diverged <- audit.mode == ReplayAuditMode::Diverged;
                audit := GameReplayAudit {}
                callback verify() -> bool => {
                    audit.record();
                    audit.capture(0, [CheckpointField { key: "charge", value: CheckpointValue::Count(1) }]);
                    audit.check();
                    audit.verify(0, [CheckpointField { key: "charge", value: CheckpointValue::Count(2) }])
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "replay.xr"
            path.write_text(source, encoding="utf-8")
            ui = xrack.load_file(path).create("Game")
            self.assertFalse(ui.invoke("verify"))
            self.assertTrue(ui.get("diverged"))
            self.assertEqual(ui.get("different"), "charge")

    def test_packaged_scene_transition_commits_under_the_curtain(self) -> None:
        source = """
            import { GameSceneTransition, SceneTransitionResult } from "xrack/ui/scene_transition.xr";
            export component Game inherits Window {
                out property <float> shade <- fade.curtain-opacity;
                out property <int> finished: 0;
                fade := GameSceneTransition {
                    automatic: false;
                    cover-seconds: 0.2; reveal-seconds: 0.2;
                    covered(target, ticket) => { fade.ready(ticket); }
                    finished(target, ticket, result) => {
                        if target == "ridge" && result == SceneTransitionResult::Shown { root.finished += 1; }
                    }
                    Label { text: "level"; }
                }
                callback request() -> int => { fade.request("ridge") }
                callback tick(seconds: float) => { fade.advance(seconds); }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "fade.xr"
            path.write_text(source, encoding="utf-8")
            ui = xrack.load_file(path).create("Game")
            self.assertEqual(ui.invoke("request"), 1)
            ui.invoke("tick", 0.2)
            self.assertEqual(ui.get("shade"), 1.0)
            ui.invoke("tick", 0.2)
            self.assertEqual(ui.get("shade"), 0.0)
            self.assertEqual(ui.get("finished"), 1)

    def test_packaged_game_run_restores_a_cleared_stage_without_objectives(self) -> None:
        source = """
            import { GameLevel } from "xrack/ui/campaign.xr";
            import { GameRun, RunLoadResult } from "xrack/ui/game_run.xr";
            export component Route inherits Window {
                out property <string> stage <- run.level.id;
                out property <bool> ready <- run.can-advance;
                out property <int> notices: 0;
                run := GameRun {
                    levels: [GameLevel { id: "a", title: "A" }, GameLevel { id: "b", title: "B" }];
                    restored(level, ticket) => { root.notices += 1; }
                }
                callback save() -> [string] => {
                    run.start(11);
                    run.complete(run.ticket);
                    run.save-state()
                }
                callback load(tokens: [string]) -> bool => {
                    run.load-state(tokens) == RunLoadResult::Applied
                }
                callback advance() -> bool => { run.advance() }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "route.xr"
            path.write_text(source, encoding="utf-8")
            program = xrack.load_file(path)
            saved = program.create("Route").invoke("save")
            ui = program.create("Route")
            self.assertTrue(ui.invoke("load", saved))
            self.assertEqual(ui.get("stage"), "a")
            self.assertTrue(ui.get("ready"))
            self.assertEqual(ui.get("notices"), 1)
            self.assertTrue(ui.invoke("advance"))
            self.assertEqual(ui.get("stage"), "b")

    def test_packaged_player_profile_restores_cargo_and_random_state(self) -> None:
        source = """
            import { GamePlayerProfile, ProfileLoadResult } from "xrack/ui/player_profile.xr";
            import { InventoryItem, InventoryStack } from "xrack/ui/inventory.xr";
            export component Convoy inherits Window {
                out property <int> crystal <- crew.quantity("crystal");
                out property <int> seed <- crew.loot-state;
                crew := GamePlayerProfile {
                    catalog: [InventoryItem { id: "crystal", stack-limit: 4 }];
                }
                callback prepare() -> [string] => {
                    crew.seed-loot(7);
                    crew.exchange([], [InventoryStack { id: "crystal", count: 3 }]);
                    crew.save-state()
                }
                callback restore(tokens: [string]) -> bool => {
                    crew.load-state(tokens) == ProfileLoadResult::Applied
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "convoy.xr"
            path.write_text(source, encoding="utf-8")
            program = xrack.load_file(path)
            saved = program.create("Convoy").invoke("prepare")
            ui = program.create("Convoy")
            self.assertEqual(ui.get("crystal"), 0)
            self.assertTrue(ui.invoke("restore", saved))
            self.assertEqual(ui.get("crystal"), 3)
            self.assertEqual(ui.get("seed"), 7)

    def test_packaged_loot_roll_and_pickup_share_a_typed_reward(self) -> None:
        source = """
            import { GameLootPickup, GameLootTable, LootClaim, LootEntry, LootOutcome } from "xrack/ui/game_loot.xr";
            import { GameInventory, InventoryItem } from "xrack/ui/inventory.xr";
            export component Supplies inherits Window {
                out property <int> crystal <- bag.quantity("crystal");
                bag := GameInventory {
                    catalog: [InventoryItem { id: "crystal", stack-limit: 4 }];
                }
                table := GameLootTable {
                    entries: [LootEntry { weight: 1, outcome: LootOutcome::Item("crystal", 2, 2) }];
                }
                cache := GameLootPickup { receive(rewards) => { bag.exchange([], rewards) } }
                callback collect() -> bool => {
                    table.reset(7);
                    let roll = table.roll(1);
                    let ticket = cache.publish(roll.rewards);
                    cache.claim(ticket) == LootClaim::Claimed
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "supplies.xr"
            path.write_text(source, encoding="utf-8")
            ui = xrack.load_file(path).create("Supplies")
            self.assertTrue(ui.invoke("collect"))
            self.assertEqual(ui.get("crystal"), 2)

    def test_packaged_crafting_uses_the_slot_freed_by_ingredients(self) -> None:
        source = """
            import { CraftRecipe, CraftResult, GameCrafting } from "xrack/ui/crafting.xr";
            import { GameInventory, InventoryItem, InventoryStack } from "xrack/ui/inventory.xr";
            export component Workshop inherits Window {
                out property <int> cores <- bag.quantity("core");
                bag := GameInventory {
                    capacity: 1;
                    catalog: [InventoryItem { id: "ore", stack-limit: 2 }, InventoryItem { id: "core", stack-limit: 1 }];
                }
                press := GameCrafting {
                    recipes: [CraftRecipe { id: "core", ingredients: [InventoryStack { id: "ore", count: 1 }],
                        products: [InventoryStack { id: "core", count: 1 }], tools: [] }];
                    exchange(costs, rewards, tools) => { bag.exchange-with-tools(costs, rewards, tools) }
                }
                callback run() -> bool => {
                    bag.add("ore", 1);
                    let receipt = press.craft("core", 1);
                    receipt.result == CraftResult::Crafted
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "workshop.xr"
            path.write_text(source, encoding="utf-8")
            ui = xrack.load_file(path).create("Workshop")
            self.assertTrue(ui.invoke("run"))
            self.assertEqual(ui.get("cores"), 1)

    def test_packaged_impact_events_deliver_once_after_a_drop(self) -> None:
        source = """
            import { GameImpactEvents } from "xrack/ui/impact_events.xr";
            export component Drop inherits Window {
                private property <physicsworld3d> world: Physics3D.new(Vector3D.new(0, -9.81, 0), 1.0 / 120);
                private property <int> body: 0;
                out property <int> hits: 0;
                watcher := GameImpactEvents {
                    receiver <- root.body;
                    step-count <- Physics3D.step-count(root.world);
                    contacts <- Physics3D.contacts(root.world, root.body);
                    threshold: 0.55;
                    impacted(event) => { root.hits += 1; }
                }
                callback drop() => {
                    let floor = Physics3D.add-box(root.world, Point3D.new(0, -0.1, 0),
                        Vector3D.new(3.7, 0.2, 2.6), 0, 0.4, 0);
                    root.body = Physics3D.add-box(root.world, Point3D.new(0, 1.29, 0),
                        Vector3D.new(0.64, 0.28, 0.64), 1, 0.4, 0);
                    Physics3D.set-contact-reports(root.world, floor, true, false);
                    Physics3D.set-contact-reports(root.world, root.body, false, true);
                    for _ in 300 {
                        Physics3D.step(root.world);
                        watcher.deliver();
                    }
                }
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "drop.xr"
            path.write_text(source, encoding="utf-8")
            ui = xrack.load_file(path).create("Drop")
            ui.invoke("drop")
            self.assertEqual(ui.get("hits"), 1)

    def test_packaged_canvas_in_typed_bindings_and_live_load(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            app = directory / "app.xr"
            app.write_text(
                """
                import { Canvas2D, CanvasCommand } from "xrack/ui/canvas.xr";
                export component App inherits Window {
                    private property <CanvasCommand> bar <- Canvas2D.rectangle(0px, 0px, 20px, 4px, #0d9488);
                    out property <length> bar-width <- root.bar.width;
                }
                """,
                encoding="utf-8",
            )
            runtime, _ = generate(app, directory / "app_ui.pyi")
            ui = runpy.run_path(str(runtime))["App"](live=True)
            self.assertEqual(ui.bar_width, xrack.Length(20))

    def test_project_module_takes_precedence_over_bundled_module(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            module = directory / "xrack" / "ui" / "canvas.xr"
            module.parent.mkdir(parents=True)
            module.write_text(
                "export global LocalCanvas { out property <int> value: 42; }",
                encoding="utf-8",
            )
            app = directory / "app.xr"
            app.write_text(
                'import { LocalCanvas } from "xrack/ui/canvas.xr";\n'
                "export component App inherits Window { out property <int> result <- LocalCanvas.value; }",
                encoding="utf-8",
            )
            self.assertEqual(xrack.load_file(app).create("App").get("result"), 42)

    def test_surface_anchor_value_round_trip(self) -> None:
        source = """
            export component Probe inherits Window {
                in-out property <surfaceanchor3d> anchor;
                out property <bool> available <- root.anchor.valid;
            }
        """
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "surface_anchor.xr"
            path.write_text(source, encoding="utf-8")
            ui = xrack.load_file(path).create("Probe")
            ui.set("anchor", xrack.SurfaceAnchor3D())
            anchor = ui.get("anchor")
            self.assertIsInstance(anchor, xrack.SurfaceAnchor3D)
            self.assertFalse(anchor.valid)
            self.assertEqual(anchor.position, xrack.Point3D(0, 0, 0))
            self.assertFalse(ui.get("available"))

    def test_material_snapshots_can_be_created_and_patched_from_records(self) -> None:
        image = xrack.TextureData2D.rgba8(1, 1, bytes([128, 64, 32, 255]))
        material = xrack.MeshMaterial3D.from_record(
            xrack.Record("Finish", {"base-color-map": image, "roughness": 0.25, "clearcoat": 0.375})
        )
        self.assertTrue(material.valid)
        self.assertEqual(material.slot, "")
        self.assertEqual(material.roughness, 0.25)
        self.assertTrue(material.base_color_map.valid)
        edited = material.with_record(xrack.Record("Edit", {"roughness": 0.75}))
        self.assertEqual(edited.roughness, 0.75)
        self.assertEqual(edited.clearcoat, 0.375)
        self.assertEqual(edited.base_color_map, material.base_color_map)
        self.assertEqual(
            edited.with_record(xrack.Record("Disabled", {"enabled": False, "roughness": 0.0})),
            edited,
        )
        with self.assertRaisesRegex(ValueError, "named material resources"):
            material.with_record(
                xrack.Record("Unresolved", {"base-color-map": "texture:missing.png"})
            )

    def test_runtime_mesh_asset_round_trip(self) -> None:
        source = """
            export component App inherits Window {
                in property <meshasset3d> loaded;
                in property <texturedata2d> incoming;
                in-out property <meshmaterial3d> forwarded;
                out property <bounds3d> bounds <- root.loaded.bounds;
                out property <meshnode3d> absent <- Scene3D.mesh-node(root.loaded, 0);
                out property <meshmaterial3d> material <- Scene3D.mesh-material(root.loaded, "#default");
                out property <[string]> maps <- Scene3D.material-maps(root.material);
                out property <texturedata2d> texture <- Scene3D.material-map(root.material, "base-color-map");
                out property <meshmaterial3d> edited <- Scene3D.with-material-map(root.material, "base-color-map", root.incoming);
                out property <meshmaterial3d> cleared <- Scene3D.without-material-map(root.edited, "base-color-map");
            }
        """
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            main = root / "app.xr"
            main.write_text(source, encoding="utf-8")
            mesh = root / "panel.obj"
            mesh.write_text("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n", encoding="utf-8")
            ui = xrack.load_file(main).create("App")
            self.assertEqual(ui.get("loaded"), xrack.MeshAsset3D())
            prepared = xrack.load_mesh_file(mesh, lightmap_uv=True)
            self.assertTrue(prepared.loaded)
            ui.set("loaded", prepared)
            self.assertEqual(ui.get("loaded"), prepared)
            self.assertTrue(prepared.bounds.valid)
            self.assertEqual(prepared.bounds.min, xrack.Point3D(0, 0, 0))
            self.assertEqual(prepared.bounds.max, xrack.Point3D(1, 1, 0))
            self.assertEqual(ui.get("bounds"), prepared.bounds)
            self.assertFalse(xrack.Bounds3D().valid)
            self.assertFalse(prepared.node_at(0).valid)
            material: xrack.MeshMaterial3D = prepared.material("#default")
            self.assertTrue(material.valid)
            self.assertEqual(material.slot, "#default")
            self.assertEqual(material.source_index, -1)
            self.assertEqual(material.index_of_refraction, 1.5)
            self.assertEqual(material.transmission, 0)
            self.assertEqual(material.clearcoat, 0)
            self.assertEqual(material.attenuation_distance, 0)
            self.assertFalse(material.base_color_map.valid)
            self.assertEqual(ui.get("material"), material)
            self.assertEqual(material.map_names(), [])
            self.assertEqual(ui.get("maps"), [])
            texture: xrack.TextureData2D = material.map("base-color-map")
            self.assertFalse(texture.valid)
            self.assertEqual(ui.get("texture"), texture)
            self.assertEqual(texture.uv_set, 0)
            self.assertEqual(texture.uv_transform, xrack.Transform2D())
            self.assertEqual(texture.mag_filter, "linear")
            self.assertEqual(ui.get("edited"), material)
            incoming = xrack.TextureData2D.rgba8(1, 1, bytes([128, 64, 32, 255]))
            edited = material.with_map("base-color-map", incoming)
            self.assertEqual(edited.map_names(), ["base-color-map"])
            self.assertTrue(edited.base_color_map.valid)
            self.assertFalse(material.base_color_map.valid)
            self.assertEqual(edited.with_map("unknown-role", incoming), edited)
            self.assertEqual(edited.with_map("base-color-map", texture), edited)
            self.assertEqual(edited.without_map("base-color-map"), material)
            ui.set("incoming", incoming)
            self.assertEqual(ui.get("edited"), edited)
            self.assertEqual(ui.get("cleared"), material)
            self.assertEqual(ui.get("forwarded"), xrack.MeshMaterial3D())
            ui.set("forwarded", material)
            self.assertEqual(ui.get("forwarded"), material)
            self.assertFalse(prepared.material("missing").valid)
            self.assertEqual(ui.get("absent"), xrack.MeshNode3D())
            self.assertEqual(xrack.SceneModel3D().node("missing", "Pivot"), xrack.MeshNode3D())
            self.assertFalse(xrack.SceneModel3D().node_at("missing", 0).valid)
            self.assertEqual(prepared.nodes("mesh"), [])
            with self.assertRaises(TypeError):
                ui.set("loaded", str(mesh))
            with self.assertRaises(ValueError):
                xrack.load_mesh_file(root / "missing.obj")

    def test_scene_node_uses_the_resolved_physics_pose(self) -> None:
        source = """
            struct Shape { shape: string, size: vector3d }
            struct Body { id: string, body-kind: string, position: point3d, shapes: [Shape] }
            struct Actor {
                id: string, mesh: string, physics-body: string, parent: string, parent-node: string,
                x: float, y: float, z: float,
                scale-x: float, scale-y: float, scale-z: float,
                yaw: float, pitch: float, roll: float, color: color,
            }
            export component App inherits Window {
                property <physicsworld3d> world <- Physics3D.new(Vector3D.new(0, 0, 0), 0.04);
                property <[Actor]> actors <- [
                    Actor {
                        id: "rig", mesh: @mesh-url("rig.gltf"), physics-body: "body",
                        parent: "", parent-node: "",
                        x: 0, y: 0, z: 0, scale-x: 1, scale-y: 1, scale-z: 1,
                        yaw: 0, pitch: 0, roll: 0, color: #ffffff,
                    },
                    Actor {
                        id: "attachment", parent: "rig", parent-node: "/Anchor",
                        mesh: "primitive:box", physics-body: "",
                        x: 2, y: 0, z: 0, scale-x: 1, scale-y: 1, scale-z: 1,
                        yaw: 0, pitch: 0, roll: 0, color: #ffffff,
                    },
                ];
                out property <scenemodel3d> scene <- Scene3D.prepare(root.actors, root.world);
                out property <meshnode3d> mount <- Scene3D.scene-node(root.scene, "rig", "/Anchor");
                in-out property <meshnode3d> saved;
                callback install();
                install() => {
                    Physics3D.sync-bodies(root.world, [
                        Body {
                            id: "body", body-kind: "fixed", position: Point3D.new(4, -3, 1),
                            shapes: [Shape { shape: "box", size: Vector3D.new(1, 1, 1) }],
                        },
                    ]);
                }
            }
        """
        camera = """
            {
                "asset": {"version": "2.0"},
                "scene": 0,
                "scenes": [{"nodes": [0]}],
                "nodes": [{"name": "Anchor", "camera": 0, "translation": [1, 2, 3]}],
                "cameras": [
                    {"type": "perspective", "perspective": {"yfov": 1.0, "znear": 0.1}}
                ]
            }
        """
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            main = root / "app.xr"
            main.write_text(source, encoding="utf-8")
            (root / "rig.gltf").write_text(camera, encoding="utf-8")
            ui = xrack.load_file(main).create("App")
            before: xrack.SceneModel3D = ui.get("scene")
            self.assertEqual(before.node_at("rig", 0).origin, xrack.Point3D(1, 2, 3))
            ui.invoke("install")
            after: xrack.SceneModel3D = ui.get("scene")
            node = after.node("rig", "/Anchor")
            self.assertTrue(node.valid and node.has_camera and not node.has_mesh)
            self.assertEqual(node.origin, xrack.Point3D(5, -1, 4))
            self.assertEqual(ui.get("mount"), node)
            ui.set("saved", ui.get("mount"))
            snapshot: xrack.MeshNode3D = ui.get("saved")
            ui.set("saved", xrack.MeshNode3D())
            # Only the frozen node crosses threads. The UI stays on its owner.
            with ThreadPoolExecutor(max_workers=1) as executor:
                identity = executor.submit(lambda: (snapshot.name, snapshot.path)).result()
            self.assertEqual(identity, (node.name, node.path))
            self.assertEqual(snapshot, node)
            self.assertFalse(ui.get("saved").valid)
            self.assertEqual(
                after.map_position("attachment", "", xrack.Point3D(0, 0, 0)),
                xrack.Point3D(7, -1, 4),
            )
            self.assertEqual(before.node_at("rig", 0).origin, xrack.Point3D(1, 2, 3))

    def test_ui_methods_reject_worker_threads(self) -> None:
        errors: list[str] = []

        def attempt() -> None:
            try:
                self.ui.set("query", "worker")
            except RuntimeError as error:
                errors.append(str(error))

        worker = threading.Thread(target=attempt)
        worker.start()
        worker.join()
        self.assertEqual(len(errors), 1)
        self.assertEqual(self.ui.get("query"), "XRack")

    def test_int_lists_round_trip_through_values_and_callbacks(self) -> None:
        source = """
            export component App inherits Window {
                in-out property <[int]> values: [1, 2];
                out property <int> first <- Model.at(root.values, 0, -1);
                pure callback echo([int]) -> [int];
                echo(keys) => { keys }
            }
        """
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "int-lists.xr"
            path.write_text(source, encoding="utf-8")
            ui = xrack.load_file(path).create("App")
        self.assertEqual(ui.get("values"), [1, 2])
        ui.set("values", [7, -3])
        self.assertEqual(ui.get("first"), 7)
        self.assertEqual(ui.invoke("echo", [8, 9]), [8, 9])
        self.assertEqual(ui.invoke("echo", []), [])
        ui.set("values", [])
        self.assertEqual(ui.get("first"), -1)
        with self.assertRaises(TypeError):
            ui.set("values", [True])

    def test_prepared_scene_model_round_trips(self) -> None:
        source = """
            struct Actor {
                id: string, mesh: string, x: float, y: float, z: float,
                scale-x: float, scale-y: float, scale-z: float,
                yaw: float, pitch: float, roll: float, color: color,
            }
            export component App inherits Window {
                in-out property <scenemodel3d> scene: Scene3D.prepare([
                    Actor { id: "cube", mesh: "primitive:box", x: 2, y: 1, z: -3,
                        scale-x: 2, scale-y: 3, scale-z: 4, yaw: 0, pitch: 0, roll: 90,
                        color: #ffffff },
                ]);
                out property <instance3d> selected <- Scene3D.instance(root.scene, 0, -1, -1);
                out property <bounds3d> selected-bounds <- Scene3D.subtree-bounds(root.scene, "cube");
                SceneView3D { model <- root.scene; }
            }
        """
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "prepared.xr"
            path.write_text(source, encoding="utf-8")
            ui = xrack.load_file(path).create("App")
        scene = ui.get("scene")
        self.assertIsInstance(scene, xrack.SceneModel3D)
        assert isinstance(scene, xrack.SceneModel3D)
        self.assertEqual(len(scene), 1)
        origin = xrack.Point3D(0.0, 0.0, 0.0)
        self.assertEqual(scene.map_position("cube", "", origin), xrack.Point3D(2.0, 1.0, -3.0))
        placement = scene.instance(0, -1, -1)
        self.assertIsInstance(placement, xrack.Instance3D)
        self.assertEqual(placement, ui.get("selected"))
        self.assertEqual(scene.subtree_bounds("cube"), ui.get("selected-bounds"))
        self.assertEqual(scene.subtree_bounds("cube"), scene.bounds())
        self.assertFalse(scene.subtree_bounds("missing").valid)
        self.assertFalse(scene.subtree_bounds("cube", 0).valid)
        self.assertTrue(placement.valid)
        self.assertEqual(placement.object_id, "cube")
        self.assertEqual(placement.origin, xrack.Point3D(2.0, 1.0, -3.0))
        self.assertAlmostEqual(placement.axis_x.y, 2.0, places=5)
        self.assertAlmostEqual(placement.axis_y.x, -3.0, places=5)
        self.assertEqual(placement.axis_z.z, 4.0)
        viewport = xrack.Point2D(xrack.Length(1.0), xrack.Length(1.0))
        self.assertEqual(scene.instance_orbit(0, 0, 10, viewport, 0, -1, -1), placement)
        self.assertFalse(scene.instance_camera("missing", viewport, 0, -1, -1).valid)
        self.assertFalse(scene.instance(0, -1, 0).valid)
        ui.set("scene", xrack.SceneModel3D())
        self.assertEqual(ui.get("scene"), xrack.SceneModel3D())
        self.assertEqual(ui.get("selected"), xrack.Instance3D())
        ui.set("scene", scene)
        self.assertEqual(ui.get("scene"), scene)

    def test_procedural_texture_is_a_public_host_value(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "values.xr"
            path.write_text(HOST_VALUES_UI, encoding="utf-8")
            ui = xrack.load_file(path).create("HostValues")
            texture: xrack.TextureData2D = xrack.TextureData2D.rgba8(
                2, 1, bytes([16, 32, 48, 255] * 2)
            )
            self.assertTrue(texture.valid)
            ui.set("pixel-data", texture)
            self.assertEqual(ui.get("pixel-data"), texture)
            self.assertEqual((texture.width, texture.height), (2, 1))
            ui.set("pixel-data", xrack.TextureData2D.rgba8(1, 1, b""))
            self.assertEqual(ui.get("pixel-data"), xrack.TextureData2D())
            volume: xrack.TextureData3D = xrack.TextureData3D.rgba8(
                1, 1, 2, bytes([16, 32, 48, 255, 64, 80, 96, 255])
            )
            self.assertTrue(volume.valid)
            self.assertEqual(volume.depth, 2)
            ui.set("volume-data", volume)
            self.assertEqual(ui.get("volume-data"), volume)

    def test_file_instance_table_reads_source_rows_without_a_scene(self) -> None:
        source = """
            export component App inherits Window {
                in-out property <bool> binary: false;
                out property <instancetable3d> table <- root.binary
                    ? @instance-table-url("sample.bin") : @instance-table-url("sample.xml");
                out property <int> rows <- root.table.count;
                out property <instance3d> item <- Scene3D.table-instance(root.table, 0);
            }
        """
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "sample.xml").write_text(
                '<InstanceTable><Instance position="1 0 0" color="red"/></InstanceTable>',
                encoding="utf-8",
            )
            words = (
                -1.0,
                0.125,
                0.0,
                2.0,
                0.0,
                1.0,
                0.0,
                3.0,
                0.0,
                0.0,
                1.0,
                4.0,
                0.0,
                1.0,
                0.0,
                0.25,
                0.5,
                -0.25,
                12.0,
                -1.0,
            )
            (root / "sample.bin").write_bytes(
                struct.pack("<4sHHIII20f", b"QtIR", 1, 0, 80, 20, 1, *words)
            )
            main = root / "app.xr"
            main.write_text(source, encoding="utf-8")
            ui = xrack.load_file(main).create("App")
            table = ui.get("table")
            self.assertIsInstance(table, xrack.InstanceTable3D)
            assert isinstance(table, xrack.InstanceTable3D)
            self.assertTrue(table.loaded)
            self.assertEqual(len(table), 1)
            self.assertEqual(table.count, ui.get("rows"))
            self.assertFalse(xrack.InstanceTable3D().loaded)
            xml = table.instance(0)
            self.assertEqual(xml, ui.get("item"))
            self.assertEqual(xml.origin, xrack.Point3D(1, 0, 0))
            self.assertEqual(xml.color.rgba, (255, 0, 0, 255))
            for index in (-1, 1, 2**63 - 1):
                self.assertFalse(table.instance(index).valid)
            self.assertFalse(xrack.InstanceTable3D().instance(0).valid)

            ui.set("binary", True)
            binary = ui.get("table")
            assert isinstance(binary, xrack.InstanceTable3D)
            raw = binary.instance(0)
            self.assertEqual(raw, ui.get("item"))
            self.assertEqual(raw.origin, xrack.Point3D(2, 3, 4))
            self.assertEqual(raw.axis_x, xrack.Vector3D(-1, 0, 0))
            self.assertEqual(raw.axis_y, xrack.Vector3D(0.125, 1, 0))
            self.assertEqual(raw.axis_z, xrack.Vector3D(0, 0, 1))
            self.assertEqual(raw.color.rgba, (0, 255, 0, 64))
            self.assertEqual((raw.data_x, raw.data_y, raw.data_z, raw.data_w), (0.5, -0.25, 12, -1))
            self.assertEqual((raw.instance_index, raw.row_index, raw.mesh_node_index), (0, -1, -1))
            self.assertEqual(table.instance(0), xml)

    def test_quaternion_value_round_trips_and_rotates_vectors(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "rotation.xr"
            path.write_text(
                """
                export component App inherits Window {
                    in-out property <quaternion3d> rotation;
                    in-out property <rotationtrack3d> track;
                    out property <vector3d> direction <- Quaternion3D.rotate(root.rotation, Vector3D.new(1, 0, 0));
                    out property <quaternion3d> sampled <- Quaternion3D.sample(root.track, 0.5);
                }
                """,
                encoding="utf-8",
            )
            ui = xrack.load_file(path).create("App")
        self.assertEqual(ui.get("rotation"), xrack.Quaternion3D())
        q = xrack.Quaternion3D.from_axis_angle(xrack.Vector3D(0, 0, 1), 90)
        ui.set("rotation", q)
        self.assertEqual(ui.get("rotation"), q)
        direction = ui.get("direction")
        assert isinstance(direction, xrack.Vector3D)
        self.assertAlmostEqual(direction.x, 0.0)
        self.assertAlmostEqual(direction.y, 1.0)
        self.assertEqual(direction, q.rotate(xrack.Vector3D(1, 0, 0)))
        self.assertEqual(xrack.Quaternion3D(0, 0, -1, -1), xrack.Quaternion3D(0, 0, 1, 1))
        self.assertEqual(ui.get("track"), xrack.RotationTrack3D())
        identity = xrack.Quaternion3D()
        track = xrack.RotationTrack3D.from_keys([(0.0, identity), (1.0, q)])
        self.assertTrue(track.valid)
        self.assertEqual((track.count, track.duration), (2, 1.0))
        ui.set("track", track)
        self.assertEqual(ui.get("track"), track)
        self.assertEqual(ui.get("sampled"), track.sample(0.5))
        self.assertFalse(xrack.RotationTrack3D.from_keys([(0.0, identity), (0.0, q)]).valid)

    def test_affine_transform_round_trips_through_the_host_value(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "affine.xr"
            path.write_text(
                """
                export component App inherits Window {
                    in-out property <transform3d> snapshot;
                    out property <point3d> mapped <- Transform3D.map-point(
                        root.snapshot, Point3D.new(1, 2, 3));
                }
                """,
                encoding="utf-8",
            )
            ui = xrack.load_file(path).create("App")
        self.assertEqual(ui.get("snapshot"), xrack.Transform3D())
        transform = xrack.Transform3D.from_basis(
            xrack.Point3D(3, 4, 5),
            xrack.Vector3D(-2, 0, 0),
            xrack.Vector3D(1, 3, 0),
            xrack.Vector3D(0, 0, 4),
        )
        ui.set("snapshot", transform)
        self.assertEqual(ui.get("snapshot"), transform)
        self.assertEqual(transform.determinant(), -24)
        mapped = transform.map_point(xrack.Point3D(1, 2, 3))
        self.assertEqual(ui.get("mapped"), mapped)
        inverse = transform.inverse()
        assert inverse is not None
        point = inverse.map_point(mapped)
        self.assertAlmostEqual(point.x, 1)
        self.assertAlmostEqual(point.y, 2)
        self.assertAlmostEqual(point.z, 3)

    def test_quaternion_aiming_projects_the_supplied_up_direction(self) -> None:
        eye = xrack.Point3D(0.0, 8.0, 0.0)
        target = xrack.Point3D(0.0, 0.0, 0.0)
        up = xrack.Vector3D(0.0, 0.0, -1.0)
        orientation = xrack.Quaternion3D.look_at(eye, target, up)
        self.assertEqual(
            orientation, xrack.Quaternion3D.look_rotation(xrack.Vector3D(0, -8, 0), up)
        )
        forward = orientation.rotate(xrack.Vector3D(0, 0, -1))
        self.assertAlmostEqual(forward.x, 0.0)
        self.assertAlmostEqual(forward.y, -1.0)
        self.assertAlmostEqual(forward.z, 0.0)
        self.assertEqual(xrack.Quaternion3D.look_at(eye, eye), xrack.Quaternion3D())

    def test_seeded_instance_table_reads_without_a_scene(self) -> None:
        source = """
            struct Spread {
                count: int, enabled: bool, seed: int,
                position-min: vector3d, position-max: vector3d,
            }
            export component App inherits Window {
                in-out property <int> count: 4096;
                in-out property <bool> enabled: true;
                out property <instancetable3d> table <- Scene3D.random-instance-table(Spread {
                    count: root.count, enabled: root.enabled, seed: 27,
                    position-min: Vector3D.new(0, 0, 0), position-max: Vector3D.new(10, 5, 3),
                });
                out property <instance3d> first <- Scene3D.table-instance(root.table, 0);
            }
        """
        with tempfile.TemporaryDirectory() as directory:
            entry = Path(directory) / "seeded.xr"
            entry.write_text(source, encoding="utf-8")
            ui = xrack.load_file(entry).create("App")
        table = ui.get("table")
        assert isinstance(table, xrack.InstanceTable3D)
        self.assertEqual(table.count, 4096)
        self.assertTrue(table.instance(4095).valid)
        self.assertFalse(table.instance(4096).valid)
        first = table.instance(0)
        self.assertNotEqual(table.instance(4095).origin, first.origin)
        self.assertEqual(first, ui.get("first"))

        ui.set("count", 1)
        self.assertEqual(ui.get("first"), first)
        ui.set("count", 0)
        empty = ui.get("table")
        assert isinstance(empty, xrack.InstanceTable3D)
        self.assertTrue(empty.loaded)
        self.assertEqual(empty.count, 0)
        self.assertFalse(empty.instance(0).valid)
        ui.set("enabled", False)
        self.assertEqual(ui.get("table"), xrack.InstanceTable3D())
        self.assertEqual(table.instance(0), first)
        self.assertTrue(table.instance(4095).valid)

    def test_async_handler_requires_void_callback(self) -> None:
        async def label(value: str) -> str:
            return value

        with self.assertRaisesRegex(TypeError, "void"):
            self.ui.on("result-label", label)
        with self.assertRaisesRegex(TypeError, "void"):
            self.ui.on_request("result-label", label, lambda _: None)

    def test_physics_world_round_trip_and_reactive_position(self) -> None:
        source = """
            export component App inherits Window {
                in-out property <physicsworld3d> world;
                in-out property <int> body;
                out property <point3d> position <- Physics3D.position(root.world, root.body);
                callback advance();
                advance() => { Physics3D.step(root.world); }
            }
        """
        world = xrack.PhysicsWorld3D(xrack.Vector3D(0.0, -9.81, 0.0), 0.016)
        body = world.add_sphere(xrack.Point3D(0.0, 2.0, 0.0), 0.5, 1.0, 0.1, 0.0)
        self.assertGreater(body, 0)
        angles = xrack.Vector3D(0.0, 0.0, 0.0)
        platform_start = xrack.Point3D(3.0, 0.5, 0.0)
        platform_target = xrack.Point3D(3.0, 0.52, 0.0)
        platform = world.add_kinematic_box(
            platform_start, xrack.Vector3D(1.0, 0.25, 1.0), angles, 0.5, 0.0
        )
        self.assertGreater(platform, 0)
        trigger = world.add_box_trigger(
            xrack.Point3D(0.0, 2.0, 0.0), xrack.Vector3D(2.0, 2.0, 2.0), angles
        )
        self.assertGreater(trigger, 0)
        self.assertTrue(world.set_collision_filter(body, 31, 0))
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "physics-world.xr"
            path.write_text(source, encoding="utf-8")
            ui = xrack.load_file(path).create("App")
            ui.set("world", world)
            ui.set("body", body)
            self.assertEqual(ui.get("world"), world)
            self.assertEqual(ui.get("position"), xrack.Point3D(0.0, 2.0, 0.0))
            self.assertTrue(world.set_kinematic_target(platform, platform_target, angles))
            self.assertEqual(world.position(platform), platform_start)
            ui.invoke("advance")
            self.assertLess(world.position(body).y, 2.0)
            self.assertEqual(ui.get("position"), world.position(body))
            self.assertAlmostEqual(world.position(platform).y, platform_target.y)
            self.assertTrue(world.trigger_overlaps(trigger, body))
            self.assertEqual(world.trigger_count(trigger), 1)
            self.assertEqual(world.trigger_entered(trigger), [body])
            self.assertTrue(world.set_collision_filter(trigger, 2, 1 << 31))
            self.assertTrue(world.trigger_overlaps(trigger, body))
            ui.invoke("advance")
            self.assertEqual(world.trigger_exited(trigger), [body])
            self.assertEqual(world.trigger_count(trigger), 0)
            self.assertTrue(world.set_collision_filter(trigger, 2, 0))
            ui.invoke("advance")
            self.assertEqual(world.trigger_entered(trigger), [body])
            self.assertTrue(world.remove(body))
            ui.invoke("advance")
            self.assertEqual(world.trigger_exited(trigger), [body])
            self.assertEqual(world.trigger_count(trigger), 0)

    def test_physics_joint_motor_and_removal(self) -> None:
        world = xrack.PhysicsWorld3D(xrack.Vector3D(0.0, 0.0, 0.0), 0.016)
        anchor = xrack.Point3D(0.0, 0.0, 0.0)
        support = world.add_sphere(anchor, 0.125, 0.0, 0.0, 0.0)
        slider = world.add_sphere(anchor, 0.25, 1.0, 0.0, 0.0)
        joint = world.add_prismatic_joint(
            support, slider, anchor, xrack.Vector3D(1.0, 0.0, 0.0), -0.2, 0.7
        )
        self.assertGreater(joint, slider)
        self.assertTrue(world.set_joint_motor(joint, 2.0, 30.0))
        for _ in range(80):
            self.assertTrue(world.step())
        self.assertAlmostEqual(world.joint_position(joint), 0.7, places=2)
        self.assertTrue(world.set_joint_position_motor(joint, 0.15, 95.0, 17.0, 30.0))
        for _ in range(180):
            self.assertTrue(world.step())
        self.assertAlmostEqual(world.joint_position(joint), 0.15, places=2)
        self.assertTrue(world.remove_joint(joint))
        self.assertFalse(world.set_joint_limits(joint, 0.0, 1.0))

    def test_joint_break_reports_survive_removal_until_the_next_step(self) -> None:
        world = xrack.PhysicsWorld3D(xrack.Vector3D(0.0, 0.0, 0.0), 0.01)
        anchor = xrack.Point3D(0.0, 0.0, 0.0)
        support = world.add_sphere(anchor, 0.1, 0.0, 0.0, 0.0)
        panel = world.add_sphere(xrack.Point3D(1.0, 0.0, 0.0), 0.15, 1.0, 0.0, 0.0)
        joint = world.add_fixed_joint(support, panel, anchor)
        self.assertTrue(world.set_joint_break_impulse(joint, 1.0, 0.0))
        self.assertTrue(world.apply_force(panel, xrack.Vector3D(1200.0, 0.0, 0.0)))
        self.assertTrue(world.step())
        self.assertTrue(world.joint_broken(joint))
        self.assertEqual(world.broken_joints(), [joint])
        self.assertGreater(world.joint_linear_impulse(joint), 1.0)
        self.assertFalse(world.remove_joint(joint))
        self.assertTrue(world.step())
        self.assertEqual(world.broken_joints(), [])

    def test_compound_trigger_reports_one_entry(self) -> None:
        world = xrack.PhysicsWorld3D(xrack.Vector3D(0.0, 0.0, 0.0), 0.016)
        origin = xrack.Point3D(0.0, 0.0, 0.0)
        parts = xrack.RecordList(
            "ColliderPart",
            [
                xrack.Record(
                    "ColliderPart",
                    {
                        "shape": "sphere",
                        "position": xrack.Point3D(x, 0.0, 0.0),
                        "size": xrack.Vector3D(1.0, 1.0, 1.0),
                    },
                )
                for x in (-0.2, 0.2)
            ],
        )
        trigger = world.add_trigger(origin, xrack.Vector3D(0.0, 0.0, 0.0), parts)
        body = world.add_sphere(origin, 0.15, 1.0, 0.0, 0.0)
        self.assertGreater(trigger, 0)
        self.assertTrue(world.step())
        self.assertEqual(world.trigger_count(trigger), 1)
        self.assertEqual(world.trigger_entered(trigger), [body])

    def test_convex_collider_from_builtin_mesh_record(self) -> None:
        zero = xrack.Vector3D(0.0, 0.0, 0.0)
        world = xrack.PhysicsWorld3D(zero, 0.016)
        parts = xrack.RecordList(
            "ColliderPart",
            [xrack.Record("ColliderPart", {"shape": "convex-mesh", "mesh": "primitive:box"})],
        )
        body = world.add_body(xrack.Point3D(0.0, 0.0, 0.0), zero, parts, 2.0, 0.0, 0.0)
        self.assertGreater(body, 0)
        self.assertTrue(world.apply_impulse(body, xrack.Vector3D(4.0, 0.0, 0.0)))
        self.assertTrue(world.step())
        self.assertAlmostEqual(world.velocity(body).x, 2.0)

    def test_physics_contact_reports_expose_typed_points(self) -> None:
        world = xrack.PhysicsWorld3D(xrack.Vector3D(0.0, -9.81, 0.0), 0.016)
        floor = world.add_box(
            xrack.Point3D(0.0, -0.1, 0.0), xrack.Vector3D(6.0, 0.2, 6.0), 0.0, 0.0, 0.0
        )
        body = world.add_sphere(xrack.Point3D(0.0, 1.0, 0.0), 0.4, 1.0, 0.0, 0.0)
        self.assertTrue(world.set_contact_reports(floor, True, False))
        self.assertTrue(world.set_contact_reports(body, False, True))
        for _ in range(30):
            self.assertTrue(world.step())
        point = world.contacts(body)[0]
        self.assertIsInstance(point, xrack.PhysicsContact3D)
        self.assertEqual(point.body, floor)
        self.assertAlmostEqual(point.position.y, 0.0, places=2)
        self.assertGreater(point.normal_impulse, 0.0)
        self.assertAlmostEqual(point.impulse.y, point.normal_impulse)

    def test_body_loads_and_reset_from_python(self) -> None:
        zero = xrack.Vector3D(0.0, 0.0, 0.0)
        origin = xrack.Point3D(0.0, 0.0, 0.0)
        world = xrack.PhysicsWorld3D(zero, 0.05)
        body = world.add_sphere(origin, 0.5, 1.0, 0.0, 0.0)
        self.assertTrue(
            world.apply_force_at(body, xrack.Vector3D(8.0, 0.0, 0.0), xrack.Point3D(0.0, 0.3, 0.0))
        )
        self.assertEqual(world.velocity(body), zero)
        self.assertTrue(world.step())
        self.assertAlmostEqual(world.velocity(body).x, 0.4)
        self.assertLess(world.angular_velocity(body).z, 0.0)
        self.assertTrue(world.reset_body(body, origin, zero))
        self.assertTrue(world.step())
        self.assertEqual(world.position(body), origin)
        self.assertEqual(world.angular_velocity(body), zero)

    def test_contact_transitions_survive_a_rebound_in_one_batch(self) -> None:
        zero = xrack.Vector3D(0.0, 0.0, 0.0)
        world = xrack.PhysicsWorld3D(zero, 0.016)
        wall = world.add_box(
            xrack.Point3D(0.0, 0.0, 0.0),
            xrack.Vector3D(0.3, 2.0, 2.0),
            0.0,
            0.0,
            1.0,
        )
        ball = world.add_sphere(xrack.Point3D(-1.0, 0.0, 0.0), 0.25, 1.0, 0.0, 1.0)
        self.assertTrue(world.set_contact_events(ball, True))
        self.assertTrue(world.set_linear_velocity(ball, xrack.Vector3D(6.0, 0.0, 0.0)))
        self.assertEqual(world.advance(0.64, 40), 40)
        self.assertEqual(world.contact_entered(ball), [wall])
        self.assertEqual(world.contact_exited(ball), [wall])
        self.assertEqual(world.contact_events(ball), [wall, -wall])
        self.assertEqual(world.contact_bodies(ball), [])
        self.assertEqual(world.contacts(ball), [])
        self.assertTrue(world.set_contact_events(ball, False))
        self.assertEqual(world.contact_entered(ball), [])

    def test_physics_character_moves_and_jumps_from_python(self) -> None:
        world = xrack.PhysicsWorld3D(xrack.Vector3D(0.0, -9.81, 0.0), 0.016)
        ground = world.add_box(
            xrack.Point3D(0.0, -0.1, 0.0), xrack.Vector3D(5.0, 0.2, 5.0), 0.0, 0.0, 0.0
        )
        body = world.add_character(xrack.Point3D(0.0, 0.706, 0.0), 0.28, 0.84)
        self.assertGreater(body, 0)
        self.assertTrue(world.step())
        self.assertEqual(world.character_support(body), ground)
        self.assertTrue(world.character_grounded(body))
        self.assertTrue(world.set_character_movement(body, xrack.Vector3D(1.0, 0.0, 0.0)))
        self.assertTrue(world.jump_character(body, 3.0))
        self.assertTrue(world.step())
        self.assertFalse(world.character_grounded(body))
        self.assertGreater(world.position(body).x, 0.01)
        self.assertGreater(world.position(body).y, 0.73)

    def test_character_hit_reports_expose_world_coordinates(self) -> None:
        zero = xrack.Vector3D(0.0, 0.0, 0.0)
        world = xrack.PhysicsWorld3D(zero, 0.05)
        wall = world.add_box(
            xrack.Point3D(0.25, 0.0, 0.0), xrack.Vector3D(0.2, 3.0, 3.0), 0.0, 0.0, 0.0
        )
        body = world.add_character(xrack.Point3D(-0.3, 0.0, 0.0), 0.25, 0.6)
        self.assertTrue(world.set_character_movement(body, xrack.Vector3D(5.0, 0.0, 0.0)))
        self.assertTrue(world.step())
        self.assertEqual(world.character_hits(body), [])
        self.assertTrue(world.set_character_hit_reports(body, True))
        self.assertTrue(world.step())
        hit = next(hit for hit in world.character_hits(body) if hit.body == wall)
        self.assertIsInstance(hit, xrack.PhysicsContact3D)
        self.assertAlmostEqual(hit.position.x, 0.15, places=3)
        self.assertLess(hit.normal.x, -0.99)
        self.assertEqual(hit.normal_impulse, 0.0)
        self.assertTrue(world.set_character_hit_reports(body, False))
        self.assertEqual(world.character_hits(body), [])

    def test_physics_ray_query_returns_typed_sorted_hits(self) -> None:
        zero = xrack.Vector3D(0.0, 0.0, 0.0)
        world = xrack.PhysicsWorld3D(zero, 0.1)
        origin = xrack.Point3D(0.0, 0.0, 0.0)
        direction = xrack.Vector3D(2.0, 0.0, 0.0)
        size = xrack.Vector3D(1.0, 1.0, 1.0)
        sensor = world.add_box_trigger(xrack.Point3D(2.0, 0.0, 0.0), size, zero)
        body = world.add_box(xrack.Point3D(4.0, 0.0, 0.0), size, 1.0, 0.0, 0.0)
        nearest = world.ray_cast(origin, direction, 8.0)
        self.assertIsInstance(nearest, xrack.PhysicsHit3D)
        self.assertEqual(nearest.body, body)
        self.assertAlmostEqual(nearest.distance, 3.5)
        self.assertEqual(nearest.position, xrack.Point3D(3.5, 0.0, 0.0))
        self.assertEqual(nearest.normal, xrack.Vector3D(-1.0, 0.0, 0.0))
        hits = world.ray_cast_all(origin, direction, 8.0, include_sensors=True)
        self.assertEqual([hit.body for hit in hits], [sensor, body])
        self.assertTrue(hits[0].sensor)
        self.assertEqual(nearest, hits[1])
        self.assertEqual(world.ray_cast(origin, direction, 8.0, ignore_body=body).body, 0)

    def test_physics_shape_queries_share_collision_records(self) -> None:
        origin = xrack.Point3D(0.0, 0.0, 0.0)
        zero = xrack.Vector3D(0.0, 0.0, 0.0)
        direction = xrack.Vector3D(2.0, 0.0, 0.0)
        world = xrack.PhysicsWorld3D(zero, 0.1)
        center = xrack.Point3D(2.0, 0.0, 0.0)
        shapes = xrack.RecordList("Collider", [xrack.Record("Collider", {"shape": "sphere"})])
        body = world.add_sphere(center, 0.5, 0.0, 0.0, 0.0)
        sensor = world.add_trigger(center, zero, shapes)
        nearest = world.shape_cast(origin, zero, shapes, direction, 5.0)
        self.assertIsInstance(nearest, xrack.PhysicsHit3D)
        self.assertEqual(nearest.body, body)
        self.assertAlmostEqual(nearest.distance, 1.0, places=4)
        self.assertEqual(nearest.position, xrack.Point3D(1.5, 0.0, 0.0))
        all_hits = world.shape_cast_all(origin, zero, shapes, direction, 5.0, include_sensors=True)
        self.assertEqual([hit.body for hit in all_hits], [body, sensor])
        self.assertEqual(world.shape_overlap(center, zero, shapes), [body])
        self.assertEqual(
            world.shape_overlap(center, zero, shapes, ignore_body=body, include_sensors=True),
            [sensor],
        )

    def test_physics_body_declarations_reconcile_by_id(self) -> None:
        zero = xrack.Vector3D(0.0, 0.0, 0.0)
        world = xrack.PhysicsWorld3D(zero, 0.1)
        shapes = xrack.RecordList("Collider", [xrack.Record("Collider", {"shape": "sphere"})])
        ball = xrack.Record(
            "Body",
            {
                "id": "ball",
                "body-kind": "dynamic",
                "position": xrack.Point3D(0.0, 0.0, 0.0),
                "shapes": shapes,
            },
        )
        self.assertTrue(world.sync_bodies(xrack.RecordList("Body", [ball])))
        body = world.body_by_id("ball")
        self.assertGreater(body, 0)
        self.assertTrue(world.set_linear_velocity(body, xrack.Vector3D(3.0, 0.0, 0.0)))
        self.assertTrue(world.step())
        position = world.position(body)
        self.assertGreater(position.x, 0.0)
        self.assertTrue(world.sync_bodies(xrack.RecordList("Body", [ball])))
        self.assertFalse(world.sync_bodies(xrack.RecordList("Body", [ball, ball])))
        self.assertEqual(world.body_by_id("ball"), body)
        self.assertEqual(world.position(body), position)
        self.assertTrue(world.sync_bodies(xrack.RecordList("Body", [ball]), group="pool"))
        grouped = world.body_by_id("ball", group="pool")
        self.assertGreater(grouped, body)
        self.assertTrue(world.sync_bodies(xrack.RecordList("Body", [])))
        self.assertEqual(world.body_by_id("ball"), 0)
        self.assertEqual(world.body_by_id("ball", group="pool"), grouped)
        self.assertTrue(world.sync_bodies(xrack.RecordList("Body", []), group="pool"))
        self.assertEqual(world.body_by_id("ball", group="pool"), 0)

    def test_authored_sensor_quaternion_and_collision_masks(self) -> None:
        zero = xrack.Vector3D(0.0, 0.0, 0.0)
        world = xrack.PhysicsWorld3D(zero, 0.01)
        shapes = xrack.RecordList(
            "Shape",
            [xrack.Record("Shape", {"shape": "box", "size": xrack.Vector3D(1.4, 0.26, 0.5)})],
        )

        def submit(degrees: float, layer: int) -> bool:
            sensor = xrack.Record(
                "Body",
                {
                    "id": "zone",
                    "body-kind": "trigger",
                    "position": xrack.Point3D(0.0, 0.0, 0.0),
                    "orientation": xrack.Quaternion3D.from_axis_angle(
                        xrack.Vector3D(0.0, 0.0, 1.0), degrees
                    ),
                    "collision-layer": layer,
                    "collision-mask": 2,
                    "shapes": shapes,
                },
            )
            return world.sync_bodies(xrack.RecordList("Body", [sensor]), group="zones")

        def query(x: float, y: float, mask: int) -> int:
            return world.ray_cast(
                xrack.Point3D(x, y, -2.0),
                xrack.Vector3D(0.0, 0.0, 1.0),
                4.0,
                group_mask=mask,
                include_sensors=True,
            ).body

        self.assertTrue(submit(0.0, 4))
        handle = world.body_by_id("zone", group="zones")
        self.assertGreater(handle, 0)
        self.assertEqual(query(0.55, 0.0, 2), 0)
        self.assertEqual(query(0.55, 0.0, 4), handle)
        self.assertTrue(submit(90.0, 4))
        self.assertEqual(world.body_by_id("zone", group="zones"), handle)
        self.assertEqual(query(0.55, 0.0, 4), 0)
        self.assertEqual(query(0.0, 0.55, 4), handle)
        self.assertFalse(submit(0.0, -1))
        self.assertEqual(query(0.0, 0.55, 4), handle)

    def test_physics_scene_reconciles_named_joint_replacement(self) -> None:
        zero = xrack.Vector3D(0.0, 0.0, 0.0)
        origin = xrack.Point3D(0.0, 0.0, 0.0)
        resting = xrack.Point3D(1.0, 0.0, 0.0)
        world = xrack.PhysicsWorld3D(zero, 0.01)
        shapes = xrack.RecordList("Shape", [xrack.Record("Shape", {"shape": "sphere"})])

        def mount(point: xrack.Point3D) -> xrack.Record:
            return xrack.Record(
                "Body", {"id": "mount", "body-kind": "fixed", "position": point, "shapes": shapes}
            )

        door = xrack.Record(
            "Body", {"id": "door", "body-kind": "dynamic", "position": resting, "shapes": shapes}
        )
        hinge = xrack.Record(
            "Joint",
            {
                "id": "hinge",
                "joint-kind": "revolute",
                "first": "mount",
                "second": "door",
                "first-anchor": origin,
                "second-anchor": xrack.Point3D(-1.0, 0.0, 0.0),
            },
        )
        joints = xrack.RecordList("Joint", [hinge])
        self.assertTrue(world.sync_scene(xrack.RecordList("Body", [mount(origin), door]), joints))
        handle = world.joint_by_id("hinge")
        door_id = world.body_by_id("door")
        self.assertGreater(handle, 0)
        self.assertTrue(world.sync_scene(xrack.RecordList("Body", [door, mount(origin)]), joints))
        self.assertEqual(world.joint_by_id("hinge"), handle)
        self.assertFalse(world.sync_scene(xrack.RecordList("Body", [door]), joints))
        self.assertEqual(world.joint_by_id("hinge"), handle)
        moved = xrack.Point3D(-0.25, 0.0, 0.0)
        self.assertTrue(world.sync_scene(xrack.RecordList("Body", [mount(moved), door]), joints))
        self.assertNotEqual(world.joint_by_id("hinge"), handle)
        self.assertEqual(world.body_by_id("door"), door_id)
        self.assertFalse(world.remove_joint(handle))
        self.assertTrue(
            world.sync_scene(xrack.RecordList("Body", [mount(moved), door]), joints, group="doors")
        )
        grouped = world.joint_by_id("hinge", group="doors")
        self.assertGreater(grouped, 0)
        self.assertTrue(world.remove(door_id))
        self.assertEqual(world.joint_by_id("hinge"), 0)
        self.assertEqual(world.joint_by_id("hinge", group="doors"), grouped)

    def test_physics_material_edits_are_validated_and_observable(self) -> None:
        zero = xrack.Vector3D(0.0, 0.0, 0.0)
        center = xrack.Point3D(0.0, 0.0, 0.0)
        world = xrack.PhysicsWorld3D(zero, 0.01)
        body = world.add_sphere(center, 0.5, 1.0, 0.25, 0.0)
        self.assertEqual(world.static_friction(body), 0.25)
        self.assertEqual(world.dynamic_friction(body), 0.25)
        self.assertTrue(world.set_material(body, 0.75, 0.25, 0.5))
        self.assertFalse(world.set_material(body, 0.0, 0.0, 1.1))
        self.assertEqual((world.static_friction(body), world.dynamic_friction(body)), (0.75, 0.25))
        self.assertEqual(world.restitution(body), 0.5)
        self.assertTrue(world.remove(body))
        self.assertFalse(world.set_material(body, 0.75, 0.25, 0.5))
        self.assertEqual(world.static_friction(body), 0.0)

    def test_physics_mass_modes_update_before_impulses(self) -> None:
        zero = xrack.Vector3D(0.0, 0.0, 0.0)
        origin = xrack.Point3D(0.0, 0.0, 0.0)
        world = xrack.PhysicsWorld3D(zero, 0.01)
        body = world.add_box(origin, xrack.Vector3D(2.0, 1.0, 1.0), 1.0, 0.0, 0.0)
        self.assertTrue(world.use_default_density(body))
        self.assertEqual(world.mass(body), 2.0)
        self.assertTrue(world.set_default_density(2.0))
        self.assertEqual(world.mass(body), 4.0)
        center = xrack.Point3D(0.0, 0.5, 0.0)
        x = xrack.Vector3D(2.0, 1.0, 0.0)
        y = xrack.Vector3D(1.0, 2.0, 0.0)
        z = xrack.Vector3D(0.0, 0.0, 4.0)
        self.assertTrue(world.set_inertia_matrix(body, 2.0, center, x, y, z))
        self.assertEqual(world.center_of_mass(body), center)
        self.assertAlmostEqual(world.inertia_column(body, 0).y, 1.0, places=5)
        self.assertFalse(world.set_inertia_matrix(body, 3.0, center, y, y, z))
        self.assertTrue(world.set_default_density(3.0))
        self.assertEqual(world.mass(body), 2.0)
        self.assertTrue(world.apply_torque_impulse(body, xrack.Vector3D(1.0, 0.0, 0.0)))
        self.assertAlmostEqual(world.angular_velocity(body).y, -1.0 / 3.0, places=5)

    def test_kinematic_handoff_keeps_handle_and_committed_motion(self) -> None:
        origin = xrack.Point3D(0.0, 0.0, 0.0)
        zero = xrack.Vector3D(0.0, 0.0, 0.0)
        world = xrack.PhysicsWorld3D(zero, 0.1)
        body = world.add_box(origin, xrack.Vector3D(1.0, 1.0, 1.0), 1.0, 0.0, 0.0)
        self.assertTrue(world.set_kinematic(body, True))
        self.assertTrue(world.is_kinematic(body))
        self.assertTrue(world.set_mass(body, 2.0))
        self.assertTrue(
            world.set_kinematic_target_with_pivot(
                body, origin, xrack.Vector3D(90.0, 0.0, 0.0), xrack.Vector3D(1.0, 0.0, 0.0)
            )
        )
        self.assertEqual(world.position(body), origin)
        self.assertTrue(world.step())
        linear = world.velocity(body)
        angular = world.angular_velocity(body)
        self.assertAlmostEqual(linear.x, 10.0, places=5)
        self.assertAlmostEqual(angular.y, 15.707963, places=4)
        self.assertTrue(world.set_kinematic(body, False))
        self.assertEqual(world.mass(body), 2.0)
        self.assertEqual(world.velocity(body), linear)
        self.assertEqual(world.angular_velocity(body), angular)
        self.assertTrue(world.set_kinematic(body, True))
        self.assertTrue(world.step())
        self.assertTrue(world.set_kinematic(body, False))
        self.assertEqual(world.velocity(body), zero)
        self.assertEqual(world.angular_velocity(body), zero)

    def test_batched_physics_clock_exposes_pose_and_dropped_time(self) -> None:
        zero = xrack.Vector3D(0.0, 0.0, 0.0)
        origin = xrack.Point3D(0.0, 0.0, 0.0)
        world = xrack.PhysicsWorld3D(zero, 0.1)
        body = world.add_sphere(origin, 0.2, 1.0, 0.0, 0.0)
        self.assertTrue(world.set_linear_velocity(body, xrack.Vector3D(1.0, 0.0, 0.0)))
        self.assertTrue(world.set_pose_interpolation(body, True))
        self.assertEqual(world.step_batch_id(), 0)
        self.assertEqual(world.advance(0.35, 2), 2)
        self.assertEqual(world.step_batch_id(), 1)
        self.assertAlmostEqual(world.simulation_time(), 0.2)
        self.assertAlmostEqual(world.dropped_time(), 0.1)
        self.assertAlmostEqual(world.interpolation_alpha(), 0.5)
        self.assertAlmostEqual(world.position(body).x, 0.2)
        self.assertAlmostEqual(world.interpolated_position(body).x, 0.15)
        self.assertTrue(world.set_running(False))
        self.assertEqual(world.advance(1.0, 2), 0)
        self.assertTrue(world.step())
        self.assertEqual(world.interpolated_position(body), world.position(body))

    def test_physics_world_settings_and_character_gravity_read_back(self) -> None:
        origin = xrack.Point3D(0.0, 0.0, 0.0)
        zero = xrack.Vector3D(0.0, 0.0, 0.0)
        gravity = xrack.Vector3D(0.0, -9.0, 0.0)
        world = xrack.PhysicsWorld3D(zero, 0.01)
        body = world.add_sphere(origin, 0.2, 1.0, 0.0, 0.0)
        character = world.add_character(xrack.Point3D(2.0, 0.0, 0.0), 0.25, 0.5)
        self.assertTrue(world.set_ccd_substeps(4))
        self.assertEqual(world.ccd_substeps(), 4)
        self.assertTrue(world.set_body_ccd(body, False))
        self.assertFalse(world.body_ccd(body))
        self.assertTrue(world.set_soft_ccd(body, 0.5))
        self.assertEqual(world.soft_ccd(body), 0.5)
        self.assertTrue(world.set_length_unit(100.0))
        self.assertEqual(world.length_unit(), 100.0)
        self.assertTrue(world.set_character_gravity(character, zero))
        self.assertTrue(world.set_gravity(gravity))
        self.assertEqual(world.gravity(), gravity)
        self.assertEqual(world.character_gravity(character), zero)
        self.assertTrue(world.use_character_world_gravity(character))
        self.assertEqual(world.character_gravity(character), gravity)

    def test_kinematic_contact_mode_reports_points_with_zero_impulse(self) -> None:
        zero = xrack.Vector3D(0.0, 0.0, 0.0)
        origin = xrack.Point3D(0.0, 0.0, 0.0)
        size = xrack.Vector3D(1.0, 1.0, 1.0)
        world = xrack.PhysicsWorld3D(zero, 0.1)
        wall = world.add_box(origin, size, 0.0, 0.0, 0.0)
        mover = world.add_kinematic_box(xrack.Point3D(-2.0, 0.0, 0.0), size, zero, 0.0, 0.0)
        self.assertTrue(world.set_contact_reports(wall, True, False))
        self.assertTrue(world.set_contact_reports(mover, False, True))
        self.assertTrue(world.set_kinematic_contact_reports(True, False))
        self.assertTrue(world.report_static_kinematic_collisions())
        self.assertFalse(world.report_kinematic_kinematic_collisions())
        target = xrack.Point3D(-0.625, 0.0, 0.0)
        self.assertTrue(world.set_kinematic_target(mover, target, zero))
        self.assertTrue(world.step())
        self.assertEqual(world.position(mover), target)
        reports = world.contacts(mover)
        self.assertGreater(len(reports), 0)
        self.assertTrue(all(point.body == wall for point in reports))
        self.assertTrue(all(point.normal_impulse == 0.0 for point in reports))
        self.assertEqual(world.contacts(wall), [])

    def test_empty_mesh_has_empty_catalogs(self) -> None:
        asset = xrack.MeshAsset3D()
        self.assertEqual(asset.material_slots(), [])
        self.assertEqual(asset.material_variants(), [])
        self.assertEqual(asset.texture_selectors(), [])
        self.assertFalse(asset.texture("missing").valid)
        self.assertEqual(asset.animation_clips(), [])
        self.assertEqual(asset.animation_duration("Slide"), 0.0)

    def test_viewport_statistics_has_typed_empty_value_before_paint(self) -> None:
        source = """
            export component App inherits Window {
                view := SceneView3D { render-stats-revision: 1; }
                out property <renderstats3d> sample: view.render-stats();
            }
        """
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "render_stats.xr"
            path.write_text(source, encoding="utf-8")
            sample = xrack.load_file(path).create("App").get("sample")
            self.assertEqual(sample, xrack.RenderStats3D())
            assert isinstance(sample, xrack.RenderStats3D)
            self.assertFalse(sample.valid)
            self.assertFalse(sample.gpu_valid)
            self.assertFalse(sample.commands_complete)
            self.assertFalse(sample.allocator_available)
            self.assertEqual(sample.cached_mesh_bytes, 0)
            self.assertEqual(sample.graphics_backend, "")
            self.assertEqual(sample.resource_frame, 0)
            self.assertFalse(sample.frame_timing_valid)
            self.assertFalse(sample.presentation_timing_valid)
            self.assertEqual(sample.frames_per_second, 0)
            self.assertEqual(sample.presentation_frame, 0)
            self.assertEqual(sample.draw_vertex_references, 0)
            self.assertEqual(sample.compute_dispatches, 0)
            self.assertEqual(sample.mesh_draws, 0)

    def test_native_physics_list_types(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "physics-lists.xr"
            path.write_text(
                """
                export component Reports inherits Window {
                    in-out property <[physicscontact3d]> contacts;
                    in-out property <[physicshit3d]> hits;
                }
                """,
                encoding="utf-8",
            )
            ui = xrack.load_file(path).create("Reports")
            types = {name: ty for name, ty, _ in ui._instance.properties()}
            self.assertEqual(types["contacts"], "list[xrack.PhysicsContact3D]")
            self.assertEqual(types["hits"], "list[xrack.PhysicsHit3D]")
            for name in ("contacts", "hits"):
                ui.set(name, [])
                self.assertEqual(ui.get(name), [])

    def test_native_value_round_trip(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "values.xr"
            path.write_text(HOST_VALUES_UI, encoding="utf-8")
            ui = xrack.load_file(path).create("HostValues")
            ink = xrack.Color.from_hex("#123456")
            self.assertEqual(ui.get("ink"), ink)
            self.assertEqual(ui.get("presentation"), xrack.ButtonDisplay.TextBesideIcon)
            self.assertEqual(ui.get("input-mode"), xrack.InputType.Email)
            self.assertEqual(ui.get("input-hint"), xrack.InputPurpose.Username)
            self.assertEqual(ui.get("keyboard-case"), xrack.KeyboardCapitalization.Words)
            self.assertEqual(ui.get("enter-action"), xrack.ReturnKey.Next)
            self.assertEqual(ui.get("status-priority"), xrack.AccessibleLive.Polite)
            self.assertEqual(ui.get("tone"), xrack.SceneToneMap.Reinhard)
            ui.set("tone", xrack.SceneToneMap.None_)
            self.assertEqual(ui.get("tone"), xrack.SceneToneMap.None_)
            self.assertEqual(ink.rgba, (0x12, 0x34, 0x56, 255))
            accent = xrack.Color(200, 100, 25)
            brush = xrack.Brush.linear(
                45, [xrack.GradientStop(ink, 0.0), xrack.GradientStop(accent, 1.0)]
            )
            properties: tuple[tuple[str, xrack.Value], ...] = (
                ("fill", brush),
                ("offset", xrack.Length(48)),
                ("date", xrack.Date(2024, 2, 29)),
                ("time", xrack.Time(11, 52)),
                ("font", xrack.Font("serif", xrack.Length(15), 500, True)),
                ("label", xrack.StyledText.from_markdown("**bold**")),
                ("direction", xrack.LayoutDirection.RightToLeft),
                ("presentation", xrack.ButtonDisplay.TextUnderIcon),
                ("input-mode", xrack.InputType.Url),
                ("input-mode", xrack.InputType.Tel),
                ("input-hint", xrack.InputPurpose.OneTimeCode),
                ("input-hint", xrack.InputPurpose.AddressSublocality),
                ("keyboard-case", xrack.KeyboardCapitalization.None_),
                ("enter-action", xrack.ReturnKey.Done),
                ("enter-action", xrack.ReturnKey.Go),
                ("enter-action", xrack.ReturnKey.Send),
                ("enter-action", xrack.ReturnKey.Search),
                ("enter-action", xrack.ReturnKey.Previous),
                ("status-priority", xrack.AccessibleLive.Assertive),
            )
            for name, value in properties:
                ui.set(name, value)
                self.assertEqual(ui.get(name), value)
            world = xrack.Point3D(0.0, 0.0, 0.0)
            ui.set("world", world)
            self.assertEqual(ui.get("world"), world)
            empty = ui.get("screen-box")
            assert isinstance(empty, xrack.Bounds2D)
            self.assertFalse(empty.valid)
            start = xrack.Point2D(xrack.Length(3), xrack.Length(5))
            end = xrack.Point2D(xrack.Length(23), xrack.Length(19))
            bounds = xrack.Bounds2D.from_corners(start, end)
            ui.set("screen-box", bounds)
            restored = ui.get("screen-box")
            assert isinstance(restored, xrack.Bounds2D)
            self.assertTrue(restored.valid)
            self.assertEqual(restored.min, start)
            self.assertEqual(restored.max, end)
            self.assertEqual(restored.width, xrack.Length(20))
            self.assertEqual(restored.height, xrack.Length(14))
            ray = ui.get("cursor-ray")
            assert isinstance(ray, xrack.ViewRay3D)
            self.assertFalse(ray.valid)
            self.assertEqual(ray.near_distance, 0.0)
            self.assertFalse(ray.plane_hit(xrack.Point3D(0, 0, 0), xrack.Vector3D(0, 1, 0)).valid)
            ui.set("cursor-ray", xrack.ViewRay3D())
            self.assertEqual(ui.get("cursor-ray"), ray)
            projected = ui.get("projection")
            self.assertEqual(
                projected,
                xrack.ProjectedPoint3D(
                    xrack.Point2D(xrack.Length(100), xrack.Length(100)), 8.0, True, True
                ),
            )
            hit = ui.get("hit")
            assert isinstance(hit, xrack.Hit3D)
            self.assertTrue(hit.valid)
            self.assertEqual(hit.hit_kind, "geometry")
            self.assertFalse(hit.item_input)
            self.assertFalse(hit.entering)
            self.assertEqual(hit.object_id, "cube")
            self.assertEqual(hit.distance, 2.5)
            self.assertEqual(hit.position, xrack.Point3D(0.0, 0.0, 0.5))
            self.assertEqual(hit.normal, xrack.Vector3D(0.0, 0.0, 1.0))
            self.assertEqual(hit.row_index, 0)
            self.assertEqual(hit.mesh_node_index, -1)
            self.assertEqual(hit.instance_index, -1)
            self.assertEqual(ui.get("hits"), [hit])
            crossings: xrack.Value = ui.get("crossings")
            assert isinstance(crossings, list)
            self.assertEqual(len(crossings), 2)
            entry, departure = crossings
            assert isinstance(entry, xrack.Hit3D)
            assert isinstance(departure, xrack.Hit3D)
            self.assertTrue(entry.entering)
            self.assertFalse(departure.entering)
            self.assertEqual(entry.distance, 1.25)
            self.assertEqual(departure.distance, 2.75)
            movement: xrack.Value = ui.get("movement")
            assert isinstance(movement, xrack.WalkResult3D)
            self.assertEqual(movement.position, xrack.Point3D(2.0, 0.0, 0.0))
            self.assertEqual(movement.crossings, crossings)
            self.assertFalse(movement.grounded)
            self.assertEqual(movement.contacts, [])
            collision: xrack.Value = ui.get("collision")
            assert isinstance(collision, xrack.WalkResult3D)
            self.assertTrue(collision.hit_wall)
            self.assertEqual(len(collision.contacts), 1)
            self.assertEqual(collision.contacts[0].object_id, "cube")
            self.assertAlmostEqual(collision.contacts[0].position.x, -0.5)
            self.assertAlmostEqual(collision.contacts[0].normal.x, -1.0)
            standing: xrack.Value = ui.get("standing")
            assert isinstance(standing, xrack.WalkResult3D)
            self.assertTrue(standing.grounded)
            self.assertFalse(standing.hit_wall)
            self.assertFalse(standing.hit_ceiling)
            self.assertEqual(standing.contacts, [])
            self.assertTrue(standing.support.valid)
            self.assertEqual(standing.support.object_id, "cube")
            self.assertEqual(standing.support.position, xrack.Point3D(0.0, 0.5, 0.0))
            self.assertEqual(standing.support.normal, xrack.Vector3D(0.0, 1.0, 0.0))
            default_movement: xrack.Value = ui.get("saved-movement")
            assert isinstance(default_movement, xrack.WalkResult3D)
            self.assertEqual(default_movement.position, xrack.Point3D(0.0, 0.0, 0.0))
            self.assertEqual(default_movement.crossings, [])
            self.assertFalse(default_movement.grounded)
            replacement: xrack.WalkResult3D = xrack.WalkResult3D(
                world,
                movement.crossings,
                grounded=True,
                hit_wall=True,
                hit_ceiling=True,
                contacts=collision.contacts,
                support=standing.support,
            )
            ui.set("saved-movement", replacement)
            restored: xrack.Value = ui.get("saved-movement")
            self.assertEqual(restored, replacement)
            assert isinstance(restored, xrack.WalkResult3D)
            self.assertTrue(restored.grounded and restored.hit_wall and restored.hit_ceiling)
            self.assertEqual(restored.contacts, collision.contacts)
            self.assertEqual(restored.support, standing.support)
            ui.on("reflect-hits", lambda hits: hits)
            self.assertEqual(ui.invoke("reflect-hits", [hit]), [hit])
            self.assertEqual(ui.invoke("reflect-hits", []), [])
            ui.set("saved-hits", [hit])
            self.assertEqual(ui.get("saved-hits"), [hit])
            ui.set("saved-hits", [])
            self.assertEqual(ui.get("saved-hits"), [])
            miss: xrack.Hit3D = xrack.Hit3D.miss()
            self.assertFalse(miss.valid)
            self.assertEqual(miss.hit_kind, "miss")
            self.assertFalse(miss.item_input)
            self.assertEqual(miss.section_plane_index, -1)
            self.assertEqual(miss.item_source, "")
            self.assertEqual(miss.item_child_id, "")
            self.assertEqual(miss.item_child_kind, "")
            self.assertEqual(miss.item_child_position.x, xrack.Length(0))
            self.assertEqual(miss.item_position.x, xrack.Length(0))
            self.assertEqual(miss.item_position.y, xrack.Length(0))
            with self.assertRaises(TypeError):
                ui.set("offset", 4.0)
            with self.assertRaisesRegex(RuntimeError, "initialized only once"):
                ui.reset("offset")
            self.assertEqual(ui.get("offset"), xrack.Length(48))

            icon = path.with_suffix(".svg")
            icon.write_text(
                '<svg xmlns="http://www.w3.org/2000/svg" width="2" height="3"/>',
                encoding="utf-8",
            )
            ui.set("icon", xrack.Image.from_file(icon))
            image = ui.get("icon")
            assert isinstance(image, xrack.Image)
            self.assertEqual(image.size, (2, 3))

            row = xrack.Record(
                "SearchRow", {"label": "typed", "color": ink, "direction": ui.get("direction")}
            )
            ui.set("rows", xrack.RecordList("SearchRow", [row]))
            rows = ui.get("rows")
            assert isinstance(rows, xrack.RecordList)
            self.assertEqual(rows[-1]["color"], ink)
            self.assertEqual(rows[0].fields(), row.fields())
            invalid = xrack.Record(
                "SearchRow", {"label": 9, "color": ink, "direction": ui.get("direction")}
            )
            with self.assertRaisesRegex(RuntimeError, r"\.label: expected String"):
                ui.set("rows", xrack.RecordList("SearchRow", [invalid]))
            record_model = ui.record_model("rows")
            record_model.append(row)
            with self.assertRaisesRegex(RuntimeError, r"\.label: expected String"):
                record_model[0] = invalid
            self.assertEqual(record_model[0]["label"], "typed")
            record_model[0] = xrack.Record(
                "SearchRow", {"label": "updated", "color": ink, "direction": ui.get("direction")}
            )
            next_rows = ui.get("rows")
            assert isinstance(next_rows, xrack.RecordList)
            self.assertEqual(next_rows[0]["label"], "updated")
            self.assertEqual(rows[0]["label"], "typed")
            del record_model[-1]
            self.assertEqual(len(record_model), 1)

            point = xrack.TouchPoint(
                1, xrack.Length(4), xrack.Length(8), xrack.Length(1), xrack.Length(2), True
            )
            ui.set("contacts", xrack.TouchPoints([point]))
            contacts = ui.get("contacts")
            assert isinstance(contacts, xrack.TouchPoints)
            self.assertEqual(contacts.snapshot(), [point])

            def inspect_key(event: xrack.KeyEvent) -> xrack.EventResult:
                self.assertEqual(event.key, "Enter")
                self.assertTrue(event.modifiers.shift)
                return xrack.EventResult.Accept

            ui.on("inspect-key", inspect_key)
            event = xrack.KeyEvent(
                "Enter", "", xrack.KeyModifiers(False, True, False, False, False), False
            )
            self.assertEqual(ui.invoke("inspect-key", event), xrack.EventResult.Accept)
            ui.on("recolor", lambda color: color)
            self.assertEqual(ui.invoke("recolor", accent), accent)

            model = ui.string_model("names")
            model.append("two")
            model[0] = "updated"
            self.assertEqual(ui.get("names"), ["updated", "two"])
            self.assertEqual(ui.get("count"), 2)
            del model[-1]
            self.assertEqual(ui.get("count"), 1)

    def test_generate_typed_component(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            runtime, stub = generate(Path(sys.argv[1]), Path(directory) / "async_ui.pyi")
            declarations = stub.read_text(encoding="utf-8")
            self.assertIn("def query(self) -> str", declarations)
            self.assertIn("def results(self) -> list[str]", declarations)
            self.assertIn(
                "def on_search(self, handler: Callable[[str], None | Awaitable[None]])",
                declarations,
            )
            app = runpy.run_path(str(runtime))["AsyncDemo"]()
            app.query = "typed"
            app.on_search(lambda query: setattr(app, "results", [query]))
            app.search(app.query)
            self.assertEqual(app.results, ["typed"])


if __name__ == "__main__":
    unittest.main(argv=sys.argv[:1])
