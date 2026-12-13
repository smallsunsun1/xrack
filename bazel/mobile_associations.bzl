"""Website files for Android App Links and Apple Universal Links."""

load("@bazel_skylib//rules:write_file.bzl", "write_file")

def _fingerprints(values):
    if type(values) != "list":
        fail("android_sha256 must be a list of certificate fingerprints")
    result = {}
    for value in values:
        pairs = value.upper().split(":") if type(value) == "string" else []
        if len(pairs) != 32 or not all([len(pair) == 2 and all([c in "0123456789ABCDEF" for c in pair.elems()]) for pair in pairs]):
            fail("Expected a colon-separated SHA-256 signing certificate fingerprint")
        result[":".join(pairs)] = None
    return sorted(result.keys())

def association_files(routes, android_application_id, ios_bundle_id, identities):
    """Prepare public website records scoped to each HTTPS host.

    Args:
      routes: Parsed routes from resolve_deep_links.
      android_application_id: Installed Android package name.
      ios_bundle_id: iOS bundle identifier.
      identities: Public Android certificate fingerprints and/or Apple App ID prefix.

    Returns:
      A mapping from domain-relative deployment paths to JSON values.
    """
    if type(identities) != "dict":
        fail("link_associations must be a dictionary")
    for key in identities:
        if key not in ["android_sha256", "ios_app_id_prefix"]:
            fail("Unknown link_associations setting %r" % key)
    android = _fingerprints(identities.get("android_sha256", []))
    prefix = identities.get("ios_app_id_prefix")
    if "ios_app_id_prefix" in identities and (type(prefix) != "string" or len(prefix) != 10 or not prefix.isalnum() or prefix != prefix.upper()):
        fail("Expected a ten-character Apple App ID prefix")
    if "android_sha256" in identities and not android:
        fail("Supply at least one Android signing certificate fingerprint")
    hosts = {}
    for route in routes:
        if route.scheme == "https":
            path = "/" + "/".join(["*" if i in route.fields else part for i, part in enumerate(route.parts)])
            hosts.setdefault(route.host, []).append({"/": path})
    if not hosts:
        fail("link_associations requires at least one HTTPS route")
    files = {}
    for host, components in hosts.items():
        base = host + "/.well-known/"
        if android:
            files[base + "assetlinks.json"] = [{
                "relation": ["delegate_permission/common.handle_all_urls"],
                "target": {
                    "namespace": "android_app",
                    "package_name": android_application_id,
                    "sha256_cert_fingerprints": android,
                },
            }]
        if prefix:
            files[base + "apple-app-site-association"] = {
                "applinks": {"details": [{
                    "appIDs": [prefix + "." + ios_bundle_id],
                    "components": components,
                }]},
            }
    return files

def mobile_link_associations(name, routes, android_application_id, ios_bundle_id, identities):
    """Write public documents for deployment alongside the existing website.

    Args:
      name: Name of the output directory and filegroup.
      routes: Parsed routes from resolve_deep_links.
      android_application_id: Installed Android package name.
      ios_bundle_id: iOS bundle identifier.
      identities: Public signing information for association_files.
    """
    files = association_files(routes, android_application_id, ios_bundle_id, identities)
    srcs = []
    for i, path in enumerate(sorted(files)):
        target = name + "_file_" + str(i)
        write_file(
            name = target,
            out = name + "/" + path,
            content = [json.encode_indent(files[path]), ""],
        )
        srcs.append(":" + target)
    native.filegroup(name = name, srcs = srcs)
