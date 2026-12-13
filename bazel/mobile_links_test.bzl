"""Regression tests for native registrations and malformed declarations."""

load("@bazel_skylib//lib:unittest.bzl", "analysistest", "asserts", "unittest")
load("@rules_rust//rust:defs.bzl", "rust_test")
load(":mobile_associations.bzl", "association_files")
load(":mobile_links.bzl", "mobile_link_library", "resolve_deep_links")

_SAMPLE = {
    "Home": "dev.example.shop://inbox",
    "Order": "dev.example.shop://orders/view/{id}",
    "Login": "dev.example.auth://return/sign-in",
    "Web": "https://shop.example.org/stores/{store}/items/{id}",
    "Cart": "https://shop.example.org/cart",
    "Landing": "https://shop.example.org",
}

def _metadata_impl(ctx):
    env = unittest.begin(ctx)
    empty = resolve_deep_links({}, "dev.example.shop")
    asserts.equals(env, "", empty.android + empty.plist + empty.entitlements)
    demo = resolve_deep_links(_SAMPLE, "dev.example.shop")
    asserts.equals(env, 6, demo.android.count("<intent-filter"))
    asserts.equals(env, 6, demo.android.count("android.intent.category.BROWSABLE"))
    asserts.equals(env, 3, demo.android.count('android:autoVerify="true"'))
    asserts.equals(env, 3, demo.android.count('android:scheme="http"'))
    asserts.true(env, 'android:host="orders" android:pathPrefix="/view/"' in demo.android)
    asserts.true(env, 'android:host="return" android:path="/sign-in"' in demo.android)
    asserts.equals(env, 1, demo.plist.count("<string>dev.example.auth</string>"))
    asserts.equals(env, 2, demo.plist.count("<string>dev.example.shop</string>"))
    asserts.false(env, "https" in demo.plist)
    asserts.equals(env, 1, demo.entitlements.count("applinks:shop.example.org"))
    documents = association_files(demo.routes, "example.shop", "example.shop", {"ios_app_id_prefix": "ABCDE12345"})
    asserts.equals(env, 1, len(documents))
    details = documents["shop.example.org/.well-known/apple-app-site-association"]["applinks"]["details"]
    asserts.equals(env, [{"/": "/stores/*/items/*"}, {"/": "/cart"}, {"/": "/"}], details[0]["components"])
    live = resolve_deep_links({"Home": _SAMPLE["Home"]}, "dev.example.shop.live", True)
    asserts.true(env, 'android:scheme="dev.example.shop.live"' in live.android)
    asserts.true(env, "<string>dev.example.shop.live</string>" in live.plist)
    asserts.false(env, "<string>dev.example.shop</string>" in live.plist)
    return unittest.end(env)

_metadata_test = unittest.make(_metadata_impl)

def _probe_impl(ctx):
    links = resolve_deep_links(ctx.attr.patterns, "dev.example.shop", ctx.attr.live)
    if ctx.attr.identities:
        association_files(links.routes, "dev.example.shop", "dev.example.shop", json.decode(ctx.attr.identities))
    return []

_probe = rule(
    implementation = _probe_impl,
    attrs = {"patterns": attr.string_dict(), "live": attr.bool(), "identities": attr.string()},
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

def mobile_link_tests(name):
    """Test the generated public API and its inputs on the host.

    Args:
      name: Name of the generated Bazel test suite.
    """
    _metadata_test(name = name + "_metadata")
    mobile_link_library(name + "_routes", resolve_deep_links(_SAMPLE, "dev.example.shop").routes)
    rust_test(
        name = name + "_urls",
        srcs = ["mobile/link_test.rs"],
        crate_root = "mobile/link_test.rs",
        edition = "2024",
        size = "small",
        deps = [":" + name + "_routes"],
    )
    targets = [":" + name + "_metadata", ":" + name + "_urls"]
    for case, patterns, message in [
        ("name", {"Self": "shop://home"}, "route name"),
        ("reserved", {"Bad": "javascript://run"}, "private lowercase scheme"),
        ("host", {"Bad": "shop://user@orders"}, "Invalid host"),
        ("query", {"Bad": "shop://orders/view?foo"}, "Invalid path"),
        ("escape", {"Bad": "shop://orders/.."}, "Invalid path"),
        ("invalid", {"Bad": "shop://orders/{x/y}"}, "Invalid path"),
        ("repeated", {"Bad": "shop://orders/{id}/{id}"}, "Duplicate route parameter"),
        ("ambiguous", {"A": "shop://orders/{id}/edit", "B": "shop://orders/1/{op}"}, "Ambiguous deep links"),
        ("live", {"Bad": "https://shop.example.org/sign-in"}, "private scheme"),
    ]:
        target = name + "_" + case
        _probe(name = target + "_probe", patterns = patterns, live = case == "live", tags = ["manual"])
        _reject_test(name = target, target_under_test = ":" + target + "_probe", message = message)
        targets.append(":" + target)
    for case, identities, message in [
        ("fingerprint", {"android_sha256": ["AB:CD"]}, "SHA-256"),
        ("prefix", {"ios_app_id_prefix": "invalid"}, "App ID prefix"),
        ("typo", {"android_sha1": []}, "Unknown link_associations"),
    ]:
        target = name + "_" + case
        _probe(name = target + "_probe", patterns = _SAMPLE, identities = json.encode(identities), tags = ["manual"])
        _reject_test(name = target, target_under_test = ":" + target + "_probe", message = message)
        targets.append(":" + target)
    native.test_suite(name = name, tests = targets)
