# Recharge game module

This independent Cargo library transfers energy from a reserve into a
battery. It depends only on XRack's ECS and game crates. The separate
[integration test](tests/host.rs) acts as the consuming application.

From the XRack checkout run

```sh
CARGO_TARGET_DIR="$PWD/.tools/cargo-build/plugin-isolated" cargo test --locked --manifest-path examples/game-plugin/Cargo.toml
bazel test //examples/game-plugin:host_test
```

The host registers the factory, serializes an exact selection, reloads
the selection and advances three fixed steps. A second test supplies a
module with an unsupported host range. Both direct installation and the
catalog must reject it before the module builds.

To reuse the [library](src/lib.rs), add the crate to a trusted host as a
Cargo path dependency. The package is called `recharge-example` and exports
`xrack_example_recharge`. Replace the local paths with matching published
versions when distributing an independent package. Keep the Cargo lock and
module selection with the consuming project. Review any version or dependency
change before updating a selection. Saved fields require their own migration.
