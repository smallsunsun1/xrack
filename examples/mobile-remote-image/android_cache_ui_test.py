"""Verify Android network image caching and activity background recovery."""

from __future__ import annotations

import argparse
from _thread import LockType
from collections import Counter
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Lock, Thread
from time import monotonic, sleep

from examples.android.uiautomator import Device

PACKAGE: str = "dev.xrack.remote_image"
ACTIVITY: str = f"{PACKAGE}/dev.xrack.platform.XRackActivity"
IMAGE: bytes = (
    b'<svg xmlns="http://www.w3.org/2000/svg" width="8" height="4">'
    b'<rect width="8" height="4" fill="#2677df"/></svg>'
)
CACHED: str = "/cached.svg"
UNCACHED: str = "/no-store.svg"


def verify(device: Device, origin: str, requests: Counter[str], lock: LockType) -> None:
    def start() -> None:
        device.call("shell", "am", "force-stop", PACKAGE)
        device.call("shell", "am", "start", "-W", "-n", ACTIVITY)
        device.find("Enter an image URL")

    def enter(path: str) -> None:
        device.tap("Image URL")
        device.call("shell", "input", "text", f"{origin}{path}")
        device.call("shell", "input", "keyevent", "KEYCODE_BACK")

    def load_and_clear() -> None:
        device.tap("Load image")
        device.find("Image ready")
        device.tap("Clear")
        device.find("Enter an image URL")

    start()
    enter(UNCACHED)
    load_and_clear()
    load_and_clear()
    with lock:
        assert requests[UNCACHED] == 2, requests
    print("PASS Android fetched a no-store image both times", flush=True)

    start()
    enter(CACHED)
    load_and_clear()
    load_and_clear()
    with lock:
        assert requests[CACHED] == 1, requests
    print("PASS Android reloaded the view with a single HTTP GET", flush=True)

    pid: str = device.call("shell", "pidof", PACKAGE)
    assert pid, "the activity has no process"
    device.call("shell", "input", "keyevent", "KEYCODE_HOME")
    deadline: float = monotonic() + 12
    while monotonic() < deadline:
        top: str = device.call("shell", "dumpsys", "activity", "top")
        if PACKAGE not in top or "mStopped=true" in top:
            break
        sleep(0.15)
    else:
        raise AssertionError(
            "Android did not move the image activity to the background"
        )

    device.call(
        "shell", "am", "start", "-W", "--activity-reorder-to-front", "-n", ACTIVITY
    )
    device.find("Enter an image URL")
    assert device.call("shell", "pidof", PACKAGE) == pid, (
        "the activity process restarted"
    )
    load_and_clear()
    with lock:
        assert requests[CACHED] == 2, requests
    print("PASS Android discarded its cached image in the background", flush=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    args = parser.parse_args()
    if not args.serial.startswith("emulator-"):
        parser.error("this test requires a dedicated Android emulator")

    requests: Counter[str] = Counter()
    lock: LockType = Lock()

    class Images(BaseHTTPRequestHandler):
        def do_GET(self) -> None:
            if self.path not in (CACHED, UNCACHED):
                self.send_error(404)
                return
            with lock:
                requests[self.path] += 1
            self.send_response(200)
            self.send_header("Content-Type", "image/svg+xml")
            self.send_header("Content-Length", str(len(IMAGE)))
            policy: str = "public, max-age=600" if self.path == CACHED else "no-store"
            self.send_header("Cache-Control", policy)
            self.end_headers()
            self.wfile.write(IMAGE)

    device = Device(args.adb, args.serial)
    with ThreadingHTTPServer(("127.0.0.1", 0), Images) as server:
        worker = Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            device.call("install", "-r", str(args.apk.resolve()))
            verify(device, f"http://10.0.2.2:{server.server_port}", requests, lock)
        finally:
            server.shutdown()
            worker.join()
            device.call("shell", "am", "force-stop", PACKAGE)
            device.call("shell", "rm", "-f", device.dump)


if __name__ == "__main__":
    main()
