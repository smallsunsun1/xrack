# XRack DevTools

Use **xrack-dev** in a terminal or **xrack-mcp** as a local stdio server. Both
entry points use the [same operation catalog](../crates/xrack-devtools/src/catalog.rs)
and workspace checks. Start with a saved file. Add a running host to see
unsaved scene state or inspect the UI. Grant input, draft edits or trusted
tasks separately.

## First run

Build the two executables from the XRack checkout. The default tools can run
without a GPU, a Studio window, MLIR or a game executable.

```sh
bazel build //:xrack-dev //:xrack-mcp
bin="$(bazel info bazel-bin)/crates/xrack-devtools"
"$bin/xrack-dev" --workspace "$PWD" project describe --json
"$bin/xrack-dev" language components --query button
"$bin/xrack-dev" language component --component SceneView3D --member fixed-texture-size
"$bin/xrack-dev" language check --entry templates/basic/main.xr
```

Use matching Windows flags for the build and the output path query.

```powershell
bazel build --config=windows //:xrack-dev //:xrack-mcp
$bin = Join-Path (bazel info --config=windows bazel-bin) "crates/xrack-devtools"
& "$bin/xrack-dev.exe" --workspace $PWD language check --entry templates/basic/main.xr --json
```

For Studio and registered workers, also build `//:studio` and `//:xrackc`.
Keep their platform runtime libraries alongside the executables. The Studio
launcher provides the same disk report through
`xrack-studio check-source --workspace /path/to/project --entry ui/main.xr`.
It prints JSON and returns an unsuccessful process status on a failed check.
It does not open an editor window. The `xrack new` and `xrack templates`
entry points remain available.

## Connect an MCP client

Configure one local stdio server per workspace. A JSON server map may look
like the following.

```json
{
  "mcpServers": {
    "xrack": {
      "command": "/absolute/path/to/xrack-mcp",
      "args": ["--workspace", "/absolute/path/to/project"]
    }
  }
}
```

Use `xrack-mcp.exe` on Windows. Individual tool calls cannot change the
workspace. The server does not register itself, open an HTTP port or start
Studio on connection. Stdout is reserved for newline-delimited JSON-RPC.
The server exits on EOF. Each input line has a 64 KiB limit. Use unique
in-flight request IDs. Cancellation suppresses the response and asks a running
foreground task or wait to stop. A parser may finish its current work. A
cancellation cannot roll back a host operation already dispatched.

The server supports the [2025-11-25 initialization handshake](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle)
and [2026-07-28 per-request metadata](https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning)
with `server/discover`. Both paths expose `tools/list`, `tools/call`,
`resources/list`, `resources/templates/list` and `resources/read`. Use the
advertised input and output schemas. The tool list is fixed by startup options.
`session list` and `session describe` report the intersection of a host's
capabilities and the client's startup grants. A read-only client sees
`editable=false` even when the same Studio window accepts edits from
another authorized client. Studio still checks its current state and
the user's approval when applying a change.

The resource list contains a workspace-specific project URI and
`xrack://builtin/components`. Expand `xrack://builtin/components/{component}`
with an exact public name, such as `Button`. Resources return JSON text.
File URIs, arbitrary path segments and references to other workspaces are
rejected. A single member lookup through the tool usually needs less context
than reading a complete component.

## Offline inspection

All paths passed to tools are workspace-relative. Use forward slashes. The
workspace root and the optional trusted registry are supplied when launching
the process. The MCP argument names appear in parentheses below.

| CLI command | MCP tool | Use |
| --- | --- | --- |
| `project describe` | `xrack_project_describe` | Project markers, enabled operation IDs and source kinds |
| `language components` | `xrack_language_components` | Search public built-ins by substring (`query`, `offset`, `limit`) |
| `language component` | `xrack_language_component` | Resolved properties, access flags, events and methods (`component`, optional `member`) |
| `language check` | `xrack_language_check` | Syntax, local imports, semantics and anchor-size warnings (`entry`, `source` set to `disk`) |
| `language symbols` | `xrack_language_symbols` | Search declarations in the entry and its local imports (`entry`, optional `query`) |
| `language definition` | `xrack_language_definition` | Resolve a symbol at `entry`, optional `file`, `line` and `character` |
| `language references` | `xrack_language_references` | Find compiler-resolved uses of a declaration at the same position |

