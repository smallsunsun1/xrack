"""Verify native locale selection in the Android AOT and SDK applications."""

import argparse
from pathlib import Path
import re

from examples.android.uiautomator import Device


def set_locales(device: Device, package: str, tags: str) -> None:
    args = ["shell", "cmd", "locale", "set-app-locales", package, "--user", "0"]
    if tags:
        args.extend(["--locales", tags])
    device.call(*args)


def verify(
    device: Device, package: str, activity: str, extras: tuple[str, ...]
) -> None:
    original = device.call(
        "shell", "cmd", "locale", "get-app-locales", package, "--user", "0"
    )
    saved = re.search(r"\[([^\]]*)\]\s*$", original)
    if saved is None:
        raise AssertionError(f"Could not read original app locales: {original}")
    try:
        device.call("shell", "am", "force-stop", package)
        set_locales(device, package, "ja-JP,fr-CA,en-US")
        device.call(
            "shell", "am", "start", "-W", "-n", f"{package}/{activity}", *extras
        )
        device.find("Préparer la commande")
        device.find("Opened in: fr")
        pid = device.call("shell", "pidof", package)
        device.tap("Add item")
        device.find("Items: 1")

        device.tap("Use English")
        device.find("Prepare the order")
        # A newer system setting must be saved without replacing the explicit choice.
        set_locales(device, package, "fr-CA")
        device.find("Prepare the order")
        device.tap("Follow system")
        device.find("Préparer la commande")
        device.find("Total: 1\u00a0234,50", "Total: 1\u202f234,50", "Total: 1 234,50")

        set_locales(device, package, "en-US")
        device.find("Prepare the order")
        device.find("Total: 1,234.50")
        device.find("Items: 1")
        device.find("Opened in: fr")
        if device.call("shell", "pidof", package) != pid:
            raise AssertionError("Changing the app's language restarted the process")
        print(
            f"PASS {package}: first render, language order, override, formatting and retained state"
        )
    finally:
        device.call("shell", "am", "force-stop", package)
        set_locales(
            device, package, ",".join(tag.strip() for tag in saved.group(1).split(","))
        )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--embedded-apk", type=Path, required=True)
    args = parser.parse_args()
    device = Device(args.adb, args.serial)
    device.call("install", "-r", str(args.apk.resolve()))
    device.call("install", "-r", str(args.embedded_apk.resolve()))
    verify(
        device, "dev.xrack.mobile_localization", "dev.xrack.platform.XRackActivity", ()
    )
    verify(
        device,
        "dev.xrack.sdk.consumer",
        ".EmbeddedActivity",
        ("--ez", "xrack-locales", "true"),
    )


if __name__ == "__main__":
    main()
