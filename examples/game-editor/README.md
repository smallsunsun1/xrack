# XRack Game Editor

Run the desktop editor on a Tiled point map.

```sh
bazel run --config=fast-ui //examples/game-editor:editor
bazel run --config=fast-ui //examples/game-editor:editor -- --map "$HOME/level.tmj" --asset "/absolute/path/grove.glb"
```

The default file is `~/xrack-level.tmj`. A missing file starts with a small editable example. **Save** creates the file. The editor checks for external changes before overwriting a loaded file. Use an absolute path with Bazel. Repeat `--asset` for additional local models. The importer supports glTF, GLB, Wavefront OBJ and grayscale PNG heightfields. Give each model a unique filename. Use trusted files and keep referenced textures beside the source.

- Click a marker or hierarchy row to select it. Drag a marker in 2D to move its entire subtree. The inspector's X and Z controls move it one Tiled pixel at a time.
- Choose **设置父级** and click the new parent. **移到根级** detaches the selected node. Reparenting preserves world positions. Deleting a parent promotes its children to root nodes.
- Pick a class in the library and click the board, or drag an entry directly to the board. The map stores the filename as the object class. Reopen with the same asset list to render those models. Missing models use proxy geometry.
- Choose **子树创建预制体** to capture a selection and all descendants. Place the new library entry again to create linked copies. **应用共享** promotes class and position overrides. **还原实例** resets a copy and **解除关联** preserves its points. The original parent relationships are copied at placement time. Later hierarchy changes stay local to each instance.
- Switch to **3D 预览** for the terrain and models. Placement edits use the precise 2D board. Ctrl or Command + Z undoes an edit. Shift adds redo. Ctrl or Command + S saves and Escape cancels.

This editor is independent of the Ironwood ruleset. A [Tiled point scene](../../docs/game-development.md) has one unshifted object layer. Use Ironwood's workshop for symmetrical layouts, terrain painting, skill tuning and game-specific reachability checks. Keep an original copy when changing game-authored maps in the general editor.

```sh
bazel test //examples/game-editor:studio_test
bazel test //examples/game-editor:gpu_test
```
