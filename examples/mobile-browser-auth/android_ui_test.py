"""Exercise authorization and cancellation through the device's default browser."""

import argparse
from pathlib import Path

from examples.android.uiautomator import Device


def verify(device: Device, package: str, activity: str) -> None:
    component = f"{package}/{activity}"
    device.call("shell", "am", "force-stop", package)
    device.call("shell", "am", "start", "-W", "-n", component)
    device.find("Ready to sign in")
    for link, result in (
        ("Approve the fixture request", "Authorization code received"),
        ("Decline the fixture request", "Authorization declined"),
    ):
        device.tap("Open sign-in page")
        device.tap(link)
        label, (x, y) = device.find_label(result, "Open")
        if label == "Open":
            device.call("shell", "input", "tap", str(x), str(y))
            device.find(result)

    device.tap("Open sign-in page")
    device.find("XRack authorization fixture")
    device.call(
        "shell", "am", "start", "-W", "--activity-reorder-to-front", "-n", component
    )
    device.tap("Cancel sign-in")
    device.find("Sign-in canceled")
    print(f"PASS {package}: browser approval, denial, and cancellation", flush=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--sdk-apk", type=Path, required=True)
    args = parser.parse_args()
    device = Device(args.adb, args.serial)
    apps = (
        ("dev.xrack.browser_auth", "dev.xrack.platform.XRackActivity", args.apk),
        ("dev.xrack.sdk.consumer", ".BrowserAuthorizationActivity", args.sdk_apk),
    )
    try:
        for package, activity, apk in apps:
            device.call("install", "-r", str(apk.resolve()), timeout=90)
            verify(device, package, activity)
    finally:
        for package, _, _ in apps:
            device.call("shell", "am", "force-stop", package)
        device.call("shell", "rm", "-f", device.dump)


if __name__ == "__main__":
    main()
