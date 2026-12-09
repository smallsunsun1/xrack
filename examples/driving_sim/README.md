# Pilot Driving Simulator

Pilot is a dashboard and interactive 3D driving demo. `SceneView3D` renders traffic, roads, and a planned path alongside native XRack controls. The vehicles use glTF geometry and HDR environment lighting. All driving state and sensor readings are simulated.

## Build and run

```sh
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //examples/driving_sim:driving_sim
```

Switch between follow, overhead, and free cameras. In the Chinese UI, choose **跟车** for follow, **俯视** for overhead, or **自由** for free view. Click a vehicle to inspect its lane and distance. The demo includes lane changes, an urban intersection replay, and reversing into a parking space.

Open [driving_sim.xr](driving_sim.xr) in VS Code for live preview. Use **3D Stats** to inspect viewport rendering. Run the test below for the scripted driving scenarios.

```sh
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false //examples/driving_sim:driving_sim_test
```

The [detailed guide in Chinese](guide.zh-CN.md) covers the replay controls, recorded input, benchmark methodology, and comparisons with Qt Quick. See the [3D scene guide](../../docs/scene3d.md) for the rendering APIs used here.
