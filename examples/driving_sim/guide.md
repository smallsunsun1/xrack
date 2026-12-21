# Pilot driving simulator

This vehicle example uses `SceneView3D` to render the road, vehicles, and planned trajectories. `assets/` includes glTF meshes such as curved body panels, panoramic windows, wheel hubs, and light groups, as well as HDR environment textures for the vehicle's paint reflections. The planned trajectories are curved along the target lanes, and the width of the corridor is preserved during lane changes.

```sh
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //examples/driving_sim:driving_sim
```

- Click **Following the vehicle**, **Top**, or **Freedom** to switch the viewing angle. In free view mode, you can drag around by dragging the mouse, zoom in with the mouse wheel, and click on **Reset perspective** to return to the default camera setting.
- Select the 3D vehicle to view scene annotations, lanes, and the vertical distance relative to the vehicle.
- Click **Let's start the demonstration** or **Pause the demonstration** to control traffic and navigation. When pausing, press **Step** to retain the current assist status. In the navigation assist mode, left-hand lane changes can be simulated, and then switch back to the middle lane. The change request will be delayed until a distance of less than 9 meters between the vehicle and the one ahead is reached. The request can be canceled, and switching to other driving modes will also cancel the request.
- In road mode, point **Simulated lane line loss** can simulate auxiliary functions that are currently unavailable, lane change abortions, and steering takeover prompts. During the steering takeover period, the vehicle's lateral position is retained. It is still necessary to confirm the steering takeover after the lane lines have been restored.
- Click **Urban intersections** to switch to the intersection. During a red light, the vehicle stops in front of the stop line, and continues straight after the green light. The navigation panel displays the recommended lane and the distance from the stop line. Lateral vehicles, pedestrians, and cyclists will be displayed as the replay progresses. Stop at the end frame after exiting the intersection. Click **Demonstrate again** to replay the scene. The **Replay** at the bottom of the intersection can be dragged to any frame. The time axis title shows the current event stage, and the stage indicator bar is displayed below the corresponding button. The event buttons, as well as **Previous event** and **The next event**, allow jumping between parking, green light, entry, occlusion, re-capturing, and ending. Both dragging and jumping will pause the replay. The **rate** button in the top bar can be cyclically switched using 1×, 0.5×, and 2×. The time axis displays the original replay time. The intersection replay can be navigated using **Ctrl+J** and **Ctrl+L**, and can be played or paused using **Ctrl+K**.
- The urban intersection defaults to focusing on the simulated target **C-01**. It enters from the right side, and when it is occluded, the 3D detection model is removed. The panel retains the identity of the same target, and the current distance is temporarily unavailable. The target card retains the last observed vertical distance, and the time since the observation is displayed accordingly. If the last observation point is still within the frame, the cockpit will mark it with "last position". After capturing again, the same target and distance are restored. You can select a vehicle, or click on **Selected target** to return to C-01. The entry, occlusion, and position are all derived from the current replay frame. Dragging back to the same frame will restore the same state.
- At the top of the city intersection, **Concentrated traffic flow** switches 48, 96, and 192 vehicles in sequence. The pressure scenario uses the same vehicle mesh, two sets of instances with stable serial numbers, and continuous vehicle movement.
- Click **Parking** to enter the simulated R-brake mode, then click **Starting the reverse movement**. The vehicle moves along a curved path to the desired position. The panels display the simulated distances on the left, rear, and right sides. The distance bar changes color as the distance between the panels decreases, shifting from green to amber or red. The vehicle pauses when a pedestrian crosses the path, and continues after the pedestrian has passed. The rearview and top view share the same scene. Only the rearview mode is supported. The demonstration shows that reaching the end of the path will transition to the P-brake mode.
- Click **Cut to twilight** to reduce the exposure of the 3D image. When switching between modes, the existing HDR scenario results will be used, and the display colors will be recalculated.
- After the start, approximately 2 seconds later, a vehicle will appear from the rear on the left side. The detection number will change from 3 to 4. This vehicle will leave the tracking range after passing by itself. If this vehicle is selected at this point, the scene markers and the tracking panel will clear the selection. This cycle repeats every 8 seconds, and the initial traffic situation will be restored.

