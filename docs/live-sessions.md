# Multiplayer rooms and shared maps

The native runtime uses Tokio TCP sockets. The [transport](../crates/xrack-game/src/transport/mod.rs) performs bounded, nonblocking work when the host polls. No extra worker is created per player. Use a Tokio runtime with I/O and time enabled and keep it alive while clients or listeners exist.

Plain TCP remains available for trusted loopback tests. Use mutual TLS or an authenticated encrypted tunnel for remote sessions. With no account policy, a connected editor has write access to its selected scene. Use a dedicated project copy and restrict access to the listener.

## Mutual TLS

The [native transport](../crates/xrack-game/src/transport/tls.rs) accepts a host-local identity directory on both sides. Store a PEM trust bundle in `ca.pem`, the identity's leaf certificate followed by its chain in `cert.pem`, and the corresponding private key in `key.pem`. Provision separate server and client credentials. Keep identity directories outside any shared project. The server requires a client certificate using [rustls certificate verification](https://docs.rs/rustls/latest/rustls/server/struct.WebPkiClientVerifier.html). Its trust roots determine which clients may connect. Client verification uses the socket IP unless a DNS name is supplied.

```sh
bazel-bin/crates/xrack-game/room_server --listen 127.0.0.1:47030 --tls-dir /path/to/server
bazel-bin/examples/game-editor/editor --serve-project 127.0.0.1:47031 --project /path/to/project --tls-dir /path/to/server
bazel-bin/examples/game-editor/editor --join 127.0.0.1:47031 --tls-dir /path/to/client --server-name studio.example.org
```

In Rust, call `require_tls(Identity::load(server_dir)?)` on the host before polling. Use `RoomClient::connect_tls` or `Collaborator::connect_tls` on the client. The listener admits a session only after a successful handshake. Pending handshakes are bounded by the connection limit and a five-second timeout. With `--tls-dir` the listener uses TLS 1.3 only and offers no plaintext fallback. Certificate provisioning and revocation distribution remain deployment responsibilities.

The local integration test generates temporary identities with the host's OpenSSL executable. Run `bazel test //crates/xrack-game:secure_test` on a host with OpenSSL installed. It checks an accepted peer, a wrong server name, a client from another CA and a plaintext connection.

## Certificate-bound accounts

Use `--accounts /path/to/access.json` together with the server's `--tls-dir`. Without an account list, the original session-scoped identifiers remain in use. With a list, every accepted connection must complete mutual TLS and match a listed leaf certificate. Entries use relative paths under the policy directory. Do not put this directory in a published project.

```json
[
  {"id": 41, "role": "player", "certificate": "clients/a.pem"},
  {"id": 52, "role": "viewer", "certificate": "clients/b.pem"},
  {"id": 63, "role": "editor", "certificate": "clients/c.pem"}
]
```

[The policy loader](../crates/xrack-game/src/transport/accounts.rs) requires unique nonzero IDs and distinct certificates. Use a separate list per service to control read access. An unlisted identity or a second concurrent session using an active ID is refused. All listed accounts have read access, including the project asset catalog. Only `player` can submit simulation inputs and only `editor` can commit map edits. `viewer` has neither write capability. The server reloads accounts only at startup.

The motion server accepts `--resume-seconds 30` for certificate-bound accounts. Disconnecting removes queued input batches. The authority keeps the actor in the simulation until the grace deadline, and a returning account receives a fresh full state frame. After expiry the membership hook retires the actor. Set the interval to zero for immediate removal. This grace interval applies inside one running process. Use the optional directory below to persist a player component across processes.

Use `--region-size 64 --region-radius 1` to enable interest windows. Each tick the authority indexes network roots by integer region. An entity enters the peer projection within the selected radius and stays for one additional region of movement. Leaving sends a delta removal. Returning sends the current row under its original key. Children follow their root, while roots with no reported position are global. A spectator with no entity observes from the origin. Supply a custom `Regions` position function and projection hook for other policies. The region index is local to an authoritative host. It does not transfer ownership across server processes.

### Local process handoff

Run two hosts on separate ports with the same policy, trusted local state directory and component schema. Start each command in its own terminal.

