"""Reboot an Android emulator and verify the sample's native reminder recovery."""

from __future__ import annotations

import argparse
import re
import subprocess
import time
from collections.abc import Callable
from contextlib import suppress
from pathlib import Path

from examples.android.uiautomator import Device

PACKAGE: str = "dev.xrack.mobile_notifications"
ACTIVITY: str = f"{PACKAGE}/dev.xrack.platform.XRackActivity"
NOTIFICATIONS: str = "android.permission.POST_NOTIFICATIONS"


def wait_for(condition: Callable[[], bool], description: str, timeout: float) -> None:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if condition():
            return
        time.sleep(0.5)
    raise AssertionError(f"Timed out waiting for {description}")


def device_time(device: Device) -> int:
    return int(device.call("shell", "date", "+%s"))


def reboot(device: Device) -> int:
    boot_id = device.call("shell", "cat", "/proc/sys/kernel/random/boot_id")
    device.call("shell", "input", "keyevent", "KEYCODE_HOME")
    device.call("reboot")

    def booted() -> bool:
        try:
            return (
                device.call("get-state") == "device"
                and device.call("shell", "getprop", "sys.boot_completed") == "1"
                and device.call("shell", "cat", "/proc/sys/kernel/random/boot_id")
                != boot_id
            )
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
            return False

    wait_for(booted, "a new, fully booted Android kernel", timeout=120)
    device.call("shell", "wm", "dismiss-keyguard")
    return device_time(device)


def alarms(device: Device) -> list[tuple[str, int]]:
    pattern = re.compile(
        rf"^\s*(ELAPSED_WAKEUP|RTC_WAKEUP)\s+#\d+: Alarm\{{.*?"
        rf"origWhen (\d+) .* {re.escape(PACKAGE)}\}}$",
        re.MULTILINE,
    )
    return [
        (clock, int(deadline))
        for clock, deadline in pattern.findall(device.call("shell", "dumpsys", "alarm"))
    ]


def visible_notification(device: Device) -> bool:
    return any(
        "NotificationRecord" in line and PACKAGE in line and "plant-watering" in line
        for line in device.call("shell", "dumpsys", "notification").splitlines()
    )


def launch(device: Device) -> None:
    device.call("shell", "am", "start", "-W", "-f", "0x10008000", "-n", ACTIVITY)
    device.find("Local reminders")


def select_delay(device: Device, seconds: int) -> None:
    target = f"{seconds} seconds"
    device.tap("Reminder delay", "8 seconds", "30 seconds", "90 seconds")
    device.tap(target)


def test_launch_route_is_consumed_once(device: Device) -> None:
    device.call("shell", "am", "force-stop", PACKAGE)
    device.call(
        "shell",
        "am",
        "start",
        "-W",
        "-a",
        "android.intent.action.VIEW",
        "-d",
        "xrack-reminders://plants",
        "-n",
        ACTIVITY,
    )
    device.find("Opened plant reminder")
    original_pid: str = device.call("shell", "pidof", PACKAGE)
    assert original_pid
    device.kill_background_process(PACKAGE)
    device.call("shell", "am", "start", "-W", "--activity-reorder-to-front", "-n", ACTIVITY)
    device.find("No reminder opened")
    restored_pid: str = device.call("shell", "pidof", PACKAGE)
    assert restored_pid and restored_pid != original_pid
    print("PASS Android resumed the task without replaying its reminder route", flush=True)
    device.call("shell", "am", "force-stop", PACKAGE)


def test_reboot(device: Device) -> None:
    launch(device)
    device.tap("Cancel reminder")
    device.find("Reminder canceled")

    select_delay(device, 30)
    device.tap("Schedule reminder")
    device.find("Reminder scheduled")
    select_delay(device, 90)
    earliest = (device_time(device) + 90) * 1000
    device.tap("Schedule reminder")
    device.find("Reminder scheduled")
    latest = (device_time(device) + 91) * 1000
    assert [clock for clock, _ in alarms(device)] == ["ELAPSED_WAKEUP"], (
        "Replacing the pending reminder must leave just one elapsed-clock alarm."
    )

    reboot(device)
    wait_for(
        lambda: any(clock == "RTC_WAKEUP" for clock, _ in alarms(device)),
        "the restored Android alarm",
        timeout=30,
    )
    restored = alarms(device)
    assert len(restored) == 1
    clock, deadline = restored[0]
    assert clock == "RTC_WAKEUP" and earliest <= deadline <= latest, restored
    assert not visible_notification(device), (
        "The replaced reminder fired before its new deadline."
    )
    print(
        "PASS Android restored only the replacement at its original deadline",
        flush=True,
    )

    launch(device)
    device.tap("Cancel reminder")
    device.find("Reminder canceled")
    assert not alarms(device), "Cancel must remove a restored system alarm."
    reboot(device)
    # Allow the boot-completed receiver to finish on a busy emulator.
    time.sleep(5)
    assert not alarms(device) and not visible_notification(device)
    print("PASS Android did not restore the canceled reminder", flush=True)

    launch(device)
    device.find("No reminder opened")
    started_at = device_time(device)
    device.tap("Schedule reminder")
    assert alarms(device), "The short reminder must still be pending before reboot."
    booted_at = reboot(device)
    assert booted_at >= started_at + 8, (
        "The device rebooted before the short reminder came due."
    )
    wait_for(
        lambda: visible_notification(device),
        "delivery without launching the app",
        timeout=60,
    )
    device.call("shell", "cmd", "statusbar", "expand-notifications")
    device.tap("Watering log")
    device.find("Opened watering log")
    assert not alarms(device)
    print(
        "PASS Android restored the overdue reminder and opened its selected action route",
        flush=True,
    )

    if int(device.call("shell", "getprop", "ro.build.version.sdk")) >= 35:
        select_delay(device, 90)
        device.tap("Schedule reminder")
        device.find("Reminder scheduled")
        device.call("shell", "am", "force-stop", PACKAGE)
        assert not alarms(device), (
            "Android must pause reminders while the app is stopped."
        )
        launch(device)
        wait_for(
            lambda: any(clock == "RTC_WAKEUP" for clock, _ in alarms(device)),
            "the reminder after explicitly reopening the stopped app",
            timeout=30,
        )
        device.tap("Cancel reminder")
        device.find("Reminder canceled")
        assert not alarms(device)
        print(
            "PASS Android recovered a reminder after explicitly reopening the stopped app",
            flush=True,
        )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", required=True, type=Path)
    parser.add_argument("--apk", required=True, type=Path)
    parser.add_argument("--serial", required=True)
    args = parser.parse_args()
    device = Device(args.adb, args.serial)
    if (
        not args.serial.startswith("emulator-")
        or device.call("shell", "getprop", "ro.kernel.qemu") != "1"
    ):
        raise ValueError("This reboot test requires a dedicated Android emulator.")
    device.call("install", "-r", str(args.apk.resolve()))
    if int(device.call("shell", "getprop", "ro.build.version.sdk")) >= 33:
        device.call("shell", "pm", "grant", PACKAGE, NOTIFICATIONS)
    try:
        test_launch_route_is_consumed_once(device)
        test_reboot(device)
    finally:
        with suppress(subprocess.CalledProcessError, subprocess.TimeoutExpired):
            device.call("shell", "cmd", "statusbar", "collapse")
            device.call("shell", "rm", "-f", device.dump)


if __name__ == "__main__":
    main()
