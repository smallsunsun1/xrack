"""Set power policy and thermal state on a dedicated Android emulator."""

import argparse
from pathlib import Path

from examples.android.uiautomator import Device

PACKAGE = "dev.xrack.mobile_power"


def verify(device: Device) -> None:
    try:
        device.call("shell", "dumpsys", "battery", "unplug")
        device.call("shell", "cmd", "power", "set-mode", "0")
        device.call("shell", "cmd", "thermalservice", "override-status", "0")
        device.call(
            "shell",
            "am",
            "start",
            "-W",
            "-n",
            f"{PACKAGE}/dev.xrack.platform.XRackActivity",
        )
        device.find("Thermal: Nominal")
        device.find("Power saver: Off")

        device.call("shell", "cmd", "thermalservice", "override-status", "3")
        device.find("Thermal: Serious")
        device.call("shell", "cmd", "power", "set-mode", "1")
        device.find("Power saver: On")

        device.tap("Stop monitoring")
        device.find("Monitoring stopped")
        device.call("shell", "cmd", "power", "set-mode", "0")
        device.call("shell", "cmd", "thermalservice", "override-status", "4")
        device.find("Power saver: On")
        device.find("Thermal: Serious")
        print("PASS app received thermal and power changes and stopped observing")
    finally:
        device.call("shell", "am", "force-stop", PACKAGE)
        device.call("shell", "cmd", "power", "set-mode", "0")
        device.call("shell", "cmd", "thermalservice", "reset")
        device.call("shell", "dumpsys", "battery", "reset")
        device.call("shell", "rm", "-f", device.dump)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    args = parser.parse_args()
    if not args.serial.startswith("emulator-"):
        parser.error("this test requires a dedicated Android emulator")
    device = Device(args.adb, args.serial)
    device.call("shell", "am", "force-stop", PACKAGE)
    device.call("install", "-r", str(args.apk.resolve()))
    verify(device)


if __name__ == "__main__":
    main()