Check a saved UTF-8 `.xr` file. Disk analysis follows local `.xr` imports
inside the workspace. A source next to its caller takes precedence. A
missing bare filename can use the importing file's adjacent
[`xrack-imports.json`](../examples/document-editor/xrack-imports.json).
Targets are relative to that map. The CLI and MCP use the same rules for
checks, symbols, definitions and references. They do not scan parent
directories for Cargo manifests or follow SDK and process import paths.
Symlinks and Windows reparse points are rejected for maps and sources.
Limits are 512 inputs, 8 MiB per source, 256 KiB per map and 32 MiB in
total. The file count in a check result counts XR source files only.
Read `data.summary` for diagnostic totals. Up to 32 diagnostics are included.
A truncated report retains the totals. Positions use zero-based lines and
UTF-16 columns with an exclusive end. Human-readable CLI diagnostics start
at 1.

To speed up repeated checks and navigation, the MCP process keeps parsed
documents from the last collected import graph when its source text totals
at most 2 MiB. This limits the input size retained for reuse. In-memory
syntax trees can be larger. Each call rechecks paths, reads current bytes
and compares content digests before reusing a parse. It walks imports and
recomputes semantic results for the current request. The cache is private to
one workspace and process, never written to disk or client state, and cleared
when a larger graph is collected.

When navigating, pass `source.snapshotId` back as `snapshotId` or `--snapshot`.
The snapshot covers entry path, relative paths, source bytes and each import
map that was consulted. Changing a map invalidates earlier cursors. Compare
snapshots within one workspace and engine build. Choose `file` from this
entry's import graph. Page results with `offset` and `limit`. A null
`nextOffset` marks the end. Navigation covers the symbol sites available to
the compiler. Results can be incomplete for invalid documents. Disk analysis
does not read unsaved code buffers, search outside SDK roots, compile MLIR,
decode assets, run a build or execute game code. Use a registered compiler
check when static resources and translation files matter.

## Live and Studio sessions

Set `XRACK_DEVTOOLS_PROJECT` to the absolute workspace directory **on the
development host**. Launch an XRack Live executable built with live reload or
open a saved local project in Studio. The live source or Studio document must
be inside that root. Point the CLI or MCP server at the same directory.

```powershell
$project = (Resolve-Path ".").Path
$env:XRACK_DEVTOOLS_PROJECT = $project
& $studio --project "$project/game.xrgame"
```

Here `$studio` is the path of the built Studio executable. In another shell,
set `$project` to the same root, then run the following commands.

```powershell
& $dev --workspace $project session list --json
& $dev --workspace $project session describe --session $id --json
& $dev --workspace $project studio selection --session $id --json
```

Use `$dev` for the `xrack-dev.exe` path and copy `$id` from the session
list. With several instances, choose the requested host by its kind, label,
process and capabilities. The client never falls back to the first window.
A new instance has a new ID and epoch. Treat all identifiers as opaque.

New sessions use a local named pipe on Windows and a private Unix socket on
Linux or macOS. The workspace-scoped registration lives under
`~/.xrack/devtools-v1`, outside project files. Discovery probes the host.
Each request is bound to its workspace and epoch. The local transport uses
bounded length-prefixed messages, a 64 KiB request limit and a 4 MiB reply
limit. Session IDs do not grant access. The trust boundary is the local OS
account. Protect this account and the client configuration. The transport
does not provide isolation from arbitrary code running as the same user.

