# XRack Game Editor

## Level editing

When launched without a file, the desktop editor opens the project hub if there is no default map or recoverable draft. Projects open in 3D. Use **文件** to open a project folder with `assets.json` and its scene catalog, or open a standalone Tiled point map. Choose an empty, patrol or arena template to create a new project in a fresh directory. **导出项目副本** packages the current drafts to another directory and leaves the current editor open. The four most recent locations are kept for the lifetime of the window. Standalone files opened from the file panel must be self-contained. Use the project folder to resolve imported assets.

When switching, choose **全部保存并打开**, **放弃修改并打开** or **取消**. A failed open leaves the previous editor and its undo history available. Save and open first saves the existing project. Discard and open only releases the previous draft after the replacement has passed validation. A standalone map with new models or multiple scenes should be exported to a project first.

### Viewport and details

Select an object in the outliner or viewport. In 3D the right panel exposes position, pitch, yaw, roll and uniform scale. Commit a number by leaving the field. X and Z use integer source-map coordinates and Y is the authored elevation above the terrain. The three rotation channels are degrees. Scale is a percentage. Changing position offsets the selected subtrees by the same amount. With multiple objects selected, the dash in a rotation or scale field indicates different values. Setting a value assigns it to every selected object. Invalid edits leave the map unchanged.

| Key | Operation |
|---|---|
| W, E, R | Move, rotate or scale in the 3D viewport |
| F | Focus the selected object in all four views |
| RMB drag in perspective | Look around the current eye position |
| RMB + W/A/S/D, Q/E | Fly forward, left, backward, right, down or up. Release RMB to stop |
| MMB drag, wheel | Pan in the view plane, dolly in perspective or zoom in orthographic. Hold RMB and scroll to change flight speed |
| Ctrl/Cmd+1…4, 1…4, Shift+1…4 | Store, recall or remove a camera bookmark for this scene |
| F2 | Edit the display name in the 3D details panel |
| G | Toggle transform and collider overlays |
| H, Ctrl/Cmd+H | Hide the selected objects or restore hidden objects |
| Ctrl/Cmd+D | Duplicate the active object or graph node |
| F11, Escape | Toggle or leave immersive view |
| Ctrl+Space | Toggle the content drawer |
| Ctrl/Cmd+O, Ctrl/Cmd+N | Choose a project or open the project hub |

Renaming writes the standard Tiled object name and keeps the class and object ID unchanged. The 3D details panel lists attached components. Select one to inspect it.

Hidden objects remain in the outliner and return in Play. Switching scene tabs keeps the edit camera and hidden objects per scene during the session. Use **内容浏览器** for mesh, placeable and prefab cards. Filter by category, type a name, then drag a card onto the visible part of the viewport or choose **放置** and click a point. The 3D placement ray uses the current camera and samples terrain elevation. The drawer previews the selected mesh. Use **定位引用** to select its users in the current scene. **应用至所选** assigns the mesh to the selection.

### Viewport layouts and camera tracks

**布局** offers level editing, four views, content editing and a wide viewport. Toggle the outliner and details panel independently, resize the dividers, then save the arrangement in one of three local slots. **还原默认** resets the current layout and keeps the slots. **固定到左侧栏** in the content drawer replaces the outliner with a searchable shelf. **返回大纲** switches back.

In 3D, **四视图** shows the main camera plus top (XZ), front (XY) and side (ZY) orthographic views. The selection is shared. Drag an object in an auxiliary view to translate it in that plane. Release inside to commit one undo step or outside to cancel. In the side and front views, vertical movement adjusts authored elevation. Pan with RMB or MMB and zoom with the wheel. The grid and ruler follow zoom and pan. **G** hides the guides. Place assets in the main view. Terrain mode, immersive mode, camera tracks and Play use one view.

Choose **视角 → 镜头轨道** for a local camera preview. Set the first view, click **＋ 关键帧**, scrub to a later time, adjust the camera and record another key. Click **播放** to play between the first and last key or pause. At a key, use the left or right arrow to move one frame or Shift+arrow to jump to the previous or next key. Click the curve button to cycle the outgoing segment between smooth, linear and cut. A change of projection always cuts. **还原视角** or Escape returns to the opening view. **×** keeps the current view. Neither operation discards saved keys.

