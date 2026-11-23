<!-- SPDX-License-Identifier: Apache-2.0 -->
# Draw and common text clipboard — local acceptance, 2026-11-24

The feature branch implements RFC 0040's first editor profile and RFC 0041's
session-local clipboard, with **text/plain only** between Draw and Brass Relay.
This records local verification. **Public deployment, signed-release activation,
compatible rollback qualification and physical Frame/iPad acceptance are pending.**
The live authority and Frame remain on protocol v45. The candidate is v46, while
the independent opening release-control hello remains v1.

## Changed behavior

The common Rust client owns the clipboard outside app mounts. Shared typed scene
commands route Copy/Paste. Browser input imports explicit native text clipboard
events and attempts device writes, with separate internal/device outcomes. Frame
uses the same internal clipboard. Relay Paste changes its draft without sending;
Draw Paste produces editable text. Sign-out, account changes, revocation and
private teardown clear the internal owner and pending handoff.

Draw has Hand, Selection/box/move, Pen, Text and cancellable Erase; selected
properties, local dynamic-inverse Undo/Redo, zoom menus, help and scrolling narrow
panels use the same core on Web and Frame. The authority captures current property
values for opposite history operations and publishes a batch with its receipt
atomically. Live editor objects are bounded rather than evicted at capacity.
Legacy segment serialization remains canonical when new fields are absent.

