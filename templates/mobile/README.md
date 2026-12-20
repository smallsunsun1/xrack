# Mobile starter

Place this package in the XRack Bazel workspace. For a folder called
`my_phone`, run `bazel test //my_phone:app_test` and build
`bazel build --config=android //my_phone:android_app` or
`bazel build --config=ios-sim //my_phone:ios_app`.
Change both application IDs before distribution.

To generate a separate workspace with the SDK toolchains and a custom
application ID, use `bazel run //tools:new_mobile_app -- ../MyPhone --name MyPhone --app-id dev.example.phone`.