Each scene has four bookmarks and one ten-second track at 30 frames per second, with up to 64 keys. The track only previews the editor camera. It does not simulate gameplay or export a cutscene. Layouts, favorites, bookmarks and tracks share the workspace layout file, outside map history and exported game content. The editor also reads the old split-only layout format. If another window has changed the settings, reopen the project before editing them again.

### Importing and locating assets

**内容浏览器 → 导入目录** scans subdirectories for OBJ, GLB and glTF files, skipping hidden entries, symlinks and previously registered paths. Explicit file selection also supports registered importers. Host converters run on the UI thread. Directory scanning and native model decoding use the Tokio asset pool. Only one batch runs at a time. Cancellation discards the pending result and the worker stops between files. A model failure leaves the library unchanged. Save the project after a successful import to include dependencies.

Use **收藏** to pin a resource to the favorites filter. **引用查看器** lists source files, dependency usage counts and the objects using a resource in every open project scene, including unsaved drafts. Select a row to switch to its scene and focus the object. Prefab identities are scene-local. **定位引用** selects all users in the current scene.

### Landscape mode

Choose **地形** in the level toolbar. The first click on a flat map creates a height field. On an existing terrain, select raise, lower, smooth or flatten. The flatten height comes from the start of the stroke. Painting assigns grass, earth, rock, road, water or bridge cells. Water and rock are also used by the existing play-mode navigation mask.

Use the right panel to set the radius in terrain cells, the vertical change in centimeters or the optional half-turn symmetry. A drag previews a straight brush stroke and applies it on release inside the level. Release outside to cancel. One stroke corresponds to one undo step. The ring shows the approximate footprint at the camera center scale. Placement and brush endpoints intersect the actual height triangles, including their internal diagonal. Stop Play or leave a shared session to edit terrain.

## Workspace and recovery

The horizontal split has a scene tree, a fit-to-panel viewport and an inspector. Drag either divider to resize the panes. A project remembers the split in a local `.xrack-recovery.layout` file. Standalone maps keep a sibling layout file. The player uses its own viewport.

- Filter the scene tree by name or number. The tree retains matching ancestors. Drag a row onto a new parent to move the subtree in one undo step. Use the bottom scene tabs to switch documents without losing the selection. Use **定位** to reveal the current selection. Search the resource list and drag a resource into the scene. The inspector supports scrolling, filtering field paths or labels and picking an entity, asset or enum from a searchable list. A graph selection scopes the inspector to the node or edge.
- **保存** writes the current scene, new scene files, new imports and project settings. **全部保存** (Ctrl/Cmd+Shift+S) also saves existing scenes with inactive edits. The count includes modified documents, catalog changes and pending imports. Save checks the original revisions before starting and again at each write. Individual file replacement is atomic. A late I/O failure can leave some files saved. Review the error before retrying.
- Closing with unsaved local work prompts for confirmation. While editing, a 15-second timer checkpoints map contents and catalog metadata to `.xrack-recovery` in the project directory or `<map>.recovery` beside a standalone file. **恢复草稿** validates all saved baselines and applies drafts in memory. **忽略草稿** requests confirmation to discard the recovery file. Unpublished external model files are not copied to the checkpoint. Save imports before relying on recovery. Network sessions and play mode do not write editor recovery files.
- **框选** selects object origins inside a dragged rectangle. **吸附** snaps horizontal translation to source tile coordinates and yaw to 15-degree increments. Dragging a selected group moves its roots in one undo step, including each descendant once. The undo log stores only changed positions and prefab origins for horizontal moves. Structural and component edits still use full snapshots. In **视角**, switch between perspective and orthographic cameras or align along the major axes. A small tilt keeps ground-plane picking invertible.
- **邻区** expands the selected source cell and its eight neighbors into full viewport objects. Other occupied cells show count buttons to jump to a new neighborhood. The complete hierarchy stays available. This is editor visualization filtering over an in-memory map. Playing and exporting still use the whole map. The single-map limits remain 8,192 objects and 2 MiB.
- Use **ECS 诊断** while playing to inspect simulation and extraction history. Click a bar, **CPU 峰值** or **最新** to inspect the retained frame. Viewport statistics, event log and selected entity are live observations and may be newer than the pinned CPU sample. **浮动监视** opens a secondary diagnostics window while returning to the viewport.

