# First game system

Start with a deterministic Rust system for a feature that needs native state or performance. Prefer ordinary `.xr` functions and bindings for gameplay scripts. The [game crate](../../crates/xrack-game/src/lib.rs) has no dependency on Studio or the GPU renderer.

```sh
bazel run //tools/dev:xrack_dev -- new game-system WeatherCycle --dry-run
bazel run //tools/dev:xrack_dev -- new game-system WeatherCycle
bazel test //crates/xrack-game:game_test --test_arg=weather_cycle::
```

Open `crates/xrack-game/src/weather_cycle.rs`. The starter defines one state object and increments its counter once per step. The generator registers the module in the crate and the existing Bazel glob includes it. It leaves scheduling to the caller.

Try adding `is_raining()` that returns true during ticks 60 through 119 of each 120-tick cycle. Assert the values at 59, 60, 119 and 120 and compare two runs from the same initial state. Pass time or input explicitly. A host can then call `step` from its fixed tick and publish just the flags the UI reads. Cover replay or save/restore when the state persists across sessions.

For a visual authoring tool see [Studio workflows](../game-workflows.md#install-a-process-extension). Check boundaries with `python3.11 tools/ci/check_boundaries.py`.
