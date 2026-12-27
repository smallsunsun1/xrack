"""Lazy DLSS Super Resolution and Ray Reconstruction SDK for Windows x86-64."""

_FILES = {
    "include/nvsdk_ngx_defs_dlssd.h": "2e97fe1595b1334f71b51724f2cb67496e8c296a7a2eec5606da53055882e716",
    "include/nvsdk_ngx_helpers_dlssd_vk.h": "11df8fbda532a97fe867c8ef2b40058b49b7898183710f3468e55b1eedb8f40b",
    "include/nvsdk_ngx_params_dlssd.h": "d41e3ba8f1d72583b55273092c99bf426dc4a0d46de827229e25d5b1325a370e",
    "lib/Windows_x86_64/rel/nvngx_dlssd.dll": "b49435ae346f227feafe7bbe937d88277ea0ee7323975ec06488f377fdb46cee",
    "LICENSE.txt": "d4216e39ebef5f9b50a6712ebb37beeb5379862a67733a9999c651f21592aaf0",
    "include/nvsdk_ngx_defs.h": "ea23f33497cd274860d1c25a97644fce807dcb0037c594547203343103fad03e",
    "include/nvsdk_ngx_defs_vk.h": "0a24d0861ace7d6b9362a67b7f08bea1b33ea123c5ce730b19133de8a891d031",
    "include/nvsdk_ngx_helpers_vk.h": "c192bff72138f12f770db48e12c1d8f712dfc81ea0e8e055ebb27d8dd1b31623",
    "include/nvsdk_ngx_params.h": "943bc8cc5cdae03b6303016fbad3183636f2335ae27a2d18776798c3b4efabbc",
    "include/nvsdk_ngx_vk.h": "2d364ce7132881eb669e9498fd570d74cba563b1fbebc82c235f8e1ad2dd8b6d",
    "lib/Windows_x86_64/x64/nvsdk_ngx_d.lib": "bc43df9ec032004fde681d3e3afd01cde239e03a0125b822e88674c84287f99c",
    "lib/Windows_x86_64/rel/nvngx_dlss.dll": "d00b5b0ab29c3ca101b70c3a5ecb3a01b7ef33766a3383a28a18623083e6123e",
}

def _fetch(ctx):
    guid = ctx.getenv("NGX_PROJECT_ID", "")
    if ([len(chunk) for chunk in guid.split("-")] != [8, 4, 4, 4, 12] or
        not all([c in "0123456789abcdef-" for c in guid.lower().elems()]) or
        guid == "00000000-0000-0000-0000-000000000000"):
        fail("Set NGX_PROJECT_ID to the application's unique GUID before building with --config=dlss. See crates/xrack-renderer-wgpu/native/ngx/README.md.")
    for path, digest in _FILES.items():
        ctx.download(
            url = "https://raw.githubusercontent.com/NVIDIA/DLSS/%s/%s" % (ctx.attr.revision, path),
            output = path,
            sha256 = digest,
        )
    ctx.download_and_extract(
        url = "https://codeload.github.com/KhronosGroup/Vulkan-Headers/tar.gz/refs/tags/v1.4.321",
        output = "vulkan",
        type = "tar.gz",
        stripPrefix = "Vulkan-Headers-1.4.321",
        sha256 = "7c1874f9186d9e7d5245e279cdccaa77a66ed8f52871b428630aeb771dc7623c",
    )
    ctx.file("include/xrack_ngx_project.h", '#define XRACK_NGX_ID "%s"\n' % guid, executable = False)
    ctx.file("BUILD.bazel", """
load("@rules_cc//cc:defs.bzl", "cc_import", "cc_library")
package(default_visibility = ["//visibility:public"])
cc_import(
    name = "ngx",
    static_library = "lib/Windows_x86_64/x64/nvsdk_ngx_d.lib",
)
cc_library(
    name = "sdk",
    hdrs = glob(["include/*.h", "vulkan/include/**/*.h"]),
    includes = ["include", "vulkan/include"],
    deps = [":ngx"],
)
exports_files(["lib/Windows_x86_64/rel/nvngx_dlss.dll", "lib/Windows_x86_64/rel/nvngx_dlssd.dll", "LICENSE.txt"])
""")

dlss_sdk = repository_rule(
    implementation = _fetch,
    attrs = {"revision": attr.string(mandatory = True)},
)
