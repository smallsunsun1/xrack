"""Select the same fixture contact in Android's system picker from both XRack hosts."""

import argparse
from pathlib import Path

from examples.android.uiautomator import Device

SEED = "dev.xrack.contact_seed"
SDK = "dev.xrack.sdk.consumer"
APP = "dev.xrack.mobile_contacts"
CONTACT = "XRack Picker Fixture"


def initialize_system_contacts(device: Device) -> None:
    # A fresh AOSP emulator may ask for the system Contacts app's own permissions
    # and relaunch the picker. Prime that app before testing the scoped grant.
    resolver = device.call(
        "shell", "cmd", "package", "resolve-activity", "--brief",
        "-a", "android.intent.action.PICK", "-t", "vnd.android.cursor.dir/phone_v2",
    )
    component = resolver.splitlines()[-1]
    package, separator, _ = component.partition("/")
    assert separator, f"No Android contact picker: {resolver}"
    device.call(
        "shell", "am", "start", "-W", "-a", "android.intent.action.MAIN",
        "-c", "android.intent.category.LAUNCHER", "-p", package,
    )
    for _ in range(8):
        label, (x, y) = device.find_label("Allow", "While using the app", CONTACT, timeout=12)
        if label == CONTACT:
            return
        device.call("shell", "input", "tap", str(x), str(y))
    raise AssertionError("The system Contacts app did not show the seeded contact")


def verify(device: Device, package: str) -> None:
    if package == SDK:
        activity = f"{SDK}/.EmbeddedActivity"
        extras = ("--ez", "xrack-contact-picker", "true")
    else:
        activity = f"{APP}/dev.xrack.platform.XRackActivity"
        extras = ()
    device.call("shell", "am", "force-stop", package)
    assert "android.permission.READ_CONTACTS" not in device.call(
        "shell", "dumpsys", "package", package
    )
    device.call("shell", "am", "start", "-W", "-n", activity, *extras)
    device.find("Choose a contact field")
    for field, expected in [
        ("Pick phone number", "+14155550142"),
        ("Pick email address", "xrack.picker@example.org"),
    ]:
        device.tap(field)
        device.tap(CONTACT)
        device.find("Contact selected")
        device.find(CONTACT)
        device.find(expected)
    device.tap("Pick phone number")
    device.find(CONTACT)
    device.call("shell", "input", "keyevent", "KEYCODE_BACK")
    device.find("Selection canceled")
    device.find("+14155550142")
    device.find("xrack.picker@example.org")
    print(f"PASS {package}: phone and email selected with a scoped grant, cancel retained both")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--seeder-apk", type=Path, required=True)
    parser.add_argument("--embedded-apk", type=Path, required=True)
    args = parser.parse_args()
    if not args.serial.startswith("emulator-"):
        parser.error("this test requires a dedicated emulator")
    device = Device(args.adb, args.serial)
    for apk in (args.seeder_apk, args.apk, args.embedded_apk):
        device.call("install", "-r", str(apk.resolve()), timeout=90)
    for permission in ("READ_CONTACTS", "WRITE_CONTACTS"):
        device.call("shell", "pm", "grant", SEED, f"android.permission.{permission}")
    device.call("shell", "am", "start", "-W", "-n", f"{SEED}/.SeedActivity")
    device.find("Contact fixture saved")
    initialize_system_contacts(device)
    verify(device, APP)
    verify(device, SDK)


if __name__ == "__main__":
    main()