[The active RFC profile](../rfcs/0040-draw-editor.md#active-proof-of-concept-delivery)
lists exact capacities and deferred UI details. Text currently paints above ink;
Shift-additive selection remains a follow-up. Mixed selections label differing
properties, select no individual value, and expose both text and ink controls.
Images,
vector/PNG clipboard and cross-device synchronization are outside this delivery.
Roboto glyph coverage remains the existing shared font's limitation: the test's
Japanese text round-trips as UTF-8 but is visibly rendered with fallback boxes.

## Commands and observed results

All Cargo commands used the existing Dashboard Rust 1.90 toolchain/environment;
no dependency or lockfile change was needed. Changed Rust files were formatted
with `rustfmt --edition 2024 --config skip_children=true`.

- `cargo test --locked -p otrios-core --features canvas --lib multi_representation_replacement -- --nocapture`: 1 passed; atomic typed replacement and lifetime generation.
- `cargo test --locked -p otrios-core --features canvas --lib editor_batches_capture -- --nocapture`: 1 passed; peer overwrite/restore, conflict atomicity, deletion/restore, stable painter order across slot reuse, Clear epoch fencing and save/load.
- `cargo test --locked -p otrios-core --features canvas --lib admitted_editor_text -- --nocapture`: 1 passed; bounded text/presence, all editor menus and keyboard scenes at 320×300, 400×800 and 1280×800, including zoom extremes.
- `cargo test --locked -p otrios-core --features canvas --lib completed_chunks_survive -- --nocapture`: 1 passed; camera and style/position edits reuse retained geometry, only an extended tail rebuilds.
- `cargo test --locked -p otrios-core --features canvas --test canvas common_text_clipboard_crosses -- --nocapture`: 1 passed; Unicode Relay → Draw → Relay, editable text, stale-epoch rejection, paste bounds, no sent message and teardown clearing.
- `cargo test --locked -p otrios-core --features canvas --test canvas shared_touch_tracing_syncs`: 1 passed during implementation; existing replication/local-camera/Clear coverage extended for the editor.
- `node --test scripts/test-dashboard-session.mjs scripts/test-text-input.mjs`: 36 passed; codec agreement, independent release control, native copy/paste ownership and multiline Enter/explicit submit. After the final bounded host-queue change, `node --test scripts/test-text-input.mjs`: 22 passed, including stalled-write replacement/teardown and device denial.
- `bash scripts/build-dashboard-web.sh`: locked release Web/Wasm build passed.
- `cargo build --locked -p otrios-dashboard --features canvas,server --bin canvas-server`: passed. An earlier invocation omitted `canvas` and failed its required-feature check; the corrected command passed.
- Existing Docker ARMv7 toolchain: `cargo build --release --locked -p otrios-dashboard --features direct,server,canvas --bin dashboard-direct --bin dashboard-monitoring --bin canvas-bundle --target armv7-unknown-linux-gnueabihf`: passed. Initial offline resolution lacked existing locked zune packages; allowing the build container to fetch those packages resolved it.

No broad preflight, complete core suite or physical-device performance campaign
ran. Existing dead-code warnings in chat/transfer code and the included app test
module remain. These checks establish local behavior and buildability, not Linux
IPC or live acceptance.

## Browser journey

A local `canvas-server` on `127.0.0.1:18994`, isolated headless Chromium profile
and real Web/Wasm client completed
[`scripts/probe-draw-clipboard-browser.mjs`](../../scripts/probe-draw-clipboard-browser.mjs).
It copied a multiline Unicode Relay composer into Draw, edited/copied it back,
and verified the resulting Relay draft with zero pending/sent messages. It also
drew a pen stroke, undid/redid it, canceled an erase with Escape, committed and
undid another erase, reset zoom and opened/closed the 400×800 properties sheet.
There were zero Runtime exceptions.

[Structured local result](draw-text-clipboard-2026-11-24/acceptance.json),
[desktop capture](draw-text-clipboard-2026-11-24/draw-desktop.png) and
[phone-size properties capture](draw-text-clipboard-2026-11-24/draw-phone-style.png)
are retained. This is Chromium mouse/keyboard automation and viewport resizing;
it does not establish physical touch/pressure, Safari or native Mali behavior.
The probe writes Draw objects and a Relay draft; public URLs require its explicit
`--allow-public-edits` flag. It never presses Send.

## Focused follow-up

All/None selection actions are available without modifiers. The existing
`shared_touch_tracing_syncs` integration now also box-selects an ink
stroke with text, changes and undoes their mixed colors, moves both through a
text hit, and verifies the authoritative translations and one-step move Undo.
The move inverse leaves both original colors intact. It passed after the final
core change. The scene-budget regression now includes the full 64-object mix
(32 text and 32 ink), preserving the 32-fragment limit with all editor panels.
It passed at the named viewport/zoom combinations above.

The expanded browser probe verifies Red, Thick, Pressure/speed and 50% opacity
through selected-object controls, applies Green to a mixed group, undoes back to
mixed values, performs box/move gestures and exercises all five zoom commands. Its group movement
is verified authoritatively by the core integration; the browser journey supplies
input/render integration evidence. Shared toggle metadata now exposes selected
tools/properties through HTML `aria-pressed`. An initial probe could not observe
selected state because these were ordinary HTML buttons; the corrected bridge
and rerun passed. A separate core regression confirms Help blocks direct Delete
shortcuts and Copy/Paste behind its modal barrier, while Close remains available.
The Web/Wasm and ARMv7 builds passed again with these changes. Physical iPad/Frame
input and rendering remain pending.

[Mixed selection capture](draw-text-clipboard-2026-11-24/draw-mixed-style.png)
shows the combined scrolling properties panel. The updated structured result
also records release-control v1 and the negotiated v46 state protocol.

The existing ARM64 Linux build container also completed:

```sh
cargo build --release --locked -p otrios-dashboard --features canvas,server \
  --bin canvas-server --bin dashboard-server --target aarch64-unknown-linux-gnu
```

A separate `dashboard-server` process bound only container loopback, recovered
its generated app catalog and returned HTTP 200 with `status: ok` on `/health`.
The [startup result](draw-text-clipboard-2026-11-24/linux-startup.json) is retained.
An initial single health request raced asynchronous app recovery and returned
503; waiting for that same process's readiness succeeded. The temporary process
and state were removed. This qualifies Linux binary startup with the local
fixture; it does not qualify a signed release, live deployment or Linux IPC.

## Deployment access blocker

The existing public authority is the OrbStack VM on SPD Studio 1. Its known SSH
endpoints (Tailscale 100.112.58.127 ports 22 and 24520, and studio1.local port 22)
refused connections from this machine. Frame's established SSH connection works,
but Frame is a subscriber, not the authority. The public signed manifest was
read and its signature verified with the existing publisher key; its active
release was `58c5729802b5b6c30c11112c2dbc667ea541e6b40ae2c5b11a70b276ca75f2a8`.
No code pointer, identity, trust root, service or public state was changed.

Deployment needs the established Studio access restored or another authorized
existing route. Before activation, build and verify the complete signed closure,
qualify a v46/extended-state-compatible rollback, then update authority and Frame
in the existing release workflow and run the focused public cross-app journey.
Retaining a v45 binary alone is insufficient rollback qualification after v46
editor state has been written. The active goal remains unfinished.

A fresh read of the live manifest again verified with the existing publisher key.
Although the older local store has matching update-contract identities for many
apps, 18 authority bundle files differ or are absent, including current Home,
Monitoring, Playground and Draw metadata/UI. Preparing the candidate from that
older store would fail to preserve the authoritative installed baseline. Signed
closure and rollback qualification therefore also await Studio access; matching
contract IDs alone are not evidence of identical installed bytes.