```sh
bazel-bin/crates/xrack-game/room_server --listen 127.0.0.1:47030 --tls-dir /path/to/server --accounts /path/to/access.json --handoff-dir /path/to/private/players
bazel-bin/crates/xrack-game/room_server --listen 127.0.0.1:47032 --tls-dir /path/to/server --accounts /path/to/access.json --handoff-dir /path/to/private/players
```

Disconnect from the first host, then reconnect to the second with the same player certificate. An active lease prevents a concurrent login. Handoff disables the in-memory grace interval. The second host starts a new baseline and restores the last checkpoint. Queued inputs, other players and world time stay local. Observers acquire no player lease. Clients choose the destination explicitly.

Use [`Room::handoff::<T>(dir)`](../crates/xrack-game/src/network/room/mod.rs) after `require_tls` and `restrict`, before ticking. The membership callback must spawn a single entity with the account's `NetId` and component `T`. The [directory store](../crates/xrack-game/src/network/room/handoff/mod.rs) serializes the component into a versioned JSON record up to 1 MiB, increments the ownership epoch and replaces the checkpoint before publishing changed state. A bad account record rejects that login. A checkpoint write error fails the simulation step. Stop that room and correct the storage issue before restarting.

The standalone host stores only `Position`. Keep the directory private and preserve its lock files. Use one local filesystem with file locking and atomic rename. Changed components perform synchronous writes, so check tick latency before increasing the population. This mode covers single-machine process recovery. It has no distributed consensus, automatic routing or multi-player atomic snapshot.

### Network checkpoint coordinator

Use a dedicated server for ownership when hosts cannot share a local directory. Give the coordinator its own TLS identity, trusted room credentials and a private state directory. Map each room certificate to a unique nonzero ID with role `room` in the coordinator account policy. Each simulation host separately verifies its players using the same player ID mapping. Keep room service credentials separate from player credentials.

```sh
room=bazel-bin/crates/xrack-game/room_server
"$room" --coordinator --listen 127.0.0.1:47040 --tls-dir /keys/coordinator --accounts /keys/rooms.json --handoff-dir /private/state
"$room" --listen 127.0.0.1:47030 --tls-dir /keys/game --accounts /keys/players.json --upstream 127.0.0.1:47040 --room-identity /keys/east
"$room" --listen 127.0.0.1:47032 --tls-dir /keys/game --accounts /keys/players.json --upstream 127.0.0.1:47040 --room-identity /keys/west
```

Run each command separately. Use `--upstream-name` for DNS verification. Set the appropriate listening address and coordinator socket for a private deployment. The coordinator owns the state files. Clients reconnect to a destination host and get a fresh replication baseline. No room opens another host's files.

The Rust API is `Coordinator::<T>::bind` and `Room::remote_handoff::<T>`. Run the coordinator's `poll()` regularly. The synchronous room step requires a multithread Tokio runtime. It waits for the coordinator's acknowledgement before publishing and sends a heartbeat even with no state changes. A broken connection or five-second acknowledgement timeout stops replication. Restart the host after correcting the outage. The coordinator releases ownership on disconnect or ten seconds of inactivity. A lost acknowledgement can leave a newer durable checkpoint than the last observed client frame. The service uses one writer, with a 2 MiB batch limit and 1 MiB serialized record limit. Measure the network round trip and disk latency against the tick interval. The standalone configuration has one authority. For failover use the replicated mode below.

### Three-member checkpoint service

Use three independent servers for a fixed cluster. A member needs its own durable, initially empty directory. Never point two members at one data directory. Keep the same cluster ID, member numbers, player schema and room policies on every restart. Map each trusted room service certificate to a distinct `room` account. Keep the player credentials and service credentials separate. The following loopback example uses three member addresses. In a private deployment give each member its own host and certificate for that endpoint. Run the commands in separate processes.

