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

    def call(self, *args: str, timeout: float = 30.0) -> str:
        return subprocess.check_output(
            [str(self.adb), "-s", self.serial, *args], text=True, timeout=timeout
        ).strip()

    def kill_background_process(self, package: str, timeout: float = 15.0) -> None:
        self.call("shell", "input", "keyevent", "KEYCODE_HOME")
        deadline: float = time.monotonic() + timeout
        while True:
            self.call("shell", "am", "kill", package)
            if not self.call("shell", "pidof", package, "||", "true"):
                return
            if time.monotonic() >= deadline:
                raise AssertionError(
                    f"Android kept the background process {package} alive"
                )
            time.sleep(0.2)

    def find(self, *labels: str) -> tuple[int, int]:
        return self.find_label(*labels)[1]

    def wait_keyboard_visible(self, expected: bool, timeout: float = 10) -> None:
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            state = self.call("shell", "dumpsys", "input_method")
            shown = re.search(r"\bmInputShown=(true|false)\b", state)
            if shown and (shown.group(1) == "true") == expected:
                return
            time.sleep(0.2)
        raise AssertionError(f"Expected Android keyboard visibility: {expected}")

    def wait_activity_stopped(self, target: str, timeout: float = 15) -> None:
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            activities = self.call("shell", "dumpsys", "activity", "activities")
            if any(
                target in record and re.search(r"\bstate=STOPPED\b", record)
                for record in re.split(r"\* Hist +#", activities)[1:]
            ):
                return
            time.sleep(0.2)
        raise AssertionError(f"{target} did not reach Android's stopped state.")

    def find_label(
        self, *labels: str, timeout: float = 25.0, require_enabled: bool = True
    ) -> tuple[str, tuple[int, int]]:
        expected = {label.casefold() for label in labels}
        deadline = time.monotonic() + timeout
        last_labels: list[str] = []
        while time.monotonic() < deadline:
            result = self.call("shell", "uiautomator", "dump", self.dump)
            if "dumped to" not in result:
                time.sleep(0.2)
                continue
            root = ET.fromstring(self.call("exec-out", "cat", self.dump))
            last_labels = []
            for element in root.iter("node"):
                alternatives = [
                    value
                    for value in (element.get("text"), element.get("content-desc"))
                    if value
                ]
                last_labels.extend(alternatives)
                label = next(
                    (value for value in alternatives if value.casefold() in expected),
                    None,
                )
                if label is not None and (
                    not require_enabled or element.get("enabled") == "true"
                ):
                    left, top, right, bottom = map(
                        int, re.findall(r"\d+", element.attrib["bounds"])
                    )
                    if right > left and bottom > top:
                        print(f"PASS Android {label}", flush=True)
                        return label, ((left + right) // 2, (top + bottom) // 2)
        raise AssertionError(f"Missing {labels!r}; visible labels: {last_labels!r}")

    def tap(self, *labels: str, require_enabled: bool = True) -> None:
        _, (x, y) = self.find_label(*labels, require_enabled=require_enabled)
        self.call("shell", "input", "tap", str(x), str(y))