On Unix, existing `XRACK_LIVE_PROJECT` sessions remain visible as `live-v1`.
Native compatibility reads use the original private `s` and `q` sockets.
They require a verified socket in the host temporary directory and a local
source matched by the returned source versions. Descriptors lacking this
binding are discovery-only. The native adapter sends no legacy input.
The [original VS Code and Node Live tools](editor.md#inspect-a-running-application)
retain their own protocol. A regular player without the development integration
does not gain a listener from installing the CLI.

### Read the running UI

Use `sessionId` for each call, or `--session` on the CLI. Pass the
`generation` from the UI tree when available. After a reload, fetch a new
tree. If a reload fails, `ui diagnostics` reports the issue while the
previous generation remains active.

| CLI | MCP tool | Behavior |
| --- | --- | --- |
| `session list` | `xrack_session_list` | Discover local candidates in this workspace |
| `session describe` | `xrack_session_describe` | Read identity and host capabilities |
| `ui tree` | `xrack_ui_tree` | Page through stable node keys and source sites |
| `ui spatial` | `xrack_ui_spatial` | List visible SceneView3D views. Pass a `viewport` key to read its object hierarchy and available world positions without enabling picking |
| `ui node` | `xrack_ui_node` | Inspect one exact `nodeKey` |
| `ui text` | `xrack_ui_text` | Inspect the focused or retained selection, composing range, formatting counts and a bounded page of text geometry |
| `ui diagnostics` | `xrack_ui_diagnostics` | Observe reload issues and applied source versions |
| `ui model-read` | `xrack_ui_model_read` | Read one public model by `nodeKey` and `property`. Reuse `generation` and `modelRevision` for later pages when present |
| `ui wait` | `xrack_ui_wait` | Wait for a scalar property or count. The time budget covers session lookup and polling. A late match is discarded and returns `matched=false`, `timedOut=true` |
| `ui calls` / `ui stack` | `xrack_ui_calls` / `xrack_ui_stack` | Recent handler calls and a retained parent chain |
| `ui recording` | `xrack_ui_recording` | Read an enabled action recording |
| `profile read` | `xrack_profile_read` | Inspect retained plan entries, updates, render samples and presentation records |
| `profile summary` | `xrack_profile_summary` | Summarize CPU samples and matched presentation timing in the active generation |

Use the exact `nodeKey` from `ui tree` to query an editor or `StyledText`. With a Live host, this read does not require input permission and does not focus a field, scroll, or activate inspector picking.

```powershell
& $dev --workspace $project ui text --session $id --node 'root/#notes' --limit 12 --json
```

The host must advertise `ui.text@1`. A model socket on its own cannot answer this request. The bridge rejects non-sequential item indices, a repeated continuation offset or a page with the wrong node, generation or snapshot token.

The equivalent MCP arguments are `sessionId`, `nodeKey` and optional `offset`, `limit`, `generation` and `snapshotId`. Pass `nextOffset` as the next offset, retaining both tokens. Restart if the host reports `CURSOR_STALE` or `REVISION_CONFLICT`. Each page contains up to 48 entries. The unit is an editable line, a table cell line, or a display fragment for `StyledText`. `layout.lines` counts visual rows separately. Coordinates are logical window pixels. Rectangles are x, y, width and height. Handle entries are x, y and radius. Cell indices and table depth are zero-based.

`selection` uses committed UTF-8 byte offsets and includes the anchor and caret as UTF-16 indices in `utf16`. `preeditRange` and `displayRange` use UTF-8 byte offsets into the display projection. Counts (including named targets), marks, coordinates and lengths are available without returning document strings, target names, URLs or picture bytes. Password fields and fields marked for current passwords, new passwords or one-time codes return `DENIED`. Unmounted or hidden controls may report `NOT_CAPTURED`.

To verify this path, build a Live host and both clients. The [end-to-end probe](../tests/tooling/check_live_text.py) launches a temporary copy of the AsyncDemo interface with fixed text, identifies its own session by process ID and compares a page and its continuation through both transports. It checks stale tokens, UTF-16 offsets, a named target, StyledText and denied fields. On Windows it uses a separate desktop. On Linux use a display with a graphics adapter or Xvfb with software Vulkan.

```sh
bazel build --config=fast-ui //examples/async_demo:async_demo_live //:xrack-dev //:xrack-mcp
python tests/tooling/check_live_text.py --bazel-bin "$(bazel info --config=fast-ui bazel-bin)"
```

Pin both `snapshotId` and `generation` while paging a UI or spatial tree.
Changing a dynamic list may invalidate the projection without reloading
the source. The spatial snapshot covers at most 512 retained objects
across visible views. A moving object may invalidate a page of positions.
Live source sites retain the interpreter's original one-based line and
column format. Language navigation uses its own zero-based UTF-16 positions.

Enable extra collection on the host before launch. `XRACK_PROFILE_UI=1`
enables profiling, `XRACK_RECORD_UI=1` enables recording and
`XRACK_DEBUG_VALUES=1` permits extra trace values. Public properties, model
rows, traces and screenshots can contain personal data. Only connect a
trusted client to a development instance with appropriate test data.
Profile filters narrow the plan. Timing samples still describe the window.
A missing presentation callback gives no evidence of display latency. GPU
feedback may concern a different frame. The summary retains those frame IDs
and leaves unsupported measurements absent.

To offer `xrack_ui_click` and `xrack_ui_fill`, launch the client with
`--allow-control` and the Live host with `XRACK_CONTROL_UI=1`. Both operations
require `sessionId`, `epoch`, `generation` and an unambiguous named `id`.
Fill also takes up to 2048 UTF-8 bytes of `text`. No arbitrary expressions,
OS input injection or desktop screenshots are exposed.

### Inspect and edit Studio

`xrack_studio_selection` and `xrack_scene_describe` read the Studio-owned
draft, including unsaved edits. Page with `documentId` and `expectedRevision`
to detect changes. `xrack_game_inspect` reads the current Play world. The
local view covers placement entities and distinguishes authored positions
from current ECS transforms. Pin `worldId` and `expectedTick` to detect a
changed world or playhead. An independent game host exposes only the last
acknowledged scene and live trees through Studio, including the active
inspector's field names when available. Reads do not change selection,
subscribe to other objects or write to the player's stdio. A pending command
can leave the acknowledged view behind the player.

The optional write path handles **one world-space translation of a local 3D
selection**. Enable `XRACK_DEVTOOLS_EDIT=1` on Studio and `--allow-edit` on
the client. Connected players remain read-only. Use one client throughout.

1. Call `xrack_studio_selection`. Keep the session epoch, `documentId`,
   `revision`, ordered `ids` and `selectionToken`. Check `editable`.
2. Call `xrack_scene_translate_preview` with the session, epoch, document,
   `expectedRevision`, token, IDs, `space` set to `world` and a three-number
   `delta`. The preview validates a separate candidate. A zero move creates
   no plan or history. One plan can be pending for up to 60 seconds.
3. The user reviews the move in Studio. `xrack_scene_plan_status` reads
   `pending`, `approved` or `rejected` for the plan. No tool grants approval.
4. Call `xrack_scene_apply` with `sessionId`, `epoch`, `planId`,
   `expectedRevision` and a fresh `operationKey`. Studio rechecks the
   document, selection, deadline and candidate, then commits that candidate
   as one history step. It does not save the file.
5. A missing or mismatched receipt leaves the edit outcome unknown.
   Call `xrack_transaction_status` with the same
   session, epoch and key. Repeating the same successful request and key
   returns the retained receipt. Reusing it with different arguments fails.
   Studio retains the last 64 successful receipts in memory. By default,
   MCP ownership lasts for that client process. CLI invocations share the local CLI identity.
   If a receipt is missing after a disconnect, inspect the scene before doing
   anything else.
6. To revert, call `xrack_scene_undo` with the original `transactionId`,
   current `documentId` and `expectedRevision`, session, epoch and a new
   operation key. Only that caller's current top edit can be undone.
   A newer user edit or divergent history stops the operation.

The corresponding CLI commands are `studio selection`, `scene describe`,
`game inspect`, `scene translate-preview`, `scene plan-status`, `scene apply`,
`transaction status` and `scene undo`. Use `--help` for their flags.
The CLI accepts comma-separated IDs and vectors such as `--delta=-1,0,0`.

For recovery across MCP restarts, add `--client-state /private/demo-client.json`
alongside `--allow-edit` **before the first preview**. Choose a new absolute file
in a private directory outside the workspace. The server creates it on first
use. Keep one file per trusted client and workspace. Never commit or share it.
Reusing it intentionally joins the same logical client. After reconnecting
to the same Studio session, query the original operation key. The file does
not preserve receipts across Studio restarts, change permissions or persist jobs.

## Register trusted tasks

Create a local JSON registry outside untrusted project data. Review the
executables, project and test inputs before passing `--tasks /absolute/path/tasks.json`
at startup. The server never searches the project for this file. The
workspace must match the bound canonical root. Executables use absolute paths.
Case inputs use relative paths inside the workspace. Remove unused cases and
runners. The following example assumes that every named input exists.

```json
{
  "workspace": "/work/demo",
  "compiler": "/tools/xrackc",
  "studio": "/tools/xrack-studio",
  "cases": {
    "ui": { "kind": "ui", "file": "smoke.xrtest" },
    "resources": { "kind": "resources", "entry": "ui/main.xr" },
    "audio": { "kind": "audio", "directory": "ui/audio" },
    "play": {
      "kind": "trial", "project": "game.xrgame",
      "input": "tests/walk.json", "inputScene": "arena"
    },
    "installed": {
      "kind": "release", "index": "cook", "installed": "dist/data",
      "previous": "previous-cook"
    }
  }
}
```

Use `xrack_test_list` to discover the registered case IDs and their allowed
operations. A client supplies a `caseId`, never a program or shell string.
Only relevant tools are advertised. The native CLI uses the same cases.

| CLI | MCP tool | Evidence |
| --- | --- | --- |
| `test list` | `xrack_test_list` | Case kinds, IDs and operation IDs |
| `test run` | `xrack_test_run` | Interpreter report for a registered `.xrtest` |
| `assets validate` | `xrack_assets_validate` | Compiler `--check` status and bounded diagnostic text for an XR entry, or stream decoding of regular WAV files directly in one directory. Playback through a device is untested |
| `game step` | `xrack_game_step` | Clean trial and verified replay for 1–160 fixed steps |
| `game replay` | `xrack_game_replay` | Registered input batches replayed in strict mode against a fresh world. Requires `input` |
| `scene snapshot` | `xrack_scene_snapshot` | PNG image from a registered Studio view. Only `play` accepts nonzero `ticks` |
| `project preflight` | `xrack_project_preflight` | Studio project checks and rehearsal report. Does not publish |
| `release verify` | `xrack_release_verify` | Compare installed data with a Cook index. An optional `previous` index gives a bounded change list. Publisher authenticity is outside this check |

```sh
xrack-dev --workspace /work/demo --tasks /tools/tasks.json test list --json
xrack-dev --workspace /work/demo --tasks /tools/tasks.json assets validate --case resources --json
xrack-dev --workspace /work/demo --tasks /tools/tasks.json game replay --case play --steps 30 --json
```

Use `"background": true` on MCP tasks to obtain a `jobId`. Poll
`xrack_job_status` or request cancellation with `xrack_job_cancel` in the
same server process. Read the final `state` and nested `result` or `error`.
The CLI waits for its worker. The server allows up to two concurrent workers
and retains up to 16 jobs. Reports expire five minutes after the worker
finishes, including reports that have never been read. Expired entries are
removed on the next job lookup or submission. Worker deadlines are
120 seconds. A worker uses a temporary
directory, a reduced environment and temporary profile paths. This reduces
interference with saves. It is **not a sandbox for hostile code**. Only run
trusted projects. Task output is bounded to 256 KiB per log or report.
A PNG up to 2 MiB appears as an image content block in MCP and as base64
inside the CLI JSON. Capturing a scene may need a graphics adapter.

## Results and recovery

CLI `--json` and MCP `structuredContent` use the same `op`, `requestId`,
`source`, `ok` and `data` or `error` envelope. A completed check can find
problems. Then `ok` is true, `data.passed` is false, CLI exits 1 and MCP
returns `isError=false`. Invocation failures use `isError=true` and include a
code, message, retry hint and details. Malformed JSON-RPC and unknown tools
produce protocol errors. Standard CLI exit codes follow.

| Exit | Meaning | Next step |
| --- | --- | --- |
| 0 | Success | Read the data |
| 1 | A completed check failed | Inspect the diagnostic or worker report |
| 2 | Invalid arguments | Check the schema or CLI help |
| 3 | Missing capability, input, capture or result limit | Discover sessions, enable collection or request a smaller page |
| 4 | Denied or awaiting approval | Respect a rejection. Check pending approvals in Studio |
| 5 | Busy or stale state | Read current state. Discard stale plans and cursor values |
| 6 | Cancelled, timed out or outcome unknown | Check the job or transaction before retrying |
| 7 | Provider failure | Inspect bounded diagnostics and runner configuration |

## Verify the adapters

```sh
bazel test //crates/xrack-devtools:devtools_test //crates/xrack-devtools:transports_test
bazel test //crates/xrack-devtools-bridge:bridge_test //crates/xrack-devtools:registered_test
bazel test //crates/xrack-game-editor:devtools_test //crates/xrack-game-editor:devtools_live_test
bazel test //crates/xrack-lsp/vscode:xrack_mcp_test //crates/xrack-lsp:xrack_lsp_test
```

The registered test uses real compiler and Studio workers in temporary
projects. The Studio tests launch both adapters, compare candidate changes,
recover a receipt across process restarts and hit-test the review controls
with compiled and Live UI implementations. The transport suite checks every
v1 tool against CLI help, its schemas and the required arguments. Unix-only
compatibility tests are separate from the native Windows transport tests.