```sh
room=bazel-bin/crates/xrack-game/room_server
"$room" --coordinator --cluster-id 72 --replica-id 1 --listen 127.0.0.1:47041 --handoff-dir /private/r1 --accounts /keys/rooms.json --tls-dir /keys/replica1
"$room" --coordinator --cluster-id 72 --replica-id 2 --listen 127.0.0.1:47042 --handoff-dir /private/r2 --accounts /keys/rooms.json --tls-dir /keys/replica2
"$room" --coordinator --cluster-id 72 --replica-id 3 --listen 127.0.0.1:47043 --handoff-dir /private/r3 --accounts /keys/rooms.json --tls-dir /keys/replica3
"$room" --listen 127.0.0.1:47030 --accounts /keys/players.json --tls-dir /keys/game --room-identity /keys/east --cluster-id 72 \
  --upstream 127.0.0.1:47041 --upstream 127.0.0.1:47042 --upstream 127.0.0.1:47043
"$room" --listen 127.0.0.1:47032 --accounts /keys/players.json --tls-dir /keys/game --room-identity /keys/west --cluster-id 72 \
  --upstream 127.0.0.1:47041 --upstream 127.0.0.1:47042 --upstream 127.0.0.1:47043
```

Use [`Replica::<T>::bind` and `Room::replicated_handoff::<T>`](../crates/xrack-game/src/network/room/handoff/remote/quorum.rs) with the same serialized ECS component on every host. Endpoints follow ordinal order. Each service handshake checks the configured cluster and ordinal. The directory records its own membership. A room acquires exclusive sessions on at least two members per player and reads the highest accepted revision. Before writing, it persists a higher ownership term on a majority without changing the previous values. The pair of ownership term and update number orders subsequent state. A replica rejects stale revisions. Every tick, including idle ticks, needs a majority acknowledgement before replication.

A returning replica catches up active players in a Tokio task. A final delta checks membership and ownership before admitting it to the live set. Inactive records reconcile on the next player claim. Inspect `Room::replica_status()` for connected members, repairs, confirmed ticks and terminal failure. On loss of majority the simulation stops publishing. Restart the failed room after two members are reachable. Preserve member storage across restarts. Simultaneous loss of multiple durable histories, automatic membership changes, Byzantine faults and atomic commits across multiple players are outside this protocol.

Use [`FailoverClient::<T>::connect_tls`](../crates/xrack-game/src/network/room/failover.rs) with an ordered list of room sockets, the player's identity, optional DNS name and a nonzero timeout. Drive `poll().await` regularly. After a transport failure or prolonged silence the client releases the old stream and tries alternate hosts. A `RoomUpdate::Reconnected` reports a validated full baseline for the original account. Reschedule future inputs against the new tick. Pending old inputs are discarded. If all addresses fail, state stays unavailable until a later poll succeeds. Hosts must agree on account IDs. The standalone example checkpoints position only. The simulation clock and unrelated world entities remain local.

## Authoritative simulation

```sh
bazel run --config=fast-ui //crates/xrack-game:room_server -- --listen 127.0.0.1:47030 --players 16 --hz 30
```

The standalone [motion room](../crates/xrack-game/room_server.rs) accepts two signed axes with components in the range −1 through 1. The authority simulates integer position steps. Run it for a bounded session with `--ticks 300`. It provides a reference deployment for a game-specific Rust host.

```rust
use xrack::game::network::room::{Position, RoomClient};

let mut peer = RoomClient::<Position>::connect(address).await?;
// Poll from the client's fixed update. Send each input tick only once.
peer.poll()?;
if let Some(frame) = peer.state() {
    let tick = frame.tick() + 3;
    peer.submit(tick, &[1_i16, 0])?;
}
```

Use [Room::bind](../crates/xrack-game/src/network/room/mod.rs) with your own `AuthoritativeServer<I, H>` and serializable state `S`. Call `Room::step` at the authoritative fixed frequency. Supply three hooks.

1. Assign or retire entities in the membership hook. Connection identities come from the server. The default host retires the previous entity on disconnect.
2. Check command semantics in the input hook. Duplicate, stale, excessively future and invalid commands leave the acceptance queue unchanged. Read `RoomClient::rejection` on the client.
3. Select each peer's visible entities and payloads in the projection hook. Supply the parent of any included child. Ensure one unique `NetId` per entity in the stream.

