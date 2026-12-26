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

## Distribute two dependent modules

The [meter](meter/src/lib.rs) declares a requirement on the recharge
module. The [consumer](consumer/src/main.rs) checks missing dependencies,
runs both modules on 10,000 actors and removes and restores a component
between ticks. Its meter query writes three columns and reads two more.

From the repository root use Python 3.11 or later and a matching Rust
toolchain. The first two commands populate the local dependency cache
and run the complete example. The package tools use offline Cargo.

```sh
export CARGO_TARGET_DIR="$PWD/.tools/cargo-build/plugin-consumer"
cargo fetch --locked --manifest-path examples/game-plugin/Cargo.toml
cargo test --locked --workspace --manifest-path examples/game-plugin/Cargo.toml
out=$(mktemp -d)
python3 tools/release/game_plugins.py pack \
  --manifest-path examples/game-plugin/Cargo.toml \
  -p recharge-example -p meter-example --output "$out/plugins"
python3 tools/release/game_plugins.py verify "$out/plugins"
python3 tools/release/game_plugins.py unpack "$out/plugins" --output "$out/vendor"
python3 tools/release/test_game_plugins.py
```

The pack step runs Cargo on the local source tree, including uncommitted
changes. It writes two standard `.crate` archives and a `plugins.json`
index. It never uploads a package. The index records module IDs, schema
requirements, package versions and SHA-256 digests. The digests detect
changes relative to the supplied index. They do not establish authorship.

The verify and unpack commands inspect archive contents without running
plugin code. Review plugin sources and build scripts before building a
third-party package. Use a fresh destination for each operation. The
unpacked directories are ordinary Cargo path dependencies. A host can use
`[patch.crates-io]` to make the same versions available to transitive
dependencies. The last command creates a temporary host, checks Cargo's
resolved paths and runs that host with the packaged libraries. It uses
the local checkout for the SDK and the supplied example code only.
