"""Check that Android downloads survive the UI process and expose a readable file."""

import argparse
from pathlib import Path

from examples.android.uiautomator import Device

SDK_PACKAGE = "dev.xrack.sdk.consumer"
STANDALONE_PACKAGE = "dev.xrack.mobile_downloads"


def open_page(device: Device, package: str, endpoint: str) -> None:
    standalone = package == STANDALONE_PACKAGE
    activity = (
        f"{package}/dev.xrack.platform.XRackActivity"
        if standalone
        else f"{package}/.DownloadsActivity"
    )
    device.call(
        "shell", "am", "start", "-W", "-n", activity, "--es", "download-url", endpoint
    )
    device.find("Offline downloads")
    if standalone and endpoint != "http://10.0.2.2:8844/file":
        device.tap("Download URL", require_enabled=True)
        device.wait_keyboard_visible(True)
        device.call("shell", "input", "keycombination", "113", "29")
        device.call("shell", "input", "text", endpoint)
        device.call("shell", "input", "keyevent", "KEYCODE_BACK")


def verify(device: Device, package: str, origin: str) -> None:
    open_page(device, package, f"{origin}/file")
    device.tap("Start download")
    device.find("Downloading")
    original = device.call("shell", "pidof", package)
    device.kill_background_process(package)
    open_page(device, package, f"{origin}/file")
    assert device.call("shell", "pidof", package) != original
    device.find("Downloaded")
    device.find("2097152 bytes received")
    device.tap("Open saved file")
    device.find("XRack offline sample")
    device.tap("Delete download")
    device.find("Download removed")

    device.call("shell", "am", "force-stop", package)
    open_page(device, package, f"{origin}/slow")
    device.tap("Start download")
    device.find("Downloading")
    device.tap("Cancel download")
    device.find("Download removed")

    device.call("shell", "am", "force-stop", package)
    open_page(device, package, f"{origin}/missing")
    device.tap("Start download")
    device.find("Download failed (404)")
    print(
        f"PASS {package}: download progress, process recovery, file read, cancellation, and HTTP 404",
        flush=True,
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--standalone-apk", type=Path)
    parser.add_argument("--origin", default="http://10.0.2.2:8844")
    args = parser.parse_args()
    device = Device(args.adb, args.serial)
    packages = [(SDK_PACKAGE, args.apk)]
    if args.standalone_apk:
        packages.append((STANDALONE_PACKAGE, args.standalone_apk))
    try:
        for package, apk in packages:
            device.call("install", "-r", str(apk.resolve()))
            verify(device, package, args.origin.rstrip("/"))
    finally:
        for package, _ in packages:
            device.call("shell", "am", "force-stop", package)
        device.call("shell", "rm", "-f", device.dump)


if __name__ == "__main__":
    main()