## Node tools

The behavior, animation and color-material editors share a scrollable 4096 × 4096 canvas. Zoom from 25% to 200%, click the percentage to return home, click an output number to select an edge, or use **自动排列** for a breadth-first layout. Ctrl/Cmd+D duplicates the selected node without its edges. Node creation and wire changes remain subject to the graph limits below.

Select an object, then choose **行为图 → 材质** and enable the graph. The entry is the output. Link a Mix node to two Color nodes, then select each color and edit its channels. The first edge supplies input A, the second supplies B. Weight 0 selects A and 255 selects B. Missing inputs use the authored Visual tint. The same validated expression sets the model tint in preview and play. This is a constant color graph with no arbitrary shader code.

## Host extensions

Use [EditorPlugin](plugins.rs) and `studio::open_project_with_plugins` to supply a set of trusted Rust extensions. The host can register reflected components, describe a tool panel, convert a dropped source into an importable file and modify a candidate map. The editor validates the result before recording a single undo step. Keep external side effects out of the map-edit callback. A stock player does not load arbitrary Rust extensions. Use a player with the same registry for custom components.

The built-in **文件 → 扩展工具 → 对齐到对象中心线** tool aligns selected root objects along X. The first selected key in the ordered selection supplies the coordinate. Extensions run only in local edit mode. Projects cannot load native code by filename.

## Asset reservations

In an authenticated shared project with uploads enabled, use the project panel to reserve the selected model file for 60 seconds, renew it or release it. Reservations belong to the connection, expire on the server and are released on disconnect. Other connections can still read the asset but cannot publish that file during the reservation. Sidecar files need their own reservations. Rust clients call `Collaborator::reserve_asset`, drive `sync` and consume `take_asset_result`. Existing generation checks remain in force.


## Render diagnostics