Each socket gets a complete baseline followed by reliable ordered deltas. Frame sizes and pending writes are bounded. A slow or malformed peer can be disconnected. Reconnecting always starts a new baseline. Without a configured certificate policy, the host assigns a fresh identity. The simple motion room supports opt-in reconnection. Prediction UI, matchmaking and NAT traversal are application concerns.

### Bounded motion history

For the optional motion stream, `Inbox::set_history(2..=32)` selects how many accepted poses to retain per ID. The default is two. The receiver interpolates between the two samples bracketing a delayed render tick and limits prediction to the requested lookahead. An older packet cannot rewind the authoritative track. Call `reset_stream(new_stream)` after switching reliable baselines, using a new stream ID to reject delayed packets from the previous session.

`Outbox::drain_packets(max_bytes, count)` removes up to `count` complete datagrams in priority order. It sorts the pending set once per batch. Use `send` for a fallible socket write that must keep updates queued on failure.

### Broadcast and room measurements

`Room::step` accepts a peer-specific projection for private data and visibility. `Room::step_broadcast` accepts a projection without a peer ID. Use it only for data every client may see. Without interest regions a broadcast captures once and reuses the encoded delta for peers that share the same immutable previous frame. New connections receive a full snapshot. On transition from personalized frames the server retains separate delta bases until the recipients converge. Regional filtering always performs individual projections.

`room.replication_stats()` exposes the most recent successful tick, captures, encodes, full and delta sends, aggregate snapshot payload bytes and queued application bytes. `room.flush_outbound()` can advance pending writes between simulation ticks. The host owns the simulation clock. Socket readiness is sampled one poll at a time under the listener's explicit accept, command and byte limits.

```sh
out="$(mktemp -d)"
bazel run --config=fast-ui //crates/xrack-game:room_bench -- --clients 256 --ticks 1800 --csv "$out/room.csv"
```

This loopback check opens real TCP clients, submits motion for every player each tick, drains the clients and verifies every final replicated position. Server time covers the authoritative step. Round time includes client submission, polling and decoding in the same process. The run is unpaced and excludes TLS, WAN latency and checkpoint replication. Use the separate secure tests for authenticated failover.

### Dedicated process verification

Run these commands in two terminals. Use an otherwise empty motion room with global replication. The benchmark admits half the clients at the start, adds the others halfway through and compares every participant's replicated position after each group of commands. On anonymous loopback it also disconnects and replaces one of the initial clients when at least two were present.

```sh
bazel build --config=fast-ui //crates/xrack-game:room_server //crates/xrack-game:room_bench
bazel-bin/crates/xrack-game/room_server --listen 127.0.0.1:47030 --players 16 --hz 60
```

```sh
bazel-bin/crates/xrack-game/room_bench --connect 127.0.0.1:47030 --clients 16 --ticks 48 --csv "$work/external.csv"
```

For a separate machine, run the authenticated server above and supply `--identities DIR` to the benchmark. Each client loads a distinct identity from a numbered directory starting at `DIR/0`. Use `--server-name` when the server certificate requires a DNS name. Only anonymous loopback exercises replacement. Authenticated reconnection is tested separately. The confirmation time includes eight steps of input lead, processing up to eight commands and waiting for all replicas. Use the local proxy benchmark to inject delay or jitter.

### Verify a two-room deployment

Use two motion servers configured with the same checkpoint cluster and player access list. Supply a dedicated test account under `$identities/0`. The following command sends confirmed movements to the first room, migrates the client, moves back and migrates again. It checks identity and position against each new server baseline and refuses an unexpected reconnection during the run.

```sh
bazel-bin/crates/xrack-game/room_bench --connect "$east" --handoff-to "$west" \
    --identities "$identities" --clients 1 --ticks 8 --csv "$work/handoff.csv"
```

