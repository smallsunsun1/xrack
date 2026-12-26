# ECS query comparison

This standalone workspace compiles [the XRack driver](../ecs_queries.rs)
and [the Bevy driver](main.rs) with the same Rust release profile. Bevy
is confined to the comparison. No display server, GPU or assets are used.

From the XRack checkout run

```sh
export CARGO_TARGET_DIR="$PWD/.tools/cargo-build/ecs-comparison"
cargo build --release --locked --manifest-path benchmarks/runtime/bevy/Cargo.toml
"$CARGO_TARGET_DIR/release/bevy-queries"
"$CARGO_TARGET_DIR/release/xrack-queries"
```

Run each executable in a separate process. For repeated measurements
alternate the order and use an idle machine. Output is CSV in microseconds.
Warm samples discard five iterations and report the median and 95th
percentile of the next 31 iterations. The first schedule dispatch is a
single observation per process, duplicated in the two output columns.

* Both worlds use 40,000 soldiers with position, velocity and health,
  40,000 buildings with position and health, and 20,000 obstacles with
  only position. The query checks both the matching row count and sum.
  The packed query excludes construction and initial table preparation.
  XRack also measures the sparse path before explicit packing.
* Each structural iteration adds or removes a velocity on the first 100
  buildings. XRack includes publication of the resulting layout edits.
  Bevy applies each edit through its entity API. The drivers recheck the
  final query against the original world.
* Both schedulers update a separate 100,000-row health column with
  alternating player markers. One system requires the marker and one
  excludes it. Each callback performs 32 rounds of integer arithmetic.
  Bevy uses a two-thread compute pool. XRack uses the calling thread
  and one helper from its shared pool. First dispatch includes schedule
  initialization and applicable pool or table setup. All final values
  are checked in creation order.

The sample measures these specific choices of storage, structural APIs
and work per row. It does not measure a game's total frame time.
