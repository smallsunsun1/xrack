"""Check that Android can persist sample credentials and only writes encrypted bytes."""

from __future__ import annotations

import argparse
import subprocess
from pathlib import Path

from examples.android.uiautomator import Device

PACKAGE: str = "dev.xrack.mobile_credentials"
ACTIVITY: str = f"{PACKAGE}/dev.xrack.platform.XRackActivity"
RECORDS: str = "no_backup/xrack-credentials"


def tap_and_wait(device: Device, action: str, status: str) -> None:
    device.tap(action)
    device.find(status)


def record_path(device: Device) -> str:
    (name,) = device.call("shell", "run-as", PACKAGE, "ls", RECORDS).splitlines()
    return f"{RECORDS}/{name}"


def read_record(device: Device) -> bytes:
    record = bytes.fromhex(
        device.call("shell", "run-as", PACKAGE, "od", "-An", "-tx1", record_path(device))
    )
    assert b"xrack-demo" not in record
    return record


def corrupt_record(device: Device) -> None:
    record = read_record(device)
    subprocess.run(
        [
            str(device.adb), "-s", device.serial, "shell", "-T", "run-as", PACKAGE,
            "dd", f"of={record_path(device)}", "bs=1", f"seek={len(record) - 1}",
            "conv=notrunc",
        ],
        input=bytes([record[-1] ^ 1]),
        check=True,
        timeout=10,
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", required=True, type=Path)
    parser.add_argument("--apk", required=True, type=Path)
    parser.add_argument("--serial", required=True)
    args = parser.parse_args()
    device = Device(args.adb, args.serial)
    device.call("install", "-r", str(args.apk.resolve()))
    try:
        device.call("shell", "am", "start", "-W", "-n", ACTIVITY)
        tap_and_wait(device, "Remove credential", "Credential removed")
        tap_and_wait(device, "Read credential", "No credential saved")
        tap_and_wait(device, "Save sample", "Sample saved")
        first = read_record(device)
        tap_and_wait(device, "Read credential", "Sample credential found")
        tap_and_wait(device, "Save sample", "Sample saved")
        second = read_record(device)
        assert len(first) == len(second) and first != second
        tap_and_wait(device, "Replace sample", "Replacement saved")
        device.call("shell", "am", "force-stop", PACKAGE)
        device.call("shell", "am", "start", "-W", "-n", ACTIVITY)
        tap_and_wait(device, "Read credential", "Replacement credential found")
        corrupt_record(device)
        tap_and_wait(
            device, "Read credential", "Android credential storage failed (AEADBadTagException)."
        )
        tap_and_wait(device, "Remove credential", "Credential removed")
        tap_and_wait(device, "Read credential", "No credential saved")
        assert not device.call("shell", "run-as", PACKAGE, "ls", RECORDS)
        tap_and_wait(device, "Remove credential", "Credential removed")
    finally:
        device.call("shell", "am", "force-stop", PACKAGE)
        device.call("shell", "rm", "-f", device.dump)


if __name__ == "__main__":
    main()
