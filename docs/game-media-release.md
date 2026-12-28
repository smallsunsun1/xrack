# Long media and native game releases

## Choose the audio path

| Use case | API | Working set and lifetime |
| --- | --- | --- |
| Local one-shot or repeating WAV | `SoundEffect` | Keeps up to one second of stereo PCM ready. Each active long voice streams a one-second queue. Keep the file available during playback. |
| Movies and audio with seeking, playback rate, subtitles or alternate tracks | `MediaPlayer` with `--config=media` | FFmpeg decodes ahead on a worker. The output clock drives video when audio is present. |
| Scene emitters and checkpointed playback | Studio `.xrsound` and `SoundSource` | The simulation advances a 64-bit frame counter at 48 kHz, including on silent servers. The scene mixer requests only the interval being rendered. |
| Offline editing | `xrack_media::decode_effect_blocks` | Receives consecutive finite stereo samples. A consumer error cancels decoding. Use `decode_effect` only when the complete decoded buffer is needed. |

There is no ten-second duration check or 16 MiB source-size check for local
WAVs. For a long scene import, Studio validates the entire stream once.
The first second stays in memory. Later samples occupy independent
8,192-frame pages in a private temporary file. A constant page stores one
stereo frame. A page that round-trips exactly through signed 16-bit PCM
uses two bytes per sample. All other pages keep the original float samples.
The index uses nine bytes per page and lives on disk. Budget about 0.64 GiB
per hour of 16-bit stereo at 48 kHz, or 1.29 GiB for float pages, plus
index and filesystem overhead. Resampling can require float pages.

The last owner releases the file. Replacing the source does not change
already imported samples. Allow enough temporary space for concurrent
imports. Choose `MediaPlayer` for large media files that do not need
deterministic per-tick access.