The city replay will retain the prepared scenes of the accessed frames, and when re-positioned to that frame, it will directly reuse the cached data. The cache covers this fixed-length segment of the replay, and after the free viewpoint moves, the corresponding frame will be prepared again using the current camera pose.

Vehicles that appear briefly are managed by the `passing-vehicles` model. A new row is added when entering, the row is updated when moving, and removed when leaving. The model and picking of the viewport share this table. Similar vehicles continue to use the embedded glTF resources.

In VS Code, open [driving_sim.xr](driving_sim.xr), and use **XRack: Open Live Preview** to launch the interpreter preview. **3D Stats** allows you to view the rendering of the viewport and the sampling statistics. All driving states and vehicle data are simulated. The speed, speed limit, and auxiliary status are displayed in the upper-left dashboard. The route and perspective are presented using small panels respectively.

```sh
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false //examples/driving_sim:driving_sim_test
```

## Replay an external recording

Start the AOT or hot-reload-enabled interpreter window using the same timestamped JSON file.

```sh
bazel run //examples/driving_sim -- --recording "$PWD/examples/driving_sim/recording_sample.json"
XRACK_LIVE_PROJECT="$PWD" XRACK_PROFILE_UI=1 bazel run //examples/driving_sim:driving_sim_live
```

[Record sample](recording_sample.json) is synthetic data. Files of version 1 include declarations for `version`, `lanes`, and `frames` at the root level. The planning paths for lanes and each frame are represented by an `[x, z]` point list, with coordinates in meters. The frame contains `time_ms` that increases strictly from zero, `speed` in kilometers per hour, the vehicle's posture, a list of targets with stability IDs, and `route`. The posture's `yaw` is measured in degrees. When the original sampling interval does not exceed 300 ms, interpolation is performed between targets shared by two samples. Longer intervals retain the previous complete scene until the next sample. The interface advances one position every 50 ms. This version prepares each displayed scene when opened, so a single recording can last up to 60 seconds.

Open **XRack: Sync Editor to Running App** in the interpreter window. When the native window Option-click on a 3D object, the additional panel **3D scene** follows it, displaying the model line, world coordinates, and material slots. The panel can also select nodes and view the source code of the viewport. When modifying the layout and reload, the recorded data, playback, and selected targets within the program continue to function. Even if a target is missing in a certain frame, the additional panel retains the target ID, and the model line will be updated when it reappears.

Use the following tests to verify the same rendering on the target machine. When the hardware option is enabled, the test requires device enumeration to be set to integrated or discrete GPUs.

```sh
bazel test --test_env=XRACK_SPATIAL_REQUIRE_HARDWARE=1 //examples/driving_sim:driving_sim_test
```


## Vehicle speed and Metal replay

The host can set the value to `reported-speed` (unit: km/h). A negative value will revert to the simulated vehicle speed. Changing this property only affects the display in the dashboard. The 3D viewport will continue to use the previous texture. The camera and traffic conditions will progress independently.

On Apple Silicon, use the Qt macOS SDK with Quick (including Shapes), Quick 3D, Quick Timeline, and Balsam. Below, we run two sets of engines using Qt 6.8.3, CMake, and Python 3.10+. The Qt SDK is used solely for comparison purposes.

```sh
bazel build --repo_env=CARGO_BAZEL_ISOLATED=false //examples/driving_sim:driving_sim_bench
python3.11 examples/driving_sim/benchmark/compare.py \
  --qt /absolute/path/to/Qt/6.8.3/macos \
  --output .tools/driving-perf/results
```