For multiple players set `--clients N` and provide separate identities under numbered directories `0` through `N-1`. Use `--round-trips 3` to migrate every client six times. Dedicated accounts move concurrently. The benchmark verifies each server baseline and reports the median, 95th percentile and maximum migration time across all players. The CSV records the client, round, leg, both server clocks and confirmed position. Use an even number of steps per round. Each room processes half. The command moves the test account and restores its initial position on a successful run. A failed run may leave the account at its last confirmed location. The CSV reports both clocks and handoff duration in microseconds. For an isolated local rehearsal, run `bazel test --config=fast-ui --test_arg=--nocapture //crates/xrack-game:secure_test`. The process fixture generates temporary identities, starts three checkpoint replicas and two rooms, performs the round trip, stops one replica, terminates the active room and checks the next accepted movement after failover.

### Planned room migration and delayed links

Configure `RoomRoutes::new(regions, margin)` with non-overlapping `RoomRegion` rectangles in the same integer XZ coordinates as the authority. Lower bounds are inclusive and upper bounds exclusive. A nonnegative margin retains the current room across small movements near a border. After polling, call `client.route(&routes, |position| position.0).await?` for a `FailoverClient<Position>`. It uses the last confirmed position for the authenticated account. A destination must be present in the original TLS endpoint list. For an explicit transfer use `client.migrate(destination).await?`.

The source and destination must share a checkpoint service. Migration closes the previous socket, waits for a new authenticated baseline, validates the account and returns `RoomUpdate::Reconnected`. Transient lease conflicts retry within the configured timeout. A failed transfer leaves the client disconnected so normal failover can run on the next poll. The application must reschedule future inputs against the new tick. No pending inputs are replayed.

```sh
out="$(mktemp -d)"
bazel run --config=fast-ui //crates/xrack-game:room_bench -- --clients 32 --ticks 96 --latency-ms 18 --jitter-ms 12 --csv "$out/delayed.csv"
```

The proxy delays TCP blocks independently in each direction and preserves their order. Jitter is deterministic within each received stream of blocks. The benchmark runs unpaced, with inputs submitted four ticks ahead. The reported round duration includes overlapped work and is not a measurement of network round-trip time. The separate `//crates/xrack-game:secure_test` exercises planned migration in both directions, certificate-bound identities, a replica outage and unplanned failover.

## Shared map editor

Create a project in a new writable directory. If you already have a map, use its path in the next step.

```sh
bazel run --config=fast-ui //examples/game-editor:editor -- --new /tmp/my-studio --template empty
bazel run --config=fast-ui //examples/game-editor:editor -- --serve-map 127.0.0.1:47031 --map /tmp/my-studio/scene.xrscene
```

Start two editor processes in separate terminals. If using Bazel, first run `bazel build --config=fast-ui //examples/game-editor:editor`. Run the compiled executable from the repository directory.

```sh
bazel-bin/examples/game-editor/editor --join 127.0.0.1:47031 --map /tmp/client-a.xrscene
bazel-bin/examples/game-editor/editor --join 127.0.0.1:47031 --map /tmp/client-b.xrscene
```

Client `--map` specifies an optional **new local backup path**. Omit it for a generated path in your home directory. The server owns the shared map. Use the same model files on each client via `--asset`. A standalone map session transfers only the map. For automatic model distribution use project mode below.

- The toolbar shows the acknowledged revision and local synchronization state. Accepted edits are written to the server's map before broadcast. **Save local copy** keeps a separate local copy. Wait for the acknowledged revision before closing the client.
- The [server](../crates/xrack-game/src/collaboration/mod.rs) retains the last sixteen revisions. Edits to independent positions or distinct components on a common layout can merge. Concurrent changes to the same position or component, incompatible topology, expired history, and external server-file edits can be rejected.
- A conflict freezes automatic publication and preserves the local draft. **Accept remote** first saves the local revision to a fresh conflict file and then takes the server document. Remote replacements reset local undo history. This prevents a local undo from silently undoing another author's work.
- Play uses a private world. Synchronization resumes when the editor returns to the map. A disconnected editor can still save a local copy. Rejoin explicitly for a new session.
- Each client has one edit in flight. The protocol exchanges bounded native scene snapshots with local transforms and point placements. Use it for small teams. The editor samples cursor positions at 15 Hz and projects remote cursors into the local view. Each room maintains its own participants, revisions and conflicts. There is no document-wide lock or CRDT.

