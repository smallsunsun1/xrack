"""Exercise durable share delivery in both the Android SDK and standalone app."""

import argparse
from pathlib import Path
from time import monotonic
from xml.etree import ElementTree

from examples.android.uiautomator import Device

SENDER = "dev.xrack.document_sender"
SDK = "dev.xrack.sdk.consumer"
AOT = "dev.xrack.mobile_share_inbox"


def send(device: Device, scenario: str, embedded: bool) -> None:
    device.call(
        "shell",
        "am",
        "start",
        "-W",
        "-n",
        f"{SENDER}/.SenderActivity",
        "--es",
        "scenario",
        scenario,
        "--ez",
        "embedded",
        str(embedded).lower(),
        "--ez",
        "inbox",
        "true",
    )


def wait_for_byte_limit(device: Device) -> None:
    deadline = monotonic() + 25
    while monotonic() < deadline:
        device.call("shell", "uiautomator", "dump", device.dump)
        tree = ElementTree.fromstring(device.call("exec-out", "cat", device.dump))
        if any("byte limit" in (node.get("text") or "") for node in tree.iter("node")):
            return
    raise AssertionError("The inbox did not report the byte limit")


def verify(device: Device, package: str, activity: str, embedded: bool) -> None:
    device.call("shell", "am", "force-stop", package)
    send(device, "mixed", embedded)
    device.find("Pending: 1")
    device.find("共享说明 | Hello once")
    send(device, "multiple", embedded)
    device.find("Pending: 2")
    device.find("共享说明 | Hello once")
    send(device, "mixed-overflow", embedded)
    wait_for_byte_limit(device)
    device.find("Pending: 2")

    process = device.call("shell", "pidof", package)
    device.call("shell", "am", "force-stop", package)
    device.call("shell", "am", "force-stop", SENDER)
    device.call("shell", "am", "start", "-W", "-n", f"{package}/{activity}")
    assert device.call("shell", "pidof", package) != process
    device.find("Inbox ready")
    device.find("Pending: 2")
    device.find("共享说明 | Hello once")
    device.tap("Mark imported")
    device.find("Share imported")
    device.find("Pending: 1")
    device.find("Hello once | 收到第二份文档")
    device.tap("Mark imported")
    device.find("Pending: 0")
    device.call("shell", "am", "force-stop", package)
    device.call("shell", "am", "start", "-W", "-n", f"{package}/{activity}")
    device.find("Pending: 0")
    print(
        f"PASS {package} retains granted shares across cold launch until acknowledgment",
        flush=True,
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--sdk-apk", type=Path, required=True)
    parser.add_argument("--sender-apk", type=Path, required=True)
    args = parser.parse_args()
    device = Device(args.adb, args.serial)
    for apk in (args.apk, args.sdk_apk, args.sender_apk):
        device.call("install", "-r", str(apk.resolve()), timeout=90)
    try:
        verify(device, AOT, "dev.xrack.platform.XRackActivity", embedded=False)
        verify(device, SDK, ".ShareInboxActivity", embedded=True)
    finally:
        for package in (AOT, SDK, SENDER):
            device.call("shell", "am", "force-stop", package)
        device.call("shell", "rm", "-f", device.dump)


if __name__ == "__main__":
    main()