- `orbit` and `traffic` both use the same GLB, camera, traffic, and trajectory deformation in a 1174 × 550 resolution with 4× MSAA rendering. They share the same lighting setup, using directional lights instead of environment maps, shadows, and distance fog. However, the renderer's implementation of materials and lighting still results in pixel differences.
- For pure 3D viewport fixtures, use the embedded font mode to prepare the renderer for rendering. For window fixtures, use the system font mode to draw cockpit text and controls.
- `intersection` and `parking` also use the same lighting configuration. The two backend-exported track versions record object identifiers, the actual meshes used, the complete affine transformation, and colors. Qt plays back from the same track. The intersection replay includes traffic lights, lateral traffic flow, pedestrians, and cyclists. The parking replay is displayed in both engines using two 587 × 550 viewports, with an output width of 1174 pixels.
- `city-review` uses a fixed sequence of fast forward and rewind operations, covering the C-01 cut-in, occlusion, re-capturing, and replay jump. `cockpit-city-review` adds 3D viewports, gauges, target cards, and event timelines of the same size within a 1240 × 736 full window. Both examples use the same lighting. Qt records the replay interface in the same state. The AOT and interpreter of XRack are also tested through interactions such as dragging, clicking, and frame by frame playback.
- `cockpit-traffic`, `cockpit-intersection`, and `cockpit-parking` run on the full-size Xrack device with dimensions 1240 × 736. The lighting and gauges of the original interface are retained.
- `cockpit-parking-matched` uses a common lighting system with a viewport size of 1240 × 736 pixels. Qt uses two cameras and the same replay record to draw distance bars, pedestrian waiting, and parking completion status. Each viewport maintains a size of 587 × 550 pixels, with 4× MSAA processing.
- `dense-48`, `dense-96`, and `dense-192` measure dense traffic under common lighting conditions. Qt runs both ordinary vehicle nodes and the same set of vehicles that are explicitly instantiated. XRack reports the number of actual color rendering, vertex references, instance buffer uploads, and clipping numbers. `viewport_bundle_hits` and `viewport_transparent_bundle_hits` record the number of times transparent command packets and independently sorted transparent command packets are reused.
- In the complete vehicle software, `telemetry` only changes the vehicle speed, comparing the effects of enabling and disabling viewport cache.
- `exposure` switches between daylight and twilight exposures on a stationary full-frame camera. The `display_input_cache_hits` value in steady-state reports should be equal to the number of frames, and `color_draws` should be zero.
- Adding `--pixel-ratio 2` allows testing high-resolution screens on both engines. The city cockpit still uses a 1240 × 736 logical layout. The target device pixel size is 2480 × 1472. The main viewport has a device pixel size of 2348 × 1100. The same 4× MSAA method is still used. The report records the logical size, device pixel size, and magnification, and checks the actual rendered sizes on both sides.
- Each item has 5 rounds by default. After each warm-up, 144 frames are collected, and the order of engine execution is rotated within each round. The time taken for pure rendering to GPU completion, as well as P50 and P95 with scene updates, and the first frame time within the process are recorded. XRack also records segmented data for simulation progress, component evaluation, scene preparation, CPU submission, and waiting for GPU completion. Readback and drawing do not count towards the frame time.
- `setup_and_first_frame_median_ms` first adds the initialization time of each round and the time taken to reach the first frame, then takes the median value. XRack reports `first_submit_median_ms` separately, which is used to determine the overhead before the CPU commits the first frame. `entry_to_first_frame_median_ms` counts from the respective `main` entry until the GPU completes the first frame, covering the application initialization and preparation steps. Qt's `replay_read_median_ms` separately records the time taken to read and parse the replay file.
- The warm-up is set to a static image by default, to save the overhead of the first movement and lane change. Adding the `--warm-replay` flag in the comparison script will allow for a full replay before measuring the steady state.
- Save the original frame time and two RGBA8 snapshots per round. The script verifies that the replay data is consistent between AOT and the interpreter, that the snapshots are repeatable, and that there is per-pixel consistency between the XRack backend and the cache switches. Summarize the `summary.json` in the output directory. The complete Qt car replay snapshot allows for a maximum deviation of 1 RGB quantization level across processes, with alpha values must be consistent. Report the maximum deviation and the number of change channels. The rendering delay of the native window needs to be measured in an open desktop session.
- For the intersection window, you can add `--isolate-viewport` to measure the viewport separately. This mode retains the 1240 × 736 target size, viewport position, and rounded clipping. It eliminates the need for a cockpit layer, making it suitable for determining 2D rendering overhead.
- When it is necessary to separately identify the rendering overhead of XRack, `driving_sim_bench --workload traffic --diagnose --output <directory>` can be run. The GPU query will change the measurement overhead. This round is only used for checking channels. The `cold_viewport_gpu_ns` record in the report shows the total GPU time spent on rendering channels for each viewport in the first frame. `viewport_gpu_ns` lists the available GPU timestamps based on the replay frames. Frames without returned timestamps are marked as `null`.
- Frame by frame correctness check with `--verify-pixels`, writing the pixel hash for each frame in `xrack.json`. It can be enforced using `XRACK_GENERIC_SCENE_SHADERS=1` for general 3D shaders, compared with the pipeline selected based on scene and material settings by default. The frame by frame readback is executed separately.
- With `--copy-target`, it is possible to use XRack target textures that support GPU copy for texture testing. It also simulates the texture rendering capabilities of snapshot rendering. With `--require-qt-parity`, after saving the results, it will verify whether the AOT and interpreter's rendering P50, P95, and the time taken for the first frame within the process all meet the Qt standard. Each metric uses the fastest Qt data from ordinary nodes and explicitly instantiated instances in that scene as the threshold.
- `--require-aot-ahead` requires that, under the same Metal adapter, target size, and magnification, the initial setup time of AOT and the first frame time, as well as the steady-state P50 and P95 values including scene updates, are all strictly lower than the fastest Qt data for the matching scenario. The results of the interpreter's measurements are recorded in the report, which facilitates tracking the difference between it and Qt.
- Using `--reuse-viewport-texture` allows for an offscreen interface that supports returning the entire texture. Full-screen viewports that meet the conditions can directly return to the retained GPU texture. The preview screenshots also use this path.

