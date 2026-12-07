"""Test default network changes and monitor cancellation with two Android APKs."""

import argparse
import re
from pathlib import Path
from xml.etree import ElementTree

from examples.android.uiautomator import Device


def set_connectivity(device: Device, *, online: bool) -> None:
    if online:
        device.call("shell", "cmd", "connectivity", "airplane-mode", "disable")
        device.call("shell", "svc", "wifi", "enable")
        device.call("shell", "svc", "data", "enable")
    else:
        device.call("shell", "cmd", "connectivity", "airplane-mode", "enable")
        device.call("shell", "svc", "wifi", "disable")
        device.call("shell", "svc", "data", "disable")


def sample_count(device: Device) -> int:
    device.call("shell", "uiautomator", "dump", device.dump)
    xml = device.call("exec-out", "cat", device.dump)
    for node in ElementTree.fromstring(xml).iter("node"):
        text = node.get("text") or node.get("content-desc") or ""
        if match := re.fullmatch(r"Samples: (\d+)", text):
            return int(match.group(1))
    raise AssertionError("The network sample count is missing")


def verify(
    device: Device, package: str, activity: str, extras: tuple[str, ...]
) -> None:
    set_connectivity(device, online=True)
    device.call("shell", "am", "force-stop", package)
    device.call("shell", "am", "start", "-W", "-n", f"{package}/{activity}", *extras)
    try:
        device.find("Network path: Available")
        device.find("Metered: Yes", "Metered: No")
        initial = sample_count(device)

        set_connectivity(device, online=False)
        device.find("Network path: Unavailable")
        device.find("Metered: Unknown")
        set_connectivity(device, online=True)
        device.find("Network path: Available")
        resumed = sample_count(device)
        if resumed < initial + 2:
            raise AssertionError(
                f"Expected offline and online samples, got {initial} → {resumed}"
            )

        device.tap("Stop monitoring")
        device.find("Monitor: Stopped")
        stopped = sample_count(device)
        set_connectivity(device, online=False)
        device.find("Network path: Available")
        if (current := sample_count(device)) != stopped:
            raise AssertionError(
                f"Stopped monitor received another sample: {stopped} → {current}"
            )
        print(f"PASS {package}: network loss, restoration and cancellation")
    finally:
        device.call("shell", "am", "force-stop", package)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--embedded-apk", type=Path, required=True)
    args = parser.parse_args()
    device = Device(args.adb, args.serial)
    airplane = device.call("shell", "cmd", "connectivity", "airplane-mode").strip()
    wifi = device.call("shell", "settings", "get", "global", "wifi_on")
    cellular = device.call("shell", "settings", "get", "global", "mobile_data")
    try:
        device.call("install", "-r", str(args.apk.resolve()))
        device.call("install", "-r", str(args.embedded_apk.resolve()))
        verify(
            device, "dev.xrack.mobile_network", "dev.xrack.platform.XRackActivity", ()
        )
        verify(
            device,
            "dev.xrack.sdk.consumer",
            ".EmbeddedActivity",
            ("--ez", "xrack-network", "true"),
        )
    finally:
        device.call(
            "shell",
            "cmd",
            "connectivity",
            "airplane-mode",
            "enable" if airplane == "enabled" else "disable",
        )
        device.call(
            "shell", "svc", "wifi", "enable" if wifi in ("1", "2") else "disable"
        )
        device.call("shell", "svc", "data", "disable" if cellular == "0" else "enable")


if __name__ == "__main__":
    main()
