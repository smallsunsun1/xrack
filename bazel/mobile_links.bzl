"""Build native registrations and a typed Rust matcher from the same mobile routes."""

load("@bazel_skylib//rules:expand_template.bzl", "expand_template")
load("@rules_rust//rust:defs.bzl", "rust_library")
load(":mobile_capabilities.bzl", "xml_escape")
load(":xrack.bzl", "rust_generated_source")

_LOWER = "abcdefghijklmnopqrstuvwxyz"
_UPPER = _LOWER.upper()
_DIGITS = "0123456789"
_RESERVED = ["http", "file", "content", "intent", "android-app", "javascript", "data", "blob", "tel", "mailto", "sms"]

def _only(text, allowed):
    return text and all([c in allowed for c in text.elems()])

def _parse(name, pattern, live):
    if type(name) != "string" or not _only(name, _UPPER + _LOWER + _DIGITS) or name[0] not in _UPPER or name == "Self":
        fail("Use an UpperCamelCase route name, got %r" % name)
    if type(pattern) != "string" or "://" not in pattern:
        fail("%s requires scheme://host and an optional path" % name)
    scheme, rest = pattern.split("://", 1)
    if not _only(scheme, _LOWER + _DIGITS + ".+-") or scheme[0] not in _LOWER or scheme in _RESERVED:
        fail("Use a private lowercase scheme or https for %s" % name)
    parts = rest.split("/")
    host = parts[0]
    if not host or len(host) > 253 or (scheme == "https" and "." not in host):
        fail("Invalid host in %s" % name)
    for label in host.split("."):
        if not _only(label, _LOWER + _DIGITS + "-") or len(label) > 63 or label.startswith("-") or label.endswith("-"):
            fail("Invalid host in %s" % name)
    if live:
        if scheme == "https":
            fail("Give the Live app its own private scheme instead of claiming a website")
        scheme += ".live"
    fields = {}
    prefix = []
    for i, part in enumerate(parts[1:]):
        if part.startswith("{") and part.endswith("}"):
            field = part[1:-1]
            if not _only(field, _LOWER + _DIGITS + "_") or field[0] not in _LOWER or field in ["self", "super", "crate"]:
                fail("Invalid route parameter %r in %s" % (field, name))
            if field in fields.values():
                fail("Duplicate route parameter %s in %s" % (field, name))
            fields[i] = field
        elif not _only(part, _UPPER + _LOWER + _DIGITS + "._~-") or part in [".", ".."]:
            fail("Invalid path segment %r in %s" % (part, name))
        elif not fields:
            prefix.append(part)
    path = ""
    if fields:
        path = ' android:pathPrefix="/%s"' % "".join([part + "/" for part in prefix])
    elif prefix:
        path = ' android:path="/%s"' % "/".join(prefix)
    elif scheme == "https":
        path = ' android:path="/"'
    return struct(
        name = name,
        scheme = scheme,
        host = host,
        origin = scheme + "://" + host,
        parts = parts[1:],
        fields = fields,
        path = path,
    )

def _overlap(a, b):
    if a.origin != b.origin or len(a.parts) != len(b.parts):
        return False
    for i, part in enumerate(a.parts):
        if i not in a.fields and i not in b.fields and part != b.parts[i]:
            return False
    return True

def _filter(route):
    web = route.scheme == "https"
    return """
            <intent-filter%s>
                <action android:name="android.intent.action.VIEW" />
                <category android:name="android.intent.category.DEFAULT" />
                <category android:name="android.intent.category.BROWSABLE" />%s
                <data android:scheme="%s" android:host="%s"%s />
            </intent-filter>""" % (
        ' android:autoVerify="true"' if web else "",
        '\n                <data android:scheme="http" />' if web else "",
        route.scheme,
        route.host,
        route.path,
    )

def resolve_deep_links(deep_links, bundle_id, live = False):
    """Resolve application routes without combining unrelated origins.

    Args:
      deep_links: Map of Rust route names to URL patterns.
      bundle_id: iOS URL type identifier.
      live: Whether to isolate the development app's schemes.

    Returns:
      Parsed routes, Android intent filters, URL types and domain entitlements.
    """
    if type(deep_links) != "dict":
        fail("deep_links must map route names to URL patterns")
    routes = []
    schemes = {}
    domains = {}
    filters = {}
    for name, pattern in deep_links.items():
        route = _parse(name, pattern, live)
        for previous in routes:
            if _overlap(previous, route):
                fail("Ambiguous deep links %s and %s" % (previous.name, name))
        routes.append(route)
        filters[_filter(route)] = None
        if route.scheme == "https":
            domains[route.host] = None
        else:
            schemes[route.scheme] = None
    plist = ""
    if schemes:
        plist = """
    <key>CFBundleURLTypes</key>
    <array><dict>
        <key>CFBundleTypeRole</key><string>Viewer</string>
        <key>CFBundleURLName</key><string>%s</string>
        <key>CFBundleURLSchemes</key><array>%s</array>
    </dict></array>""" % (xml_escape(bundle_id), "".join(["<string>%s</string>" % s for s in sorted(schemes)]))
    entitlements = ""
    if domains:
        entitlements = "<key>com.apple.developer.associated-domains</key><array>%s</array>" % "".join([
            "<string>applinks:%s</string>" % domain
            for domain in sorted(domains)
        ])
    return struct(routes = routes, android = "".join(filters.keys()), plist = plist, entitlements = entitlements)

def _source(routes):
    variants = []
    parse = []
    build = []
    for route in routes:
        fields = []
        capture = []
        borrow = []
        args = []
        guard = []
        params = []
        for i, part in enumerate(route.parts):
            var = "p%d" % i
            args.append(var)
            if i in route.fields:
                field = "r#" + route.fields[i]
                fields.append(field + ": ::std::string::String")
                capture.append(field + ": " + var + ".clone()")
                borrow.append(field + ": " + var)
                params.append(var + ".as_str()")
            else:
                guard.append(var + " == " + json.encode(part))
                params.append(json.encode(part))
        variants.append("    %s%s," % (route.name, _fields(fields)))
        parse.append("        (%s, [%s])%s => Route::%s%s," % (
            json.encode(route.origin),
            ", ".join(args),
            " if " + " && ".join(guard) if guard else "",
            route.name,
            _fields(capture),
        ))
        build.append("            Self::%s%s => ::xrack_link_codec::build(%s, &[%s], _query)," % (
            route.name,
            _fields(borrow),
            json.encode(route.origin),
            ", ".join(params),
        ))
    return {"@VARIANTS@": "\n".join(variants), "@PARSE@": "\n".join(parse), "@BUILD@": "\n".join(build)}

def _fields(fields):
    return " { " + ", ".join(fields) + " }" if fields else ""

def mobile_link_library(name, routes):
    """Expose the generated app_links crate to the app and host tests."""
    expand_template(
        template = Label("//bazel:mobile/links.rs.in"),
        name = name + "_source",
        out = name + ".rs",
        substitutions = _source(routes),
    )
    rust_generated_source(
        name = name + "_rust_src",
        src = name + ".rs",
    )
    rust_library(
        name = name,
        crate_name = "app_links",
        srcs = [":" + name + "_rust_src"],
        crate_root = name + ".rs",
        edition = "2024",
        deps = [Label("//bazel:xrack_link_codec")],
    )
