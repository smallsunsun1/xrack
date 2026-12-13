"""Exercise Android's native session snapshots in the standalone sample."""

import argparse
from pathlib import Path

from examples.android.uiautomator import Device

PACKAGE = "dev.xrack.mobile_session"
ACTIVITY = f"{PACKAGE}/dev.xrack.platform.XRackActivity"
HOME_LINK = "xrack-session://home"


def resume(device: Device, *, open_home: bool = False) -> None:
    intent = ("-a", "android.intent.action.VIEW", "-d", HOME_LINK) if open_home else ()
    device.call(
        "shell",
        "am",
        "start",
        "-W",
        "--activity-reorder-to-front",
        *intent,
        "-n",
        ACTIVITY,
    )


def background(device: Device) -> None:
    device.call("shell", "input", "keyevent", "KEYCODE_HOME")


def verify_cleared_draft(device: Device, transient: int) -> None:
    device.find("Draft: []")
    device.find("Saved count: 18")
    device.find("Orders: 0")
    device.find("Restoration home")
    device.find(f"Transient: {transient}")


def verify(device: Device) -> None:
    device.call("shell", "am", "force-stop", PACKAGE)
    resume(device)
    device.find("Restoration home")
    device.find("Transient: 0")
    original_pid = device.call("shell", "pidof", PACKAGE)
    device.tap("Order history")
    device.find("Restoration history")
    device.tap("Jump to order 40")
    _, reading_y = device.find("Order 41")
    device.tap("Prepare draft")
    device.find("Restoration details")
    device.find("Order ID: 42")
    device.find("Transient: 1")

    background(device)
    resume(device)
    device.find("Transient: 1")
    device.find("Restoration details")
    if device.call("shell", "pidof", PACKAGE) != original_pid:
        raise AssertionError("The live-resume check created another process")

    device.kill_background_process(PACKAGE)
    resume(device)
    device.find("Draft: [草稿🚀]")
    device.find("Saved count: 17")
    device.find("Orders: 1")
    device.find("Restoration details")
    device.find("Order ID: 42")
    device.find("Transient: 0")
    restored_pid = device.call("shell", "pidof", PACKAGE)
    if not restored_pid or restored_pid == original_pid:
        raise AssertionError("The restored activity must run in a new process")
    device.call("shell", "input", "keyevent", "KEYCODE_BACK")
    device.find("Restoration history")
    _, restored_y = device.find("Order 41")
    assert abs(reading_y - restored_y) <= 2, (reading_y, restored_y)
    print(f"PASS standalone archive row restored at y={restored_y}")
    print(
        f"PASS native Android live resume and process restoration ({original_pid} → {restored_pid})"
    )

    device.kill_background_process(PACKAGE)
    resume(device, open_home=True)
    device.find("Link saw draft: [草稿🚀]")
    device.find("Draft: [草稿🚀]")
    device.find("Orders: 1")
    device.find("Restoration home")
    linked_pid: str = device.call("shell", "pidof", PACKAGE)
    if not linked_pid or linked_pid in (original_pid, restored_pid):
        raise AssertionError("The startup link must open in a new process")
    print("PASS Android delivered the launch URL against the restored draft")

    device.tap("Clear draft")
    verify_cleared_draft(device, transient=1)
    background(device)
    resume(device)
    verify_cleared_draft(device, transient=1)
    if device.call("shell", "pidof", PACKAGE) != linked_pid:
        raise AssertionError("The cleared draft did not resume in the same process")

    device.kill_background_process(PACKAGE)
    resume(device)
    verify_cleared_draft(device, transient=0)
    cleared_pid: str = device.call("shell", "pidof", PACKAGE)
    if not cleared_pid or cleared_pid in (original_pid, restored_pid, linked_pid):
        raise AssertionError("The cleared snapshot must restore into another process")
    print(
        f"PASS Android restored the cleared draft and new revision ({linked_pid} → {cleared_pid})"
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    args = parser.parse_args()
    if not args.serial.startswith("emulator-"):
        parser.error("Use a dedicated Android emulator for the process-death scenario.")
    device = Device(args.adb, args.serial)
    device.call("install", "-r", str(args.apk.resolve()))
    verify(device)


if __name__ == "__main__":
    main()
