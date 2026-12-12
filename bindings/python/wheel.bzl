"""Produce the publishable wheel from the rules_python wheel."""

load("@rules_python//python:packaging.bzl", "PyWheelInfo")

def _python_ui_modules_impl(ctx):
    # Both py_library runfiles and the wheel load these next to xrack/__init__.py.
    modules = []
    for source in ctx.files.srcs:
        output = ctx.actions.declare_file(source.short_path.removeprefix("crates/"))
        ctx.actions.symlink(output = output, target_file = source)
        modules.append(output)
    return DefaultInfo(files = depset(modules), runfiles = ctx.runfiles(files = modules))

python_ui_modules = rule(
    implementation = _python_ui_modules_impl,
    attrs = {"srcs": attr.label_list(allow_files = [".xr"], mandatory = True)},
)

def _release_wheel_impl(ctx):
    wheel = ctx.attr.raw_wheel[PyWheelInfo].wheel
    stem, platform = wheel.basename[:-len(".whl")].rsplit("-", 1)
    linux = platform.startswith("linux_")
    prepared = wheel
    if linux:
        platform = "manylinux_2_39_" + platform[len("linux_"):]
        prepared = ctx.actions.declare_file("repaired/" + stem + "-" + platform + ".whl")
        ctx.actions.run_shell(
            inputs = [wheel],
            tools = [
                ctx.attr.auditwheel[DefaultInfo].files_to_run,
                ctx.attr.patchelf[DefaultInfo].files_to_run,
            ],
            outputs = [prepared],
            arguments = [
                ctx.executable.auditwheel.path,
                ctx.executable.patchelf.dirname,
                platform,
                prepared.dirname,
                wheel.path,
            ],
            command = """
export PATH="$PWD/$2:/bin:/usr/bin"
exec "$1" repair --plat "$3" --only-plat --wheel-dir "$PWD/$4" "$PWD/$5"
""",
            env = {"PYTHONDONTWRITEBYTECODE": "1", "SOURCE_DATE_EPOCH": "315532800"},
            execution_requirements = {"block-network": "1"},
            mnemonic = "RepairPythonWheel",
        )

    result = ctx.actions.declare_file("dist/" + stem + "-" + platform + ".whl")
    name_file = ctx.actions.declare_file(ctx.label.name + ".name")
    ctx.actions.write(name_file, result.basename)
    args = ctx.actions.args()
    args.add("verify")
    args.add("--wheel", prepared)
    args.add("--output", result)
    args.add("--platform", platform)
    args.add("--manifest", ctx.file.manifest)
    if linux:
        args.add("--raw-wheel", wheel)
    ctx.actions.run(
        executable = ctx.attr._verifier[DefaultInfo].files_to_run,
        arguments = [args],
        inputs = depset([wheel, prepared, ctx.file.manifest] + ctx.files._ui_modules),
        outputs = [result],
        env = {"PYTHONDONTWRITEBYTECODE": "1"},
        execution_requirements = {"block-network": "1"},
        mnemonic = "VerifyPythonWheel",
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
        "_ui_modules": attr.label(default = Label("//crates/xrack:ui_modules")),
        "_verifier": attr.label(default = Label("//bindings/python:verify_wheel"), cfg = "exec", executable = True),
    },
)
