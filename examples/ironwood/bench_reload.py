#!/usr/bin/env python3
"""Measure IPC 2 actor edits with asset reuse and a full asset upload."""

from __future__ import annotations

import argparse
import json
import math
import statistics
import struct
import subprocess
import time
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent
CHUNK = 1024 * 1024


def encode(payload: Any) -> bytes:
    return json.dumps(payload, separators=(",", ":"), ensure_ascii=False).encode()


class Pipe:
    def __init__(self, host: Path) -> None:
        self.player = subprocess.Popen(
            [str(host.resolve()), "--studio-ipc"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
        )
        self.sent = 0

    def request(
        self, op: str, data: bytes = b"", **fields: Any
    ) -> tuple[dict[str, Any], bytes]:
        header = encode({"op": op, **fields})
        stdin, stdout = self.player.stdin, self.player.stdout
        if stdin is None or stdout is None:
            raise RuntimeError("Missing player streams")
        self.sent += len(header) + len(data) + 8
        stdin.write(struct.pack("<II", len(header), len(data)) + header + data)
        stdin.flush()
        size, length = struct.unpack("<II", stdout.read(8))
        if not 1 <= size <= 32768 or length > 4 * CHUNK:
            raise RuntimeError("Invalid response size")
        message = json.loads(stdout.read(size))
        body = stdout.read(length)
        if len(body) != length or message["op"] == "error":
            raise RuntimeError(message.get("message", "Incomplete response"))
        return message, body

    def upload(self, models: dict[str, bytes]) -> None:
        assets = {
            key: {"file": "assets/" + key, "inputs": ["assets/" + key], "revision": 1}
            for key in models
        }
        self.request("prepare_assets", encode({"version": 1, "assets": assets}))
        for index, content in enumerate([b"", *models.values()]):
            for offset in range(0, max(1, len(content)), CHUNK):
                self.request(
                    "asset_part",
                    content[offset : offset + CHUNK],
                    index=index,
                    offset=offset,
                    size=len(content),
                )


def scene(projection: bytes, script: str, scale: int) -> bytes:
    draft = json.loads(projection)
    hero = next(row for row in draft["layers"][0]["objects"] if row["type"] == "hero")
    properties = draft.setdefault("properties", [])
    record = next((p for p in properties if p["name"] == "xrack.scene.v1"), None)
    if record is None:
        record = {"name": "xrack.scene.v1", "type": "string", "value": "{}"}
        properties.append(record)
    state = json.loads(record["value"])
    state.setdefault("components", {}).setdefault(str(hero["id"]), {})["XRack"] = {
        "blueprint": "",
        "parameters": "",
        "shared": "",
        "source": script.replace("angle, 100", f"angle, {scale}"),
    }
    state.setdefault("prefabs", [])
    state.setdefault("instances", [])
    record["value"] = encode(state).decode()
    return encode(draft)


def measure(
    host: Path, reuse: bool, models: dict[str, bytes], count: int
) -> list[tuple[float, int]]:
    pipe = Pipe(host)
    try:
        offer = {
            "version": 2,
            "game": "ironwood",
            "build": "reload-benchmark",
            "capabilities": [
                "simulation",
                "png",
                "objects",
                "object-edit",
                "scene",
                "worldmap-workbench",
                "authored-simulation",
                "live-simulation",
            ],
        }
        pipe.request("hello", offer=offer)
        initial = (ROOT / "samples/linked-project/Duskridge.tmj").read_bytes()
        reply, _ = pipe.request("open", initial, schema=1)
        world = reply["view"]["world"]
        _, projection = pipe.request("checkout", world=world, copy=False)
        script = (
            ROOT.parents[1] / "crates/xrack-game-editor/src/logic/actor.xr"
        ).read_text(encoding="utf-8")
        pipe.upload(models)
        reply, _ = pipe.request("trial", scene(projection, script, 150), world=world)
        trial = reply["view"]["world"]
        reply, _ = pipe.request("step", seq=1, slot=0, steps=3, events=[])
        sample = reply["view"]["simulation"]
        measurements: list[tuple[float, int]] = []
        for index in range(count + 2):
            scale = 151 + index % 40
            body = scene(projection, script, scale)
            pipe.sent = 0
            start = time.perf_counter_ns()
            if not reuse:
                pipe.upload(models)
            reply, _ = pipe.request(
                "reconfigure",
                body,
                world=trial,
                revision=sample["controls"]["revision"],
                reuse=reuse,
                scene_len=len(body),
            )
            elapsed = (time.perf_counter_ns() - start) / 1e6
            sample = reply["view"]["simulation"]
            if sample["tick"] != 7 or not math.isclose(
                sample["sample"]["scale"], scale / 100, abs_tol=1e-8
            ):
                raise RuntimeError(f"Unexpected pose after reload: {sample}")
            if index >= 2:
                measurements.append((elapsed, pipe.sent))
        pipe.request("close")
        pipe.player.wait(timeout=10)
        return measurements
    finally:
        if pipe.player.poll() is None:
            pipe.player.kill()
            pipe.player.wait()


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("host", type=Path)
    parser.add_argument(
        "--samples", type=int, default=12, choices=range(1, 201), metavar="N"
    )
    args = parser.parse_args()
    models = {
        f.name: f.read_bytes() for f in sorted((ROOT / "assets").glob("hero_*.glb"))
    }
    print(f"{len(models)} models, {sum(map(len, models.values()))} bytes")
    readings: dict[bool, list[tuple[float, int]]] = {False: [], True: []}
    for reuse in (False, True, True, False):
        readings[reuse].extend(measure(args.host, reuse, models, args.samples))
    for reuse, rows in readings.items():
        times = sorted(latency for latency, _ in rows)
        p95 = times[math.ceil(0.95 * len(times)) - 1]
        print(
            f"IPC 2 reuse={reuse} n={len(times)} median={statistics.median(times):.2f} ms "
            f"p95={p95:.2f} ms median request={statistics.median(n for _, n in rows):,.0f} bytes"
        )


if __name__ == "__main__":
    main()
