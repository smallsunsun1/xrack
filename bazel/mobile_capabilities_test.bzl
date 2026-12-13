"""Permission mapping and rejection tests for the mobile application rules."""

load("@bazel_skylib//lib:unittest.bzl", "analysistest", "asserts", "unittest")
load(":mobile_capabilities.bzl", "resolve_capabilities")

def _mapping_impl(ctx):
    env = unittest.begin(ctx)
    empty = resolve_capabilities({}, "en", [])
    asserts.equals(env, "", empty.permissions + empty.usage + empty.receiver)
    asserts.equals(env, {}, empty.localized)

    session = resolve_capabilities({"session-state": True}, "en", [])
    asserts.equals(env, "", session.permissions + session.receiver)
    asserts.equals(env, {}, session.localized)
    asserts.true(env, "<key>NSUserActivityTypes</key>" in session.usage)
    asserts.equals(env, 1, session.usage.count("<string>dev.xrack.session-state</string>"))

    media = resolve_capabilities({
        "camera": {"zh-Hans": "拍照", "en": "Check <A> & B"},
        "microphone": "Record a note.",
    }, "en", ["android.permission.CAMERA"])
    asserts.equals(env, 1, media.permissions.count('android:name="android.permission.CAMERA"'))
    for feature in ["camera", "camera.autofocus", "microphone"]:
        asserts.true(env, 'android.hardware.%s" android:required="false"' % feature in media.permissions)
    asserts.true(env, "Check &lt;A&gt; &amp; B" in media.usage)
    asserts.equals(env, "拍照", media.localized["zh-Hans"]["NSCameraUsageDescription"])
    asserts.equals(env, "Record a note.", media.localized["zh-Hans"]["NSMicrophoneUsageDescription"])
    asserts.equals(env, "Check <A> & B", media.localized["en"]["NSCameraUsageDescription"])

    capture = resolve_capabilities({
        "system-camera": "拍摄短视频",
        "system-video-audio": "录制视频声音",
        "photos-add": "保存到照片",
    }, "zh-Hans", [])
    asserts.false(env, "CAMERA" in capture.permissions)
    asserts.false(env, "RECORD_AUDIO" in capture.permissions)
    asserts.true(env, 'WRITE_EXTERNAL_STORAGE" android:maxSdkVersion="28"' in capture.permissions)
    asserts.true(env, "NSPhotoLibraryAddUsageDescription" in capture.usage)
    asserts.false(env, "NSPhotoLibraryUsageDescription" in capture.usage)
    asserts.true(env, "NSCameraUsageDescription" in capture.usage)
    asserts.true(env, "NSMicrophoneUsageDescription" in capture.usage)

    coarse = resolve_capabilities({"location": "Nearby places"}, "en", [])
    precise = resolve_capabilities({"precise-location": "Show my position"}, "en", [])
    for data in [coarse, precise]:
        asserts.true(env, "ACCESS_COARSE_LOCATION" in data.permissions)
        asserts.false(env, "BACKGROUND_LOCATION" in data.permissions)
        asserts.true(env, "NSLocationWhenInUseUsageDescription" in data.usage)
    asserts.false(env, "ACCESS_FINE_LOCATION" in coarse.permissions)
    asserts.true(env, "NSLocationDefaultAccuracyReduced" in coarse.usage)
    asserts.true(env, "ACCESS_FINE_LOCATION" in precise.permissions)
    asserts.false(env, "NSLocationDefaultAccuracyReduced" in precise.usage)

    alerts = resolve_capabilities({"notifications": True}, "en", [])
    asserts.true(env, "POST_NOTIFICATIONS" in alerts.permissions)
    asserts.false(env, "BOOT_COMPLETED" in alerts.permissions)
    asserts.equals(env, "", alerts.receiver)
    restored = resolve_capabilities({"notifications": True, "restore-notifications": True}, "en", [])
    asserts.true(env, "RECEIVE_BOOT_COMPLETED" in restored.permissions)
    asserts.true(env, "android.intent.action.BOOT_COMPLETED" in restored.receiver)
    asserts.true(env, 'android:exported="false"' in restored.receiver)

    other = resolve_capabilities({
        "internet": True,
        "network-state": True,
        "motion": "Track movement.",
        "device-authentication": "Unlock your notes.",
    }, "en", [])
    for permission in ["INTERNET", "ACCESS_NETWORK_STATE", "USE_BIOMETRIC"]:
        asserts.true(env, "android.permission." + permission in other.permissions)
    for description in ["NSMotionUsageDescription", "NSFaceIDUsageDescription"]:
        asserts.true(env, description in other.usage)
    return unittest.end(env)

_mapping_test = unittest.make(_mapping_impl)

def _probe_impl(ctx):
    resolve_capabilities(json.decode(ctx.attr.options), "en", ctx.attr.permissions)
    return []

_probe = rule(
    implementation = _probe_impl,
    attrs = {
        "options": attr.string(),
        "permissions": attr.string_list(),
    },
)

def _reject_impl(ctx):
    env = analysistest.begin(ctx)
    asserts.expect_failure(env, ctx.attr.message)
    return analysistest.end(env)

_reject_test = analysistest.make(
    _reject_impl,
    attrs = {"message": attr.string()},
    expect_failure = True,
)

def mobile_capabilities_tests(name):
    """Declare a suite plus isolated analysis failures for malformed requests."""
    _mapping_test(name = name + "_mapping")
    tests = [":" + name + "_mapping"]
    for case, options, permissions, message in [
        ("unknown", {"camrea": "Scan"}, [], "Unknown XRack mobile capability"),
        ("session", {"session-state": "yes"}, [], "Set session-state to True"),
        ("blank", {"camera": " "}, [], "nonempty usage description"),
        ("fallback", {"motion": {"fr": "Bouger"}}, [], "fallback usage description"),
        ("path", {"microphone": {"en": "Speak", "../ja": "mic"}}, [], "Invalid locale"),
        ("duplicate", {"camera": "Scan", "system-camera": "Photo"}, [], "Choose one"),
        ("wrong_type", {"internet": "yes"}, [], "Set internet to True"),
        ("boot", {"restore-notifications": True}, [], "requires notifications"),
        ("audio", {"system-video-audio": "Record"}, [], "requires system-camera"),
        ("privacy", {"location": "Nearby"}, ["android.permission.ACCESS_FINE_LOCATION"], "Use precise-location"),
        ("legacy", {"photos-add": "Save"}, ["android.permission.WRITE_EXTERNAL_STORAGE"], "limits WRITE_EXTERNAL_STORAGE"),
    ]:
        target = name + "_" + case
        _probe(
            name = target + "_invalid",
            options = json.encode(options),
            permissions = permissions,
            tags = ["manual"],
        )
        _reject_test(name = target, target_under_test = ":" + target + "_invalid", message = message)
        tests.append(":" + target)
    native.test_suite(name = name, tests = tests)