The value of `--case` can be specified repeatedly when running in dense traffic conditions.

```sh
python3.11 examples/driving_sim/benchmark/compare.py \
  --qt /absolute/path/to/Qt/6.8.3/macos \
  --output .tools/driving-perf/dense \
  --case dense-48 --case dense-96 --case dense-192 \
  --warm-replay --reuse-viewport-texture
```


These runs cover the updated intersection replay in both viewport-only and dashboard modes.

```sh
python3.11 examples/driving_sim/benchmark/compare.py \
  --qt /absolute/path/to/Qt/6.8.3/macos \
  --output .tools/driving-perf/city-review \
  --case city-review --case cockpit-city-review \
  --warm-replay --reuse-viewport-texture
```

The parking reference can simultaneously accommodate both a pure viewport and an entire window.

```sh
python3.11 examples/driving_sim/benchmark/compare.py \
  --qt /absolute/path/to/Qt/6.8.3/macos \
  --output .tools/driving-perf/parking \
  --case parking --case cockpit-parking-matched \
  --warm-replay --reuse-viewport-texture
```

### Native macOS presentation traces

```sh
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/driving_sim:driving_sim -- --city-replay --profile-present
```

This command opens the window and automatically plays the City Intersection. The `frame_presented` in the log uses the actual rendering timestamp of the Metal drawable, which is suitable for checking the frames displayed in the replay timeline. The offscreen reference point continues to be the end point for timing by the GPU.

### Native window presentation comparison

Run the following command in the unlocked macOS desktop session. Each engine will open its window in turn, advancing the city cockpit by 50 ms as a replay frame. Use the same 179-step trajectory, shared lighting, and 4× MSAA. The script checks the scaling ratio based on the actual drawable size, and by default, each engine runs three rounds.

```sh
bazel build --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/driving_sim:driving_sim //examples/driving_sim:driving_sim_bench
python3.11 examples/driving_sim/benchmark/native_compare.py \
  --qt /absolute/path/to/Qt/6.8.3/macos \
  --output .tools/driving-perf/native --pixel-ratio 2
```

Adding `--compare-interpreter` allows for the simultaneous measurement of the interpreter's native window. The interpreter uses the same replay component and window timer.

The `native-summary.json` records the interval between adjacent Metal `presentedTime` updates, as well as the time taken from the start of each scheduled replay update until the first actual presentation of that update. The delay is calculated based on the update sequence number and start time carried by the same drawable. The first and last ten updates are used for transition purposes. The report lists the update sequence numbers that were not presented during the steady-state period.

When adding `--require-aot-ahead`, it requires AOT and Qt to use the same Metal adapter after saving the report. Both sides should display steady-state updates, and the updates of AOT should be lower than those of Qt at P50 and P95. This metric includes replay updates and exchange chain latency. A 20 Hz frame interval is used to check the display rhythm. Off-screen throughput is measured using `compare.py`.
