# Local HLS livestream

Run from the repository root. The sample uses Python 3 to serve a local HLS stream and FFmpeg with the `libx264` encoder to generate two synthetic bitrate variants. The player uses XRack's bundled media library.

```sh
python3 examples/video/live_server.py
```

Open [live.xr](live.xr) in VS Code and run **XRack: Open Live Preview**. You can also launch the native window in another terminal.

```sh
bazel run --config=media //examples/video:live
```

1. Live playback starts muted. The panel below the seek bar shows the current bitrate, playback position, and seekable range.
2. Drag the seek bar left and release to jump to an earlier frame. Click **Go live** to return to the live edge.
3. Wait for playback to switch from 120 kbps to 480 kbps. Click **Simulate weak network** (模拟弱网) to throttle HLS delivery to 180 kbps and let playback drop to 120 kbps. Click **Restore network** (恢复正常) and wait for the buffer to stabilize before it switches back. Both switches use the same livestream.

The seekable window holds up to twelve one-second segments. The server listens on `127.0.0.1:8785`. Press Ctrl+C to stop it and remove the temporary segments.