The WAV writer uses ordinary RIFF for small outputs and [EBU RF64](https://tech.ebu.ch/docs/tech/tech3306v1_0.pdf)
when the RIFF size would overflow. Individual containers, codecs, filesystem
and address-space limits still apply. The mobile video picker copies selected
files into app storage. Supply an explicit byte budget when needed. Recording
quotas, limits on decoded image dimensions, network collaboration snapshots
and Web embedding budgets are separate.

## Diagnose stalls and seeks

The WAV worker fills a one-second ring. It publishes written samples
before moving the write cursor. The device consumes only the published
range, without waiting for the decoder or skipping queued audio when a
producer writes elsewhere in the ring. A storage stall that lasts longer
than the queue can still cause an underrun.

The media worker primes approximately 50 ms of audio at normal speed.
The threshold follows faster playback. End of stream releases shorter clips
immediately. Seekable local files can then build up to 1.5 seconds of device
time in reserve. This targets about 2.2 MiB of stereo samples at 4× speed
plus the last decoder block. Short clips need less. Paused sessions, live
streams and network sources retain their previous read-ahead targets.

The UI and decoder publish a window of immutable PCM blocks. The output
callback reads its own window and reports its clock separately. It never
locks the session or waits for I/O. A slow UI poll cannot block a ready
audio buffer. When the device passes the refill threshold it wakes the
worker even if the host is busy. Seeking invalidates stale clock reports.
A sufficiently long decoder stall can still deplete the queue.

A regular pause preserves the decoder and queued PCM. Device interruptions
can lose submitted audio, so seekable media can restart from the audible
clock. Seeking clears the old picture and subtitle. The decoder follows
inter-frame dependencies but converts only the selected native frame into
RGBA. A native frame beyond the target is retained for the following read.
Late work is discarded if a newer seek has changed the session epoch. A
newly dequeued last image gets a display sample before looping. A reordered
picture can have a presentation timestamp beyond the reported container
duration. The public position stops at the declared duration while the
device clock continues long enough to present the picture and finish.

Run the native backends and editor checks with Bazel.

```sh
bazel test --config=media //crates/xrack-media:media_test //crates/xrack-media:mobile_voice_test //crates/xrack-game:game_test //crates/xrack-game-editor:editor_test
```

The optional `long_local_session` test accepts `XRACK_LONG_MEDIA_FIXTURE`
pointing at a seekable audio/video file longer than 26 hours. The `long_rf64`
tests in the media and editor targets accept `XRACK_RF64_FIXTURE` pointing at a stereo 48 kHz RF64 file longer
than 25 hours. Pass the variables through `--test_env` and use
`--test_arg=--ignored` with the appropriate test filter. Set
`XRACK_MEDIA_TEST_AUDIO=1` for the null playback device. The long video
test also plays across the 32-bit sample boundary before seeking to the
tail. These checks exercise addressing, cancellation and end-of-stream
handling. They do not substitute for a continuous device soak test.

For an optional large-file run, this example makes a synthetic moving
pattern with B-frames and a silent stereo track. Use a local FFmpeg CLI
with H.264 encoding support. The movie takes about 5 GiB. Keep enough
additional space for the compressed container and a separate installation.

~~~sh
ffmpeg -n -f lavfi -i testsrc2=size=1280x720:rate=30:duration=64 -an -c:v libx264 -pix_fmt yuv420p -b:v 432k -maxrate:v 480k -bufsize:v 824k -preset veryfast -g 60 -keyint_min 60 -sc_threshold 0 -bf 3 pattern.mp4
ffmpeg -n -stream_loop -1 -i pattern.mp4 -f lavfi -i anullsrc=sample_rate=48000:channel_layout=stereo -map 0:v:0 -map 1:a:0 -c:v copy -c:a aac -b:a 96k -t 97215 long.mp4
bazel test --config=media //crates/xrack-media:media_test --test_env=XRACK_MEDIA_TEST_AUDIO=1 --test_env="XRACK_LONG_MEDIA_FIXTURE=$PWD/long.mp4" --test_arg=--ignored --test_arg=long_local_session
~~~

The source repeats every 64 seconds. Compare a decoded frame after a
long seek with the same timestamp modulo 64 in the pattern. Also run
the test on the installed movie. A useful smoke test covers addresses
above 4 GiB, a backwards seek and a complete drain of the last GOP.

## Package the player, cooked data and optional files

For native AOT games, [cook the art separately](native-game-assets.md)
before packaging. Pass the generated runtime file group and player inventory
to the release rule. Keep authored models, pictures, shader files and
large audio or video inputs out of Rust compile and linker inputs.

Build the native host and [cook or install the project](game-readiness.md#rehearse-an-update)
first. The resulting folder is the input to `//tools:game_bundle`. The
tool takes an explicit inventory, including any permitted native runtimes
and license files. It does not discover DLL dependencies or sign binaries.
Finish platform signing before packaging. Keep saves and caches outside
the immutable input tree.

Windows importers convert native relative filenames to slash-separated paths when registering or moving assets. Reading an external manifest still requires the portable syntax. Editor updates retain the original manifest lock until the replacement is published.

The following example uses a Windows host and two optional install groups.
Use the real file names, case and extensions from your staged tree. A tree
selector includes matching files recursively and fails on an empty selection.

```json
{
  "target": "windows-x86_64",
  "build": "demo-01",
  "entry": "Game.exe",
  "required": ["world/game.json", "xrack_media_ffmpeg.dll", "Notices.txt"],
  "directories": ["ui/audio", "ui/movies"],
  "chunks": {
    "core": [
      "Game.exe",
      "xrack_media_ffmpeg.dll",
      "Notices.txt",
      {"tree": "world", "extensions": [".json", ".tmj"]}
    ],
    "voices": [{"tree": "ui/audio", "extensions": [".wav"]}],
    "movies": [{"tree": "ui/movies", "extensions": [".mp4"]}]
  }
}
```

Use relative paths with slash separators. Chunk names, build labels and
targets use lower-case letters, digits, underscores and hyphens and start
with a letter or digit. Each file has exactly one owner. Required files
and the entry point belong to `core`. Declare empty directories if a host
uses them to locate the game from a shortcut. Optional content must have a
working fallback in the game.

```sh
bazel build //tools:game_bundle
python tools/release/game_bundle.py pack staged recipe.json releases/v1
python tools/release/game_bundle.py inspect releases/v1
python tools/release/game_bundle.py install releases/v1 games/minimal --chunk core
python tools/release/game_bundle.py install releases/v1 games/v1 --target windows-x86_64
python tools/release/game_bundle.py verify games/v1 --release releases/v1
```

The Python entry point uses Python 3.11 or newer and the standard library.
On Windows the Bazel Python launcher may extract its interpreter into a
long temporary path. Use a short process-local temporary directory or the
Python entry point if extraction fails before the tool starts.
The same commands are available through `bazel run //tools:game_bundle --`
with absolute paths. Use `--chunk voices` to install core and voices.
Repeat the flag for more groups. Omit it for a full installation.
Unselected containers may be absent. The installation receipt keeps
the full inventory and marks uninstalled groups separately.

### Balance package time and transfer size

The CLI accepts `pack --workers 4 --compression-level 3` with the usual
root, recipe and output arguments. Tune both on representative builds.
Level zero stores raw blocks. Levels one through nine use zlib, retaining
the original block when compression increases its size. The default uses
one worker and level one. Choose up to sixteen workers.

Workers compress independent blocks concurrently. The writer keeps at most
two pending blocks per worker and commits them in file order. Output bytes
are reproducible across worker counts with the same inputs, compression
level and compressor implementation. Different zlib implementations can
produce different transport sizes and IDs while installing the same files.
A failed worker cancels publication of the staged release.

### Build a release in Bazel

The [`xr_game_bundle` rule](../bazel/game_bundle.bzl) takes the same recipe.
List the local files relative to the Bazel package. Map generated executables,
runtime libraries and individual files from other packages to their install
paths. Match the names in the recipe, including required notices.

~~~starlark
load("@xrack//bazel:game_bundle.bzl", "xr_game_bundle")

xr_game_bundle(
    name = "windows_release",
    recipe = "recipe.json",
    srcs = glob(["world/**/*.json", "world/**/*.tmj", "ui/audio/**/*.wav", "ui/movies/**/*.mp4"]) + ["Notices.txt"],
    mapped = {
        ":play": "Game.exe",
        "@xrack//crates/xrack-media:native_payload": "",
    },
    content_defined = True,
    parallel_compression = True,
    compression_level = 3,
    tags = ["manual"],
    target_compatible_with = ["@platforms//os:windows", "@platforms//cpu:x86_64"],
)
~~~

Enable `parallel_compression` to reserve four CPUs for the packaging
action. The separate game and shader build actions keep their original
resource requirements. Build the target with
`--compilation_mode=opt --config=media`. The default
output is a `windows_release.xrpkg` directory with a manifest and one
container per group. Inspect or install that directory with the same CLI.
Use `--output_groups=release_manifest` to request the separate
`windows_release.release.json` for a later patch.

An empty mapping value installs the output basenames at the root. A
slash-terminated value such as `"licenses/"` installs the basenames under
that prefix. An exact path requires a single output file. For the rule,
tree selectors see only declared inputs. Unassigned inputs and duplicate
destinations fail the build. List empty directories in the recipe.

Set `base = ":previous_release"` or `base_manifest = "previous.release.json"`
on an update. Choose one. The packaging action reads only the preceding
manifest and the new build's inputs. It streams large inputs in place.
Keep private artifacts local with the appropriate Bazel execution and
cache policy. Nothing here uploads or signs a game.

### Check inputs before exporting a player

When a separate tool stages the game, verify the selected checkout as well
as the staged files. A reused Bazel server may still point at a previous
local repository when an injected path changes and repository fetching
has been disabled. Keep repository refresh enabled across checkout changes.

```python
load("@xrack//bazel:game_bundle.bzl", "xr_player_receipt")

xr_player_receipt(
    name = "play_receipt",
    srcs = ["BUILD.bazel", "ui/main.xr"] + GAME_SOURCES + COOK_INPUTS + MEDIA,
    outputs_to_verify = [":play", ":play_assets", ":view_assets"],
    tags = ["manual"],
)
```

Declare the game's complete source and asset lists using package-relative
paths. Build this target alongside the player during release preparation.
The separate `play_receipt.xrbuild` records SHA-256 digests of sources by
relative name and artifacts by basename. The staging tool checks source
membership, verifies the digests and compares the copied player and packs
with the same receipt. Reject mismatches before publishing the directory.
Keep the receipt in the build workspace. Its contents do not authenticate
a distributor. Regular development builds need only the player and its
runtime inventory and can skip the hashing pass.

When using the optional Windows DLSS configuration, build `:play` and
`:play_receipt` together with `--config=dlss`. The aspect adds a companion
`play_receipt.dlss.xrbuild` next to the normal receipt. Its sole source
digest identifies the exact bytes of `play_receipt.xrbuild`. The artifacts
identify the SDK libraries and license plus the executable's DLL runfiles
by installed name. Copy those files from `play.dlss`, check both receipts
and the staged hashes before launching the player, and retain the full
vendor license. An old release directory might contain the right names
with different contents. These two build records stay outside the player.
A normal build without the DLSS aspect does not resolve its SDK for this
check.

### Patch and roll back

```sh
python tools/release/game_bundle.py pack staged-v2 next.json releases/v2 --base releases/v1
python tools/release/game_bundle.py install releases/v2 games/v2 --base games/v1
python tools/release/game_bundle.py verify games/v2 --release releases/v2
bazel test //tools:game_bundle_test //crates/xrack-assets:assets_test
```

The packer compares against the preceding **release bundle**. The installer
reads reused blocks from the preceding **installation**. Keep the release
metadata and the original installed tree. The content ID covers the target,
build, entry point, layout and file digests. The transport ID also identifies
the encoded extents. Players who installed the same build from a full
package or through a patch can take the same next update.
A patch requires a matching receipt and every reused block of each selected group. To add a previously
omitted optional group when its base is unavailable, install from a full
release. Removed files do not carry into the new tree.

Each `.xrc` stores consecutive blocks of its group's files, compressed
only when smaller. `release.json` records extents and SHA-256 digests. Use
`--max-bytes` to budget installed files, including reused bytes. It excludes
container metadata and filesystem overhead. A temporary sibling directory
receives all selected files before a final rename. Output paths must be new.
Test the new build from a different working directory, switch the launcher
after verification and keep the previous folder for rollback. The tool
does not publish to a service or change a live launcher.

### Resume a large installation

Pass `--resume` to the first install or repair and repeat the same command
after interruption. For example, an upgrade can keep partial movie data.

```sh
python tools/release/game_bundle.py install releases/v2 games/v2 --base games/v1 --resume
python tools/release/game_bundle.py verify games/v2 --release releases/v2
```

An incomplete installation remains in a private `.xrack-resume-*` sibling
of the destination. The output appears only after verification. The plan
binds the destination, transport ID and selected groups. A second writer
cannot use the same plan concurrently. Restarting checks every complete
block against the trusted release and rewrites torn or mismatched blocks.
It also checks the reconstructed file digests and rebuilds the receipt.
Existing installations and their save data remain untouched.

Keep the original base and bundle available. Use a new destination to
change the release or selected groups. A failed attempt can retain most
of the game's installed size. Use the default installation mode for an
ephemeral stage. The JSON result reports the verified staged bytes, bytes
written and payload read from the containers during this attempt.

### Repair media and add optional groups

Use a trusted full release for the exact installed build. Keep the original
installation and its receipt. The repaired copy goes to a fresh directory.

~~~sh
python tools/release/game_bundle.py repair releases/v2-full games/v2 games/repaired --target windows-x86_64
python tools/release/game_bundle.py repair releases/v2-full games/repaired games/expanded --chunk movies
python tools/release/game_bundle.py verify games/expanded --release releases/v2-full
~~~

Repair preserves the installed groups and adds the requested ones. It
validates each existing block against the full release, even if the
installation used a patch with different boundaries. A missing file,
a short read or a digest mismatch triggers a read of the corresponding
range of its container. Healthy groups need no local container. Missing
receipts, mismatched builds, unreadable files, links and corrupt replacement
data prevent publication. Restore from a clean full package if the receipt
is lost. A repair needs disk space for another complete selected tree.

The JSON result reports verified local bytes, restored uncompressed bytes
and container payload bytes read. The final number excludes the manifest,
filesystem read-ahead and network protocol overhead. The tool operates on
local files. Keep launcher selection, signatures and network delivery in
the distribution channel.

### Send only changed file records

For a small asset edit in a large game, the full block catalog can be
larger than the changed data. Retain the full publisher catalog, then
compact a version 2 patch for delivery. Start with a content-defined
release and its update as described in the next section.

```sh
python tools/release/game_bundle.py compact releases/v2-cdc downloads/v2 --base releases/v1-cdc
python tools/release/game_bundle.py inspect downloads/v2 --base games/v1
python tools/release/game_bundle.py install downloads/v2 games/updated --base games/v1 --resume
python tools/release/game_bundle.py verify games/updated --release releases/v2-cdc
```

The first command runs on the publisher side. It reads both release
catalogs and copies the patch containers without recompression. Send
`downloads/v2/update.json` and the corresponding `.xrc` files. The
manifest includes new and changed records, removals, the expected base
content ID and the expected installed content ID. Sign or authenticate
this manifest through the distribution channel.

On the player's machine, `--base` points to an installed game. The
installer rebuilds the omitted records from the receipt, verifies the
resulting inventory and checks reused bytes and completed files. It
accepts an equivalent base that arrived by a different patch route.
Installing a group still requires its referenced data in the base. The
installed tree contains a complete receipt, so it can take the next
update or be repaired from a matching full release. To verify against
the download itself, use `verify games/updated --release downloads/v2
--base games/v1`.

With Bazel, set `compact_update = True` and supply `base` or
`base_manifest` on `xr_game_bundle`. The output tree then uses
`update.json`. The separate `release_manifest` output group still
contains the full publisher catalog. Use that for subsequent builds.
For an unchanged v2 file, the packer checks its entire digest and can
reuse existing block boundaries. Equal file sizes or modification times
alone never establish a match.

### Keep moved data out of patches

The default format uses fixed 1 MiB blocks and checks the old file at
the same offset. For large media files, archives and executables containing
cooked assets, a small insertion can displace every following block.
Enable content-defined boundaries on the initial release to detect those
moves. Subsequent patches inherit the format.

```sh
python tools/release/game_bundle.py pack staged-v1 recipe.json releases/v1-cdc --content-defined
python tools/release/game_bundle.py pack staged-v2 next.json releases/v2-cdc --base releases/v1-cdc
python tools/release/game_bundle.py install releases/v2-cdc games/v2 --base games/v1
python tools/release/game_bundle.py verify games/v2 --release releases/v2-cdc
```

Version 2 looks for a boundary within 64 KiB to 1 MiB of the previous
one. The final block can be shorter. Matching still requires the same
file path, install group, block length and SHA-256 digest. Reuse refers
to absolute byte offsets in the installed base. The installer checks the
copied bytes and the complete output file. Expect a larger index and
additional CPU work. Measure the total size including `release.json`.
The 64 MiB metadata budget still applies to both formats.

For an existing release, pack the previous immutable tree again with
the same recipe and `--content-defined`. Check that the content IDs
match. The players' existing installation receipts remain valid. An
update directly from a v1 manifest with `--content-defined` can also
reuse identical files, but that manifest lacks the new internal boundaries
of changed files. Update the installer before sending version 2 packages.

Verify release identity through the platform's authenticated distribution
channel before installation. Hashes in a mutable manifest only detect
inconsistency with that manifest. Use trusted directories with no simultaneous
writers. The player opens ordinary installed files. No runtime container
mount is required.

## Design references and regression cases

The comparison uses [Unreal Engine 5.9](https://www.unrealengine.com/news/unreal-engine-5-9-is-now-available?lang=en).
These are XRack implementations and checks. They do not change Unreal Engine.

| Reference | XRack application |
| --- | --- |
| [Audio stream caching](https://dev.epicgames.com/documentation/en-us/unreal-engine/an-overview-of-audio-stream-caching-in-unreal-engine) and [Quartz](https://dev.epicgames.com/documentation/unreal-engine/overview-of-quartz-in-unreal-engine?lang=en-US) | Keep the start available and bound active memory. Use the device clock for synchronized video and a separate deterministic clock for game simulation. |
| [Electra](https://dev.epicgames.com/documentation/en-us/unreal-engine/electra-media-player-in-unreal-engine) and [5.9 Protron media fixes](https://dev.epicgames.com/documentation/en-us/unreal-engine/unreal-engine-5-9-release-notes?application_version=5.9) | Regress immediate pause and play, stale output after seeking and presentation of the final frame. Tests compare decoded pixels and exercise UI stalls with a null audio device. |
| [Packaging](https://dev.epicgames.com/documentation/unreal-engine/packaging-your-project?application_version=5.9), [Zen Loader](https://dev.epicgames.com/documentation/unreal-engine/zen-loader-in-unreal-engine?application_version=5.9) and [5.9 chunk packaging fixes](https://dev.epicgames.com/documentation/en-us/unreal-engine/unreal-engine-5-9-release-notes?application_version=5.9) | Keep cooking separate from distribution. Test a core-only installation after removing the optional movie container. |
| [Platform-agnostic PAK patches](https://dev.epicgames.com/documentation/unreal-engine/how-to-create-a-patch-in-unreal-engine) and [BuildPatchServices](https://dev.epicgames.com/documentation/unreal-engine/API/Runtime/BuildPatchServices) | Resume an interrupted installation from verified staged ranges. Test a header insertion and a subsequent deletion in a large file. Restore both updates from verified blocks. Corrupt part of a sound track and restore just that range of its container while keeping intact packages offline. |
| [UE-278356](https://issues.unrealengine.com/issue/UE-278356) | The issue concerns rescanning packaged registry entries. The full inventory survives partial installation and verification. An absent optional file never erases a catalog entry. |
| [UE-164040](https://issues.unrealengine.com/issue/UE-164040) and [UE-35477](https://issues.unrealengine.com/issue/UE-35477) | Treat historical non-ASCII and absolute-path failures as relocation tests. Exercise a Unicode path, a different working directory and a moved installation. |
