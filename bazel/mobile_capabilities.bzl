"""Platform metadata for optional services used by standalone XRack apps."""

# An activity that delegates capture to the system camera on Android only needs
# iOS usage strings. A live scanner opens the camera directly on both platforms.
_USAGE = {
    "camera": "NSCameraUsageDescription",
    "system-camera": "NSCameraUsageDescription",
    "microphone": "NSMicrophoneUsageDescription",
    "system-video-audio": "NSMicrophoneUsageDescription",
    "location": "NSLocationWhenInUseUsageDescription",
    "precise-location": "NSLocationWhenInUseUsageDescription",
    "photos-add": "NSPhotoLibraryAddUsageDescription",
    "motion": "NSMotionUsageDescription",
    "device-authentication": "NSFaceIDUsageDescription",
}

_ANDROID = {
    "camera": ["CAMERA"],
    "microphone": ["RECORD_AUDIO"],
    "location": ["ACCESS_COARSE_LOCATION"],
    "precise-location": ["ACCESS_COARSE_LOCATION", "ACCESS_FINE_LOCATION"],
    "photos-add": ["WRITE_EXTERNAL_STORAGE"],
    "device-authentication": ["USE_BIOMETRIC"],
    "notifications": ["POST_NOTIFICATIONS"],
    "restore-notifications": ["RECEIVE_BOOT_COMPLETED"],
    "network-state": ["ACCESS_NETWORK_STATE"],
    "internet": ["INTERNET"],
}

# Do not require hardware to install an app that can work without the service.
_FEATURES = {
    "camera": ["camera", "camera.autofocus"],
    "microphone": ["microphone"],
    "location": ["location", "location.network"],
    "precise-location": ["location", "location.network", "location.gps"],
}

def xml_escape(value):
    return value.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;").replace('"', "&quot;").replace("'", "&apos;")

def _locale_valid(name):
    if type(name) != "string" or len(name) > 64:
        return False
    for part in name.split("-"):
        if not part or not all([c in "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789" for c in part.elems()]):
            return False
    return True

def _strings_impl(ctx):
    ctx.actions.write(ctx.outputs.out, ctx.attr.text)

_strings = rule(
    implementation = _strings_impl,
    attrs = {
        "out": attr.output(mandatory = True),
        "text": attr.string(mandatory = True),
    },
)

def ios_usage_resources(name, locales):
    """Emit ordinary localized resources for rules_apple's strings processor."""
    targets = []
    for locale, entries in locales.items():
        target = name + "_usage_" + locale
        _strings(
            name = target,
            out = name + "_usage/" + locale + ".lproj/InfoPlist.strings",
            text = "".join([
                "%s = %s;\n" % (json.encode(key), json.encode(entries[key]))
                for key in sorted(entries)
            ]),
        )
        targets.append(":" + target)
    return targets

def ios_plist_fragment(name, contents):
    target = name + "_plist"
    _strings(
        name = target,
        out = name + ".plist",
        text = '<?xml version="1.0" encoding="UTF-8"?>\n<plist version="1.0"><dict>%s\n</dict></plist>\n' % contents,
    )
    return ":" + target

def resolve_capabilities(capabilities, region, android_permissions):
    """Validate once before either platform is configured. No permission is implicit."""
    if type(capabilities) != "dict":
        fail("capabilities must be a dictionary")
    if "restore-notifications" in capabilities and "notifications" not in capabilities:
        fail("restore-notifications requires notifications")
    if "system-video-audio" in capabilities and "system-camera" not in capabilities and "camera" not in capabilities:
        fail("system-video-audio requires system-camera or camera")
    permissions = {permission: None for permission in android_permissions}
    features = {}
    descriptions = {}
    owners = {}
    languages = {}
    for key, value in capabilities.items():
        if key in _USAGE:
            plist_key = _USAGE[key]
            if plist_key in owners:
                fail("Choose one of %s and %s for %s" % (owners[plist_key], key, plist_key))
            owners[plist_key] = key
            entries = value if type(value) == "dict" else {region: value}
            if region not in entries:
                fail("%s requires a fallback usage description for %s" % (key, region))
            for locale, text in entries.items():
                if not _locale_valid(locale):
                    fail("Invalid locale %r in %s usage descriptions" % (locale, key))
                if type(text) != "string" or not text.strip():
                    fail("%s requires a nonempty usage description for %s" % (key, locale))
                if locale.lower() in languages and languages[locale.lower()] != locale:
                    fail("Use consistent locale spelling for %s" % locale)
                languages[locale.lower()] = locale
            descriptions[plist_key] = entries
        elif key != "session-state" and key not in _ANDROID:
            fail("Unknown XRack mobile capability %r" % key)
        elif value != True:
            fail("Set %s to True or omit it from capabilities" % key)
        for permission in _ANDROID.get(key, []):
            full_name = "android.permission." + permission
            if permission == "WRITE_EXTERNAL_STORAGE" and full_name in permissions:
                fail("photos-add already limits WRITE_EXTERNAL_STORAGE to API 28")
            permissions[full_name] = 28 if permission == "WRITE_EXTERNAL_STORAGE" else None
        for feature in _FEATURES.get(key, []):
            features["android.hardware." + feature] = True
    if "location" in capabilities and "android.permission.ACCESS_FINE_LOCATION" in permissions:
        fail("Use precise-location to declare ACCESS_FINE_LOCATION")
    android = "".join([
        '\n    <uses-permission android:name="%s"%s />' % (
            xml_escape(permission),
            ' android:maxSdkVersion="%s"' % permissions[permission] if permissions[permission] else "",
        )
        for permission in sorted(permissions)
    ]) + "".join([
        '\n    <uses-feature android:name="%s" android:required="false" />' % feature
        for feature in sorted(features)
    ])
    receiver = ""
    if "restore-notifications" in capabilities:
        receiver = """
        <receiver android:name="dev.xrack.platform.XRackNotifications" android:exported="false">
            <intent-filter>
                <action android:name="android.intent.action.BOOT_COMPLETED" />
            </intent-filter>
        </receiver>"""
    ios = "".join([
        "\n    <key>%s</key><string>%s</string>" % (key, xml_escape(descriptions[key][region]))
        for key in sorted(descriptions)
    ])
    if "location" in capabilities:
        ios += "\n    <key>NSLocationDefaultAccuracyReduced</key><true/>"
    if "session-state" in capabilities:
        ios += "\n    <key>NSUserActivityTypes</key><array><string>dev.xrack.session-state</string></array>"

    # Fill untranslated keys with the fallback so every table is complete.
    localized = {}
    if len(languages) > 1:
        for locale in sorted(languages.values()):
            localized[locale] = {key: values.get(locale, values[region]) for key, values in descriptions.items()}
    return struct(permissions = android, receiver = receiver, usage = ios, localized = localized)