The [engine tests](../crates/xrack-game/src/network/room/mod.rs) exercise loopback TCP, input validation, reconnects and ordered state. The [editor tests](../examples/game-editor/studio_test.rs) mount two editor components, move an object, wait for acknowledgement and reopen the persisted document.

## Shared projects

Build the editor, then run one authority and a client per terminal. The server publishes every scene in the validated catalog. Supply an existing project path or create one with `--new`.

```sh
bazel-bin/examples/game-editor/editor --new /tmp/team-source --template arena
bazel-bin/examples/game-editor/editor --project /tmp/team-source --serve-project 127.0.0.1:47031
bazel-bin/examples/game-editor/editor --join 127.0.0.1:47031 --scene arena
bazel-bin/examples/game-editor/editor --join 127.0.0.1:47031 --scene scene
```

Omit `--scene` to choose the project's entry scene. Join the same scene twice to see cursor markers and collaborative edits. Scene selection is fixed for a connection. Rejoin to switch scenes. Each level writes to its own .xrscene file.

At startup, [the editor host](../crates/xrack-game-editor/src/desktop/online.rs) validates all scenes and snapshots declared, actually used asset inputs under `assets/`. Every connected project client receives the project assets across all scenes. The total cap is 128 MiB with at most 4,096 files including the manifest. A standalone map server still uses client-provided models.

### Live incremental asset publication

Edit a model, texture, material or `assets.json` on the host. A Tokio worker checks modification times and lengths at roughly 300 ms intervals. It reimports staged files, checks path containment and ensures the source is stable. The server validates all active documents against the candidate asset list before advancing the asset generation. A bad edit leaves the last published generation in use. Use a new modification timestamp when replacing a file with the same length.

The [version 2 asset catalog](../crates/xrack-game/src/collaboration/project/mod.rs) includes SHA-256 digests for 256 KiB blocks. New subscribers finish the pinned bootstrap version and then receive current metadata. Existing clients reuse unchanged files and matching blocks, even across renames. Only missing blocks are requested. Payloads carry a generation, and the receiving client checks the expected length and digest before publication. A newer manifest supersedes unfinished work. Removed files disappear when the new set is complete. Protocol v2 requires updated editor clients.

The editor imports a new local temporary directory on a worker and swaps validated models on the owner thread. Network transfer is incremental. For a changed publication the client compares the new manifest and immutable input bytes with its last accepted revision. Only affected models and textures are decoded on the worker, including every asset that refers to a changed sidecar. Unchanged resources keep their existing handles. Failure leaves the previously published models and textures intact. The temporary file tree is still staged as a complete set. `asset_generation()` and `asset_delta_bytes()` report the received generation and post-bootstrap payload bytes. These are independent of the scene edit revision. The host is the only publisher. By default, it accepts asset changes from its own project directory.

### Optional editor uploads

Enable uploads explicitly for a project using mutual TLS and an account list. Only a listed `editor` may submit a replacement. A `viewer` may download. Use a dedicated server project copy with no other writers during an upload.

```sh
editor=bazel-bin/examples/game-editor/editor
"$editor" --serve-project 127.0.0.1:47031 --project /path/to/project --tls-dir /path/to/server --accounts /path/to/editors.json --allow-uploads
```

Run the following commands in a client terminal, with the same `editor` variable set. A certificate has one active session on the service. Close any other client using that account. The download creates a new file. Edit the working copy in your model tool before the last command.

```sh
"$editor" --join 127.0.0.1:47031 --tls-dir /path/to/editor --fetch-asset assets/prism.gltf --asset-file original.gltf
cp -n original.gltf working.gltf
"$editor" --join 127.0.0.1:47031 --tls-dir /path/to/editor --push-asset assets/prism.gltf --asset-file working.gltf --base-file original.gltf
```

Each command performs the regular project bootstrap. The return path carries the base generation, numerical file index, new length, digest and changed 256 KiB blocks. A single edit must fit a 2 MiB + 64 byte packet including metadata. Large existing files can receive small deltas. The authority stages one replacement at a time. It refuses additions, deletion, manifest changes, stale versions, invalid digests and invalid model imports. Use the host workflow for larger updates or changed dependencies. Keep your local draft on rejection and fetch a fresh base before merging.

