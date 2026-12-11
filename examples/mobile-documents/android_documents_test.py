"""Deliver granted content URIs to cold and running XRack Android applications."""

import argparse
from pathlib import Path
import subprocess
import time
from xml.etree import ElementTree

from examples.android.uiautomator import Device


def send(device: Device, scenario: str, *, embedded: bool) -> None:
    device.call(
        "shell",
        "am",
        "start",
        "-W",
        "-n",
        "dev.xrack.document_sender/.SenderActivity",
        "--es",
        "scenario",
        scenario,
        "--ez",
        "embedded",
        str(embedded).lower(),
    )


def wait_for_error(device: Device) -> None:
    deadline = time.monotonic() + 25
    while time.monotonic() < deadline:
        device.call("shell", "uiautomator", "dump", device.dump)
        tree = ElementTree.fromstring(device.call("exec-out", "cat", device.dump))
        for node in tree.iter("node"):
            text = node.get("text") or node.get("content-desc") or ""
            if text.startswith("Could not open documents:") and "byte limit" in text:
                return
    raise AssertionError("The app did not report the byte limit for the failed batch")


def verify(device: Device, package: str, *, embedded: bool) -> None:
    device.call("shell", "am", "force-stop", package)
    send(device, "first", embedded=embedded)
    device.find("Documents received")
    device.find("Hello once")
    device.find("Deliveries: 1")
    pid = device.call("shell", "pidof", package)

    send(device, "multiple", embedded=embedded)
    device.find("Hello once | 收到第二份文档")
    device.find("Deliveries: 2")
    send(device, "overflow", embedded=embedded)
    wait_for_error(device)
    device.find("Deliveries: 2")
    device.find("Hello once | 收到第二份文档")
    send(device, "mixed", embedded=embedded)
    device.find("共享说明 | Hello once")
    device.find("Deliveries: 3")
    send(device, "mixed-overflow", embedded=embedded)
    wait_for_error(device)
    device.find("共享说明 | Hello once")
    device.find("Deliveries: 3")
    if device.call("shell", "pidof", package) != pid:
        raise AssertionError("The app restarted while receiving the next share")

    device.call("shell", "am", "force-stop", package)
    send(device, "text", embedded=embedded)
    device.find("Documents received")
    device.find("共享的链接 https://example.org")
    device.find("Deliveries: 1")
    print(f"PASS {package}: documents, mixed payload, combined byte limit and cold text share")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--sender-apk", type=Path, required=True)
    parser.add_argument("--embedded-apk", type=Path, required=True)
    args = parser.parse_args()
    device = Device(args.adb, args.serial)
    for apk in (args.apk, args.sender_apk, args.embedded_apk):
        subprocess.run(
            [str(device.adb), "-s", device.serial, "install", "-r", str(apk.resolve())],
            check=True,
            timeout=90,
        )
    verify(device, "dev.xrack.mobile_documents", embedded=False)
    verify(device, "dev.xrack.sdk.consumer", embedded=True)


if __name__ == "__main__":
    main()
