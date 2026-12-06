"""ADB and UI Automator operations shared by Android example tests."""

from __future__ import annotations

import os
import re
import subprocess
import time
import xml.etree.ElementTree as ET
from pathlib import Path


class Device:
    def __init__(self, adb: Path, serial: str) -> None:
        self.adb = adb.resolve()
        self.serial = serial
        self.dump = f"/data/local/tmp/xrack-ui-{os.getpid()}.xml"

    def call(self, *args: str) -> str:
        return subprocess.check_output(
            [str(self.adb), "-s", self.serial, *args], text=True, timeout=30
        ).strip()

    def find(self, *labels: str) -> tuple[int, int]:
        expected = {label.casefold() for label in labels}
        deadline = time.monotonic() + 25
        last_labels: list[str] = []
        while time.monotonic() < deadline:
            result = self.call("shell", "uiautomator", "dump", self.dump)
            if "dumped to" not in result:
                time.sleep(0.2)
                continue
            root = ET.fromstring(self.call("exec-out", "cat", self.dump))
            last_labels = []
            for element in root.iter("node"):
                label = element.get("text") or element.get("content-desc") or ""
                if label:
                    last_labels.append(label)
                if label.casefold() in expected and element.get("enabled") == "true":
                    left, top, right, bottom = map(
                        int, re.findall(r"\d+", element.attrib["bounds"])
                    )
                    if right > left and bottom > top:
                        print(f"PASS Android {label}", flush=True)
                        return ((left + right) // 2, (top + bottom) // 2)
        raise AssertionError(f"Missing {labels!r}; visible labels: {last_labels!r}")

    def tap(self, *labels: str) -> None:
        x, y = self.find(*labels)
        self.call("shell", "input", "tap", str(x), str(y))
