import copy
import unittest

import rdg_replay


def fixture() -> dict:
    tasks = []
    for i, (resource, mode, deps) in enumerate(
        [(0, "StorageWrite", []), (0, "StorageRead", [0]), (1, "Write", [1])]
    ):
        tasks.append(
            {
                "id": i,
                "wave": i,
                "pipe": "Compute" if i == 0 else "Graphics",
                "queue": "Compute" if i == 0 else "Primary",
                "recorded": False,
                "uses": [{"resource": resource, "access": mode, "start": 0, "end": 8}],
                "discard": [],
                "dependencies": deps,
                "waits": [0] if i == 1 else [],
                "causes": [
                    {"source": d, "cause": "alias" if i == 2 else "RAW"} for d in deps
                ],
                "read_bytes": 8 if i == 1 else 0,
                "write_bytes": 0 if i == 1 else 8,
                "transitions": [
                    {
                        "resource": resource,
                        "start": 0,
                        "end": 8,
                        "from": "StorageWrite" if i == 1 else None,
                        "to": mode,
                        "alias": 0 if i == 2 else None,
                    }
                ],
            }
        )
    resources = [
        {
            "id": i,
            "first": i * 2,
            "last": 1 + i,
            "slot": 0,
            "bytes": 8,
            "units": 8,
            "kind": "Buffer { bytes: 8 }",
            "imported": False,
            "exported": False,
        }
        for i in range(2)
    ]
    return {
        "tasks": tasks,
        "resources": resources,
        "culled": [],
        "logical_bytes": 16,
        "allocated_bytes": 8,
        "metrics": {
            "read_bytes": 8,
            "write_bytes": 16,
            "transitions": 3,
            "waits": 1,
            "recorded": 0,
            "slots": [{"id": 0, "bytes": 8, "resources": [0, 1]}],
        },
    }


class ReplayTest(unittest.TestCase):
    def test_frame_memory_accounts_for_heap_replacement_and_queue_caps(self) -> None:
        event = {
            "compute_limit": 64,
            "transfer_limit": 16,
            "transient_target": 112,
            "total_target": 128,
            "memory": {
                "image_bytes": 192,
                "native_payload": 160,
                "native_bytes": 64,
                "native_separate": 180,
                "recycled_bytes": 64,
                "frame_input_bytes": 8,
                "buffer_bytes": 8,
                "primary_bytes": 112,
                "compute_bytes": 16,
                "transfer_bytes": 16,
                "total_bytes": 128,
                "over_target": 0,
            },
        }
        rdg_replay.check_frame_memory(event)
        for key in (
            "total_bytes",
            "native_payload",
            "recycled_bytes",
            "transfer_bytes",
        ):
            bad = copy.deepcopy(event)
            bad["memory"][key] += 1
            with self.subTest(field=key), self.assertRaises(ValueError):
                rdg_replay.check_frame_memory(bad)
        with self.assertRaisesRegex(ValueError, "budget"):
            rdg_replay.check_frame_memory(dict(event, total_target=100))

    def test_intervals_and_frame_limits(self) -> None:
        data = {
            "format": "xrack.rdg.v4",
            "issues": [],
            "pending_workers": 0,
            "graphs": [{"scope": "bg", "plan": fixture()}] * 2,
        }
        current = rdg_replay.reports(data, None, "bg")
        self.assertEqual(len(current), 2)
        baseline = copy.deepcopy(current)
        baseline[(1, "bg", 0)]["allocated_bytes"] += 4
        rows = rdg_replay.compare(current, baseline, {"allocated_bytes": 8})
        self.assertEqual(rows[0]["delta"]["allocated_bytes"], -4)
        with self.assertRaisesRegex(ValueError, "exceeds"):
            rdg_replay.compare(current, None, {"allocated_bytes": 7})
        with self.assertRaises(ValueError):
            rdg_replay.compare(current, {}, {})

    def test_missing_dependency_and_uninitialized_reads(self) -> None:
        p = fixture()
        p["tasks"][1].update(dependencies=[], waits=[], causes=[], wave=0)
        with self.assertRaisesRegex(ValueError, "missing producer"):
            rdg_replay.replay_plan(p)
        p = fixture()
        p["tasks"][0]["uses"][0]["end"] = 4
        p["tasks"][0]["transitions"][0]["end"] = 4
        with self.assertRaisesRegex(ValueError, "unavailable version"):
            rdg_replay.replay_plan(p)

    def test_a_logical_edge_alone_cannot_advance_the_other_clock(self) -> None:
        plan = fixture()
        plan["tasks"][1]["waits"] = []
        plan["metrics"]["waits"] = 0
        with self.assertRaisesRegex(ValueError, "missing queue wait"):
            rdg_replay.replay_plan(plan)

    def test_early_reuse_and_invisible_versions(self) -> None:
        p = fixture()
        p["tasks"][2].update(
            queue="Compute", pipe="Compute", dependencies=[], causes=[], wave=0
        )
        with self.assertRaisesRegex(ValueError, "not retired"):
            rdg_replay.replay_plan(p)
        p = fixture()
        p["resources"][0]["last"] = 0
        with self.assertRaisesRegex(ValueError, "lifetime"):
            rdg_replay.replay_plan(p)
        p = fixture()
        p["tasks"][0]["discard"] = [0]
        with self.assertRaisesRegex(ValueError, "unavailable version"):
            rdg_replay.replay_plan(p)

    def test_transition_coverage_access_and_previous_owner(self) -> None:
        for index, field_name, value in (
            (0, "start", 1),
            (1, "end", 7),
            (1, "from", None),
            (1, "to", "Uniform"),
            (1, "alias", 0),
            (2, "alias", None),
            (2, "alias", 1),
        ):
            p = fixture()
            p["tasks"][index]["transitions"][0][field_name] = value
            with self.assertRaisesRegex(ValueError, "wrong transition"):
                rdg_replay.replay_plan(p)
        p = fixture()
        t = p["tasks"][0]["transitions"]
        t.append(dict(t[0], start=4))
        p["metrics"]["transitions"] += 1
        with self.assertRaisesRegex(ValueError, "overlapping transitions"):
            rdg_replay.replay_plan(p)
        t[0]["end"] = 4
        self.assertEqual(rdg_replay.replay_plan(p)["transitions"], 4)
        p["tasks"][1]["transitions"].clear()
        p["metrics"]["transitions"] -= 1
        with self.assertRaisesRegex(ValueError, "wrong transition"):
            rdg_replay.replay_plan(p)

    def test_repeated_reads_must_observe_previous_layout(self) -> None:
        cell = rdg_replay.Cell()
        cell.visit(0, set(), "Sample", True, False)
        cell.visit(1, {0}, "CopySrc", True, False)
        with self.assertRaisesRegex(ValueError, "outstanding read layout"):
            cell.visit(2, set(), "CopySrc", True, False)
        cell.visit(2, {0}, "CopySrc", True, False)
        cell.visit(3, {0, 1, 2}, "CopyDst", True, False)
        cell.visit(4, {3}, "Sample", True, False)

    def test_bad_queue_edges_units_and_totals(self) -> None:
        for key, value in [("queue", "Video"), ("recorded", True), ("waits", [3])]:
            p = fixture()
            p["tasks"][0][key] = value
            with self.assertRaises(ValueError):
                rdg_replay.replay_plan(p)
        for key in ("units", "bytes"):
            p = fixture()
            p["resources"][0][key] = 7
            with self.assertRaises(ValueError):
                rdg_replay.replay_plan(p)


if __name__ == "__main__":
    unittest.main()