Play and single-step use the [shared native runtime](../../docs/open-world.md#unified-native-game-runtime). In 3D play mode, **ECS 诊断** shows simulation and extraction time, network traffic and the last viewport frame with GPU timing, draw count and mesh and texture cache sizes. The viewport is sampled every 30 simulation ticks. GPU time is asynchronous and may be unavailable. A paused session can retain its last valid viewport sample.

Choose **ECS 诊断 → 渲染提交图**. Click a stage to inspect its direct inputs and outputs. The graph uses the renderer's dependency declarations. The labels count command buffers submitted on the current thread since startup. These counters include other viewports on that thread and do not measure time. Return to ECS for system timings.

For an asset conflict, use [the optional three-way block merge](../../docs/live-sessions.md#resolve-independently-edited-blocks) with the original base and your draft.

## Create and play a project

Build the desktop host and choose a new directory. The `arena` template starts in the skill trial and includes a second patrol level. Use `patrol` for the original example or `empty` for a single spawn point.

```sh
bazel build --config=fast-ui //examples/game-editor:editor
editor="$(bazel info bazel-bin)/examples/game-editor/editor"
"$editor" --new "$HOME/Prism.xrgame" --template arena
"$editor" --project "$HOME/Prism.xrgame"
"$editor" --project "$HOME/Prism.xrgame" --check 600
"$editor" --project "$HOME/Prism.xrgame" --export "$HOME/Prism-desktop" --bundle
```

`--check` simulates the requested number of ticks in **each** scene, without opening a window. The launcher in the bundle opens the selected startup scene. Keep `xrack-player` beside `content.xrgame`. It is a local development build for the host platform. The original [prism mesh](samples/prism.gltf) includes articulated wings and five glTF clips. It shares the repository's MIT or Apache-2.0 licensing.

### Project panel

Click the scene name at the top left. ★ marks the startup scene and a dot marks a modified document. Create a new scene or duplicate the current one, then select a row to switch. Each scene retains its selection and independent undo history. Save writes the active scene, new scene files, the entry point and new asset dependencies. Save changes in other existing scenes separately. **导出项目** and **构建桌面游戏** include all open drafts. A standalone map has no catalog on disk until you export a project.

Drop trusted local models into the import area. Use the arrows to preview models and see source dependencies, animation clips and scene usage. Apply a model to the selected objects through `Visual`. For an opened project, saving copies new dependencies inside a fresh subdirectory, checks re-import and updates the manifest. In standalone map mode, export the project to keep the asset list. A new source with the same basename receives a distinct persisted key. Dropping the same path twice is rejected. Keep textures and material files under the model directory.

### Skill trial

Click the arena floor to move. Q or **施放** uses the spawn actor's configured skill. The blue companion adds a temporary shield and the opposing sentinel approaches before casting. Reduction, shield absorption and remaining health are reflected in the simulation. R restarts, P pauses and F6 moves to the next scene. A scene change starts a fresh simulation and preserves the paused state. Use F5 and F9 for scene-specific progress.

Select the sentinel and open **行为图**. Each priority row is a condition followed by a task. Click a condition or task to cycle it. Select a row number to inspect its fields and move, disable or remove a rule. The first successful row wins while the rule list is active. A connected graph takes precedence when attached. During preview the active row is highlighted. **动画** opens the fixed state diagram. Select a node to edit its glTF clip name or change the blending and cue tick settings. Clips must be present in the assigned model.

**ECS 诊断** shows the most recent CPU timing recorded for each system, the selected entity's component list and recent rule, animation and skill events. Run a step after opening the panel to collect samples. Timing excludes rendering, GPU work and window presentation.

### Connected behavior and animation graphs

1. Select #2 sentinel, open **行为图** and click **节点编辑**. The editor previews the current enabled rules. **启用节点图** stores an independent `DecisionGraph`. Removing that component restores the earlier rule list.
2. Drag a node by its body, click **›** on its output and click a destination. Clicking the same output again cancels linking. Select the source and use **切换连线** to inspect a wire, raise its priority or disconnect it. **设为入口** chooses the starting node. Edits are undoable.
3. A selector tries outputs in priority order. A sequence continues while checks succeed. A condition uses its first output on success and its second on failure. An action ends evaluation. Unconnected nodes are inactive. Duplicate wires, missing endpoints, self-links and behavior cycles are rejected.
4. Open **动画** then **节点编辑** to create a `MotionGraph`. Choose a state to see its outgoing links. Select a link to edit its guard and blend duration. A link can match its destination pose, test a specific pose input or fire after a number of ticks. Animation loops are valid and advance one edge per step. New nodes can point at other clips from the model. The source five-state configuration stays available after the graph is removed.
5. All three graph types allow up to 64 nodes and 64 links within the component field budget. Large rule lists can exceed the conversion budget. In that case keep the original rules or shorten the list first.

### Effects, spawning and camera controls

The arena hero has a named `focus` attribute in `StatSheet`. Q deals damage and applies a second effect from `EffectChain`. The additional shield is 5 plus 50% of the adjusted focus value. Open **行为图** then **属性表** or **组合效果** to inspect the values. The complete chain must pass validation before it consumes mana.

In preview, **生成副本** copies a scene actor into a new independent root. **回收副本** retires the selected runtime copy. The pool accepts up to 128 copies and rejects a removal that would leave dangling references. G creates a player copy. With multiple player actors, clicking the floor sends a formation order to up to 64 members. The planar mesh uses the terrain water and rock mask and refreshes blocking body footprints. The crowd solver reserves local motion each tick. An unreachable formation slot rejects the order. Individual patrols still follow authored waypoints.

In 3D edit mode open **视角** to orbit, pan, zoom, frame the selected object or reset the view. In move mode drag the colored X, Y and Z tips to constrain motion. Vertical moves use the existing integer height field and apply to the whole subtree. Drag horizontally or vertically in rotation mode for yaw or pitch. The appearance inspector also exposes roll.

During preview **刷新逻辑** imports changes to already attached skill, attribute, behavior and animation configuration from the same map file. It preserves live poses, timers, spawned actors and the running clock. Unsaved drafts, invalid graphs, structural edits and component additions or removals reject the reload. Rust code changes still require recompilation.

## Open a Tiled map

```sh
bazel run --config=fast-ui //examples/game-editor:editor
bazel run --config=fast-ui //examples/game-editor:editor -- --map "$HOME/level.tmj" --asset "/absolute/path/grove.glb"
```

The default file is `~/xrack-level.tmj`. A missing file starts with a small editable example. **Save** creates the file. The editor checks for external changes before overwriting a loaded file. Use an absolute path with Bazel. Repeat `--asset` for additional local models. The importer supports glTF, GLB, Wavefront OBJ and grayscale PNG heightfields. Give each model a unique filename. Use trusted files and keep referenced textures beside the source.

- Click a marker or hierarchy row to select it. Drag a marker in 2D or a model in the orthographic 3D view to move its entire subtree. The inspector's X and Z controls move it one Tiled pixel at a time.
- Choose **设置父级** and click the new parent. **移到根级** detaches the selected node. Reparenting preserves world positions. Deleting a parent promotes its children to root nodes.
- Pick a class in the library and click the board, or drag an entry directly to the board. The map stores the filename as the object class. Reopen with the same asset list to render those models. Missing models use proxy geometry.
- Choose **子树创建预制体** to capture a selection and all descendants. Place the new library entry again to create linked copies. **应用共享** promotes class, position and component field overrides while preserving local differences. **还原实例** resets a copy and **解除关联** preserves its points. The original parent relationships are copied at placement time. Later hierarchy changes stay local to each instance.
- Switch to **3D 编辑** to select by projected center and drag parallel to the XZ plane. Use the 2D board for precise placement. Ctrl or Command + Z undoes an edit. Shift adds redo. Ctrl or Command + S saves and Escape cancels.

## Preview and export

Choose **组件属性** and use the arrows to browse the registered components. Edit a value by typing and leaving its field, stepping it or toggling a boolean. The first edit adds the component. Scroll the property list or use ↑ and ↓ to jump through field groups. Click a marked ↺ field label to restore its inherited prefab value or the component default. **添加组件** applies defaults and **移除组件** clears the record. Invalid values leave the previous document and undo stack intact.

| Component | Preview behavior |
| --- | --- |
| `Motion` | Horizontal speed, height and gravity |
| `Appearance` | Visual yaw, uniform scale and spin in degrees per second |
| `Collider` | Sphere or cube, radius or half side in centimeters, and restitution as a percentage |
| `Patrol` | Loop, ping-pong or one-way travel, speed and an ordered list of relative waypoints |
| `Behavior` | Trigger, action, object reference and optional deadline |
| `Visual` | Model override by logical asset name and three RGB channels |
| `Attributes` | Maximum health and energy, power, armor and energy regeneration |
| `Skill` | Damage, healing, shielding or empowerment, with a target, range, mana cost and cooldown |
| `Brain` | Ordered selector of condition/action sequences and movement speed |
| `Animator` | Five clip bindings, transition length, stride interval and event marker |
| `DecisionGraph` | Connected selector, sequence, condition and action nodes |
| `MotionGraph` | Per-edge guards and blend times, custom clip nodes |
| `EffectChain` | Ordered secondary effects with recipient and scaling |
| `StatSheet` | Named integer attributes with additive and percentage modifiers |

### Search and edit components

Click **组件属性** (or **＋ 组件** in 3D), then **查找组件**. Search the Rust registration name or a top-level field label. ◆ marks attached components. Click a result to inspect it and use **添加组件** to attach it. `Behavior` requires `Motion`. The editor adds a missing dependency automatically and refuses to remove a dependency that is still required.

In **多选** mode, click additional hierarchy rows. Numeric steps adjust each object's previous value. Entering a value assigns it to every selected object. The history records the group as a single edit, and one invalid target rejects the entire operation. Use **复制组件** and **粘贴组件** to copy an attached record. The clipboard lives only in the current editor process. Horizontal translation also works on groups. Rotation, scale and reparenting use the primary selection.

Rust hosts can register their own compiled types and dependencies at startup with `studio::open_with` or `studio::open_project_with`. They must register the same types when reopening a project. A stock player has only its built-in Rust components.

### Debug and resume

During preview, **实时调试** pauses the simulation and reads values from the ECS. Adjust a mounted field and use **单步** to see the result. Fields requiring physics reconstruction and horizontal speed under another movement controller stay locked. Resuming exits live editing. Stopping discards the simulation, including live overrides, and returns to the original draft.

**保存进度** or F5 writes a sibling `.xrsave` file. **读档** or F9 restores it paused. Saves include the patrol cursor, manual movement goal, pose and velocity. A different map revision, missing object, invalid payload or damaged save is rejected. Preserve or move an older save before using the same slot for a different map revision. A checkpoint does not replace the source map.

**开启热重载** checks the map and existing declared model inputs twice per second while editing. Background model imports use the Tokio asset workers. The last valid model stays visible on failure. External map edits replace a clean draft only. The editor pauses monitoring during preview. Reopen with the updated asset list when a model introduces a new dependency.

### Behavior example

The orange guide (ID 12) in the sample waits 15 ticks and then follows the blue patrol (ID 11). Select `Behavior` to change the trigger between start, delay and proximity. Actions include idle, movement to a coordinate and following an object. The optional deadline is an absolute simulation tick. Turn it on to expose its numeric value. Entity reference buttons cycle through the other scene objects and an unassigned value. Use a root object with zero horizontal speed, without gravity or a patrol on the same object.

### Author a patrol

Open the bundled example with both the map and its local mesh.

```sh
bazel run --config=fast-ui //examples/game-editor:editor -- --map "$PWD/examples/game-editor/samples/patrol.tmj" --asset "$PWD/examples/game-editor/samples/beacon.obj"
```

Select the spawn object (ID 11), open **组件属性** and switch to `Patrol`. Objects 3 and 10 use `Visual` references to the same original beacon mesh. The sample geometry and material are distributed under the repository's MIT or Apache-2.0 terms.

1. Select an object, choose **组件属性** and switch to `Patrol`. **点击添加路径点** starts a route from scratch. **添加组件** gives you two starter points.
2. Click in the 2D or 3D view. Each point uses integer X and Z offsets from the object's authored origin. Press Escape to finish placing points.
3. Click a numbered point to open its fields or drag it to change its position. Each release is one undo step. Use **向前移**, **向后移** and **删除该点** to change the order. Dwell times use 50 Hz simulation ticks.
4. Use the arrows at the bottom of the inspector to return to the first page. Click the mode to cycle choices. A loop returns directly to the start, ping-pong retraces the route, and one-way travel ends at the final point.
5. Start **试玩**. A route temporarily takes priority over horizontal speed. A manual ground order takes over for the rest of that preview. A dynamic gravity body cannot also follow a patrol. Routes use straight segments without automatic obstacle avoidance.

### Models and compatibility

For `Visual`, click the model value to cycle through imported keys and the default model. Color channels use 0 through 255. Missing references are checked across both placements and templates before play and export. A reference never opens an arbitrary file. Supply model sources using `--asset` or open a portable project.

Older collider records using `sphere` are migrated to the `shape` choice when the map opens. The original file stays unchanged until Save. A failed reload leaves the active draft and its file conflict check intact.

In **3D 编辑**, choose **平移**, **旋转** or **缩放**. Drag on the model to preview the change. Horizontal movement adjusts yaw or scale. Releasing inside commits a single edit, while Escape or releasing outside discards the preview. Translation moves the subtree. Appearance edits apply to the selected visual only. **显示碰撞体** overlays collision proxies and their projected outlines. Radius stays independent of visual scale.

**试玩** creates an isolated world at 50 Hz. Click the ground to direct the first root named `spawn` without gravity. P pauses, **单步** advances one tick, R restarts and Escape returns to the draft. Bodies with gravity are dynamic. An explicit collider without gravity follows its entity as a kinematic body. Gravity defaults to a 40 cm sphere without a collider record. The floor is flat. Gravity on child entities and heightfield maps is rejected.

**导出项目** writes the current draft beside its map in a new `.xrgame` directory. Export includes the scene, a JSON manifest and all imported models with their declared inputs. Dependencies must be inside the model directory. Existing destinations are refused. The portable data can be opened with a compatible editor built for the target platform.

```sh
bazel build --config=fast-ui //examples/game-editor:editor
editor="$(bazel info bazel-bin)/examples/game-editor/editor"
"$editor" --map "$HOME/level.tmj" --export "$HOME/demo.xrgame"
"$editor" --project "$HOME/demo.xrgame" --check 100
"$editor" --project "$HOME/demo.xrgame" --play
"$editor" --map "$HOME/level.tmj" --export "$HOME/demo-desktop" --bundle
"$HOME/demo-desktop/xrack-player" --check 100
"$HOME/demo-desktop/xrack-player"
```

For imported models, repeat the `--asset` arguments on export. The `--bundle` option copies the current native executable beside `content.xrgame`. Keep both together when moving the folder. The player runs the editor's motion systems and bundled scene. Custom Rust gameplay needs its own host. Build the executable on each target and handle platform dependencies, signing and distribution separately.

This editor is independent of the Ironwood ruleset. A [Tiled point scene](../../docs/game-development.md) has one unshifted object layer. Use Ironwood's workshop for symmetrical layouts, terrain painting, skill tuning and game-specific reachability checks. Keep an original copy when changing game-authored maps in the general editor.

```sh
bazel test //examples/game-editor:studio_test //examples/game-editor:export_test
bazel test //examples/game-editor:gpu_test
```

## Roads, packages and collaboration

For a live map authority and connected editor processes, see [shared map sessions](../../docs/live-sessions.md#shared-map-editor). The `--serve-map` option persists edits to the named map. Use `--project DIR --serve-project ADDRESS` to share scenes and automatically publish validated model changes. Join with `--join ADDRESS --scene NAME`. Use `--tls-dir` on both ends and `--accounts` on the server for certificate-bound editing permissions. Keep plaintext services on a trusted network.

Use [authenticated asset transfers](../../docs/live-sessions.md#optional-editor-uploads) to fetch an existing file with `--fetch-asset` and submit changed blocks with `--push-asset`, `--asset-file` and `--base-file`. The project host must opt in with `--allow-uploads`. Model import and version checks happen before replacing the server file.

In **2D 布局** select a root marker and choose **连接车道**, then click another root. Each edit creates a one-way road. **分区与路网** draws the grid and open links with direction arrows. The grid uses 128 Tiled pixels and coarsens for very large source layouts. The fitted editor preview has its own scale. Undo and redo work on the entire link operation.

Edit the `Junction` component to change the mode, speed limit, phase, conflicts or parking spaces. Add `Traveler` to an independent actor and set its start, goal and optional daily visits. On Play the preview bakes the graph and checks references. The editor clock uses 50 steps per simulated minute for schedules. Assign one movement controller per actor. `Vehicle` and `CharacterMotor` have their own collision bodies in flat previews. Their initial height must clear the floor. `Sequence` controls timed cues and facts. The session log records cues and saved sessions retain the active track and facts.

### Publish a content update

Run these commands from the repository root. Choose fresh output directories. First create a standalone content tree and a complete bundle.

```sh
bazel run //examples/game-editor:editor -- --new /tmp/scene-src --template arena
bazel run //examples/game-editor:editor -- --project /tmp/scene-src --cook /tmp/full-build
bazel run //examples/game-editor:editor -- --install /tmp/full-build --export /tmp/release-v1
```

After editing the source project, publish the files whose fingerprints changed and assemble a fresh release. The earlier installation is preserved.

```sh
bazel run //examples/game-editor:editor -- --project /tmp/scene-src --cook /tmp/update --previous /tmp/full-build
bazel run //examples/game-editor:editor -- --install /tmp/update --base /tmp/release-v1 --export /tmp/release-v2
bazel run //examples/game-editor:editor -- --project /tmp/release-v2 --check 240
```

`--profile` sets a target and converter revision key. Changing it forces a full payload. The portable packager copies validated files and preserves their formats. For parallel indexing use [CookIndex::shard and merge](../../crates/xrack-assets/src/cook.rs). Missing jobs, duplicate keys and inconsistent shared inputs fail the merge. The content fingerprint is for change detection. Use a trusted distribution channel.

### Offline map merge

Use a common ancestor and two edited maps. Write the result to a new file.

```sh
bazel run //examples/game-editor:editor -- --ancestor /tmp/base.tmj --map /tmp/mine.tmj --merge /tmp/theirs.tmj --export /tmp/merged.tmj
```

The merge accepts independent position and component edits on a shared roster. Conflicts identify the affected object. Topology changes and changes to unsupported incoming Tiled metadata need manual review. The editor validates the merged map by starting a private simulation before writing it.

See [streaming and simulation](../../docs/open-world.md) for engine APIs and the headless workload.
