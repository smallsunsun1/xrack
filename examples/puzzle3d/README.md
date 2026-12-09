# 3D Puzzle Room

This example puts a playable 3D room beside ordinary `.xr` controls. You can inspect a picked object, change the camera, and adjust lighting and layout while the Rust host keeps player and puzzle state.

## Play the puzzle

Open [puzzle.xr](puzzle.xr) in VS Code and run **XRack: Open Live Preview** to inspect the scene. Drag to orbit, scroll to zoom, and click a model to see the hit position. To play the native version with live reload, run:

```sh
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false --run_env=XRACK_LIVE_PROJECT="$PWD" //examples/puzzle3d:play_live
```

Move with the arrow keys or WASD. Approach the amber and blue mechanisms, then click each one or select it and press E to open the gate. Run **XRack: Sync Editor to Running App** to change lighting or panel width in the native window without resetting your position. Use `//examples/puzzle3d:play` for the Rust AOT version.

## Explore the 3D examples

| Example | What to try |
| --- | --- |
| [Primitive meshes](primitive_meshes.xr) | Preview primitive geometry, materials, and lighting. |
| [Node mapping](node_mapping.xr) | Compare local and world transforms as a parent node moves. |
| [Animation](animation.xr) | Scrub morph, skeletal, and node animation on glTF models. |
| [Transform handles](transform_handles.xr) | Use viewport tools to move, rotate, and scale a model in the editor. |
| [Render capture](capture_data_outputs.xr) | Inspect named texture outputs used by later passes. |

The [3D guide](../../docs/scene3d.md) maps features to runnable examples. The [detailed walkthrough in Chinese](guide.zh-CN.md) includes individual Bazel targets, rendering diagnostics, physics, asset import, and scene editing exercises.