[The upload protocol](../crates/xrack-game/src/collaboration/project/upload.rs) exposes `Collaborator::push_asset`, `sync` and `take_asset_result`. The host's `allow_uploads` hook prepares a candidate on Tokio's blocking pool. The [editor authority](../crates/xrack-game-editor/src/desktop/online.rs) reimports the staged project and verifies disk contents before replacing a single file. It publishes the next catalog after commit. A socket failure can leave a sender uncertain of the result. Fetch the resource again before retrying.

### Resolve independently edited blocks

On a rejected stale edit, preserve the original base and local draft. Supply `--merge-blocks` with the same `--push-asset` command to compare both against the latest server file. The [three-way merge](../crates/xrack-game/src/collaboration/project/upload.rs) accepts identical edits and disjoint 256 KiB blocks when the two changes preserve length. Overlapping edits report the block and byte offset. The client preserves both local files. A new remote edit while the candidate is being validated still rejects the transaction. This operates on bytes. Inspect the merged content before use when different blocks have semantic dependencies.

### Delayed authenticated migration

Add `--latency-ms 8 --jitter-ms 4` to a `room_bench --handoff-to` trial. Two loopback relays delay TCP blocks independently in each direction. TLS remains end to end and the benchmark still checks the confirmed position and account after every transfer. For destinations on different IP addresses, pass a shared certificate name with `--server-name`. The delays model stream delivery and scheduling, without simulating packet loss or network congestion.

Studio reserves the distinct cells of the selected objects together. `Collaborator::reserve_cells` replaces up to 64 cells in one 60-second lease. The server checks every cell and keeps the old lease if any part of a request conflicts. An empty selection releases it. Inspect `reserved_cells()` after synchronization to see the authoritative ownership.

The cell lease response is separate from document conflict resolution. `cell_lease_status()` reports Pending until the ordered acknowledgements arrive. A denial reports Occupied, Outside or ReadOnly. Inspect `reserved_cells()` for the retained set after denial. A release reports Idle and a server timeout reports Expired. The Layers panel displays the result and the number of cells still held. Use a matching client and server for these acknowledgements.

## Pace a room independently of its clients

The default loopback benchmark waits for each replica before stepping again.
Use `--paced-hz` to drive the authority on a wall clock. Clients run in
separate Tokio tasks in groups of up to 32. The delay proxy queues bounded
TCP blocks with individual delivery deadlines and preserves byte order.

~~~sh
bazel run --config=fast-ui //crates/xrack-game:room_bench -- \
  --paced-hz 60 --clients 256 --ticks 600 --latency-ms 35 --jitter-ms 18 \
  --csv "$work/paced.csv"
~~~

The harness sends one movement per client per input tick. By default it
rounds the maximum one-way delay up to whole steps and adds five steps of
lead. Override this with `--lead-ticks` in the server window of 1 to 120.
The authority runs an additional `lead_ticks - 1` drain steps. A rejected
input, early disconnect, backlog overflow or mismatched final state fails
the run. A complete run compares every client with every authoritative
actor. Only complete ordered updates can reuse the validated hierarchy.
New IDs, removed actors, duplicates and reparenting go through the full
structural checks before a delta can update a replica.

| CSV column | Interpretation |
| --- | --- |
| `start_late_us` | Delay relative to the target wall-clock tick |
| `server_us` | Time in the authoritative simulation and broadcast step |
| `slowest_lag_ticks` | Difference between server tick and the oldest observed replica |
| `all_confirmed_us` | Time from step start until the harness observed every client at or past that tick |
| `payload_bytes` | Sum of encoded state payloads sent to all peers |
| `queued_bytes` | Outstanding application write queues |

The summary's `missed` counter records steps finishing after the next
deadline. The confirmation interval includes client decode and polling.
Loopback results do not characterize a public network.

The dedicated `--connect` trial also accepts `--latency-ms` and
`--jitter-ms`. It keeps the server's own tick rate, admits more clients
midway and checks rejoining. A local delay proxy forwards TLS unchanged.
Certificate verification continues to use the supplied server name or the
original address.
