# Switchyard

Collect two energy cells in each level and reach the exit. Move with WASD, the arrow keys or the on-screen buttons. The native app also accepts the left stick and directional pad. The map and the 3D viewport show the same rover and level state.

## Play and edit

- Open `ui/switchyard.xr` in VS Code and run **XRack: Open Live Preview**. Click inside the preview to use the keyboard.
- Open `ui/dock.xrstage` or `ui/ridge.xrstage` and run **XRack: Open Stage Grid** to edit the terrain and pickup positions. **Live Preview** in the grid uses Switchyard's movement and pickup rules. Keep an `S` entrance and a `G` exit, and put `energy` pickups on reachable floor cells before the exit. A rejected draft leaves the current run available. The levels are embedded from these files when the game compiles.
- With Rust 1.99.1 or later, run `cargo run` to build and open the native game. `build.rs` compiles the same `.xr` entry used by the preview.

## Test changes

Open `switchyard.xrtest` and run **XRack: Run UI Test**. The scenario steps the `GameClock` with explicit frame durations and checks keyboard hold and release, gamepad stick and directional pad, walls, pickup persistence, the locked exit, both levels and restarting. You can also run `xrackc --emit ui-test switchyard.xrtest` with the matching current compiler and standard modules.
