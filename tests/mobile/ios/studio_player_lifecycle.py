"""Exercise an installed game through background and restart without XCTest injection."""

from __future__ import annotations

import json
import os
from pathlib import Path
import plistlib
import subprocess
import sys
from tempfile import TemporaryDirectory
import time
import uuid


def sim(*args: str, check: bool = True) -> str:
    result = subprocess.run(
        ["xcrun", "simctl", *args], capture_output=True, text=True, timeout=120
    )
    if check and result.returncode:
        raise RuntimeError(f"simctl {args[0]}: {result.stderr.strip()}")
    return result.stdout.strip()


def alive(pid: int) -> None:
    os.kill(pid, 0)


def launch(device: str, bundle: str) -> int:
    return int(sim("launch", device, bundle).rsplit(":", 1)[1])


def save_tick(directory: Path, previous: int, pid: int) -> int:
    deadline = time.monotonic() + 12
    while time.monotonic() < deadline:
        alive(pid)
        for slot in directory.rglob("saves/*.xrsave"):
            state = json.loads(slot.read_bytes())
            if state["tick"] > previous:
                return int(state["tick"])
        time.sleep(0.2)
    raise RuntimeError(f"Expected an advancing checkpoint after tick {previous}")


def run(app: Path, device: str) -> None:
    info = plistlib.loads((app / "Info.plist").read_bytes())
    bundle = info["CFBundleIdentifier"]
    sim("install", device, str(app))
    root = Path(sim("get_app_container", device, bundle, "data"))
    marker = root / "tmp" / ".xrack-await-frame"
    marker.parent.mkdir(exist_ok=True)
    marker.touch()
    pid = launch(device, bundle)
    deadline = time.monotonic() + 45
    while not marker.with_name(f".xrack-frame-{pid}").exists():
        alive(pid)
        if time.monotonic() >= deadline:
            raise RuntimeError("No surface submission after launch")
        time.sleep(0.2)
    tick = 0
    for cycle in range(3):
        time.sleep(2)
        sim("launch", device, "com.apple.Preferences")
        saved = save_tick(root, tick, pid)
        time.sleep(1.5)
        if launch(device, bundle) != pid:
            raise RuntimeError("Foreground activation replaced the running process")
        print(f"Foreground cycle {cycle + 1} restored process {pid} at tick {saved}")
        tick = saved
    sim("terminate", device, bundle)
    fresh = launch(device, bundle)
    if fresh == pid:
        raise RuntimeError("Expected a new application process")
    time.sleep(3)
    sim("launch", device, "com.apple.Preferences")
    restored = save_tick(root, tick, fresh)
    print(f"New process {fresh} advanced from saved tick {tick} to {restored}")


def main() -> None:
    with TemporaryDirectory() as temp:
        # rules_apple maps rootpath to the launcher. The archive is its
        # sibling in runfiles. Accept a standalone IPA path as well.
        archive = Path(sys.argv[1]).with_suffix(".ipa").resolve(strict=True)
        subprocess.run(["ditto", "-xk", str(archive), temp], check=True)
        (app,) = (Path(temp) / "Payload").glob("*.app")
        name = f"XRack lifecycle {uuid.uuid4()}"
        device = sim(
            "create",
            name,
            os.environ.get(
                "XRACK_SIM_DEVICE", "com.apple.CoreSimulator.SimDeviceType.iPhone-16"
            ),
            os.environ.get(
                "XRACK_SIM_RUNTIME", "com.apple.CoreSimulator.SimRuntime.iOS-18-2"
            ),
        )
        uuid.UUID(device)
        try:
            sim("boot", device)
            sim("bootstatus", device)
            run(app, device)
        finally:
            sim("shutdown", device, check=False)
            sim("delete", device)


if __name__ == "__main__":
    main()
