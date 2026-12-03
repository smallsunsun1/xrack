"""Produce the publishable wheel from the rules_python wheel."""

load("@rules_python//python:packaging.bzl", "PyWheelInfo")

def _release_wheel_impl(ctx):
    wheel = ctx.attr.raw_wheel[PyWheelInfo].wheel
    stem, platform = wheel.basename[:-len(".whl")].rsplit("-", 1)
    tools = []
    args = ctx.actions.args()
    args.add("build")
    if platform.startswith("linux_"):
        platform = "manylinux_2_39_" + platform[len("linux_"):]
        args.add("--auditwheel", ctx.executable.auditwheel)
        args.add("--patchelf", ctx.executable.patchelf)
        tools.extend([
            ctx.attr.auditwheel[DefaultInfo].files_to_run,
            ctx.attr.patchelf[DefaultInfo].files_to_run,
        ])

    result = ctx.actions.declare_file("dist/" + stem + "-" + platform + ".whl")
    name_file = ctx.actions.declare_file(ctx.label.name + ".name")
    ctx.actions.write(name_file, result.basename)
    args.add("--wheel", wheel)
    args.add("--output", result)
    args.add("--platform", platform)
    args.add("--manifest", ctx.file.manifest)
    ctx.actions.run(
        executable = ctx.attr._packager[DefaultInfo].files_to_run,
        tools = tools,
        arguments = [args],
        inputs = [wheel, ctx.file.manifest],
        outputs = [result],
        env = {"PYTHONDONTWRITEBYTECODE": "1", "SOURCE_DATE_EPOCH": "315532800"},
        execution_requirements = {"block-network": "1"},
        mnemonic = "PackagePythonWheel",
    )
    return [
        DefaultInfo(files = depset([result]), runfiles = ctx.runfiles(files = [result])),
        PyWheelInfo(name_file = name_file, wheel = result),
    ]

release_wheel = rule(
    implementation = _release_wheel_impl,
    attrs = {
        "auditwheel": attr.label(cfg = "exec", executable = True),
        "manifest": attr.label(allow_single_file = True, mandatory = True),
        "patchelf": attr.label(cfg = "exec", executable = True),
        "raw_wheel": attr.label(providers = [PyWheelInfo], mandatory = True),
        "_packager": attr.label(default = Label("//bindings/python:wheel_packager"), cfg = "exec", executable = True),
    },
)
