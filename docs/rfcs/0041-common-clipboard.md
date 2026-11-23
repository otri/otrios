<!-- SPDX-License-Identifier: Apache-2.0 -->
# RFC 0041: Common OTriOS clipboard and host adapters

Date: 2026-11-23. Status: **text-only implementation in progress; deployment and live acceptance pending**.
Companion to [RFC 0040: Draw editing tools](0040-draw-editor.md). This RFC owns
the common clipboard facility; Draw owns its object format and paste semantics.

## Intent and current boundary

Provide one clipboard interface for OTriOS apps: **one copied item with multiple
typed representations of the same content**. A drawing selection can offer
editable Draw data, a PNG and text together. A receiving app chooses the richest
representation it understands. Formats are alternatives, not separate copied
items or independently synchronized clipboard entries.

Current Web code calls the browser clipboard for app links and diagnostic text,
and routes plain-text paste into editing controls. Browser-native text fields
also provide platform editing behavior. The native Frame has no OS clipboard
integration. None of these paths implements a common OTriOS clipboard. See
[browser input](../../web/canvas/app.js),
[transfer adapter](../../web/canvas/app-transfers.mjs) and
[current native limitations](../TRANSFERS.md).

The first delivery provides a bounded, RAM-only clipboard shared across apps in
one running OTriOS client session, with host adapters where available. It does
not introduce cross-device synchronization, cross-tab/process coordination,
persistent clipboard history, a system daemon, account replication or a new
native Apple host. Frame can use the common in-session clipboard without an OS
clipboard. Clipboard contents never enter the app Merkle tree or shared session
state protocol merely because they were copied.

## Active text-only implementation

The proof of concept implements the common owner in the Rust client, outside
app mounts. Its public item is an ordered list of typed byte representations;
local generation and host completion remain owner metadata. The general owner
validates up to eight representations, 16 MiB each and 32 MiB combined. The active
app bridge admits only UTF-8 `text/plain`, capped at 64 KiB for Copy and 4 KiB at
the current editors' Paste destinations. No new dependency is needed.

Draw copies its draft selection/full draft or selected text objects. Brass Relay
copies the composer selection/full composer, with a separate Copy Latest action
for the latest received message. Paste opens/inserts in the Relay composer and
**never sends** a message. Draw paste creates an editable text object or inserts
in its active draft. Neither app publishes clipboard bytes by copying them.

Shared scene actions (`Clipboard::Copy`, `Paste`, `CopyLatestMessage`) resolve in
the common responder. Browser native text selection events also populate the
owner, excluding secret fields. Browser writes use `navigator.clipboard.writeText`
and acknowledge the captured generation. One device write may be in flight, with
only the newest pending replacement retained; teardown drops that replacement.
Denied writes retain the internal copy
with accurate feedback. Native Frame uses the same internal owner without an OS
clipboard adapter. The visible Paste OTriOS command uses the internal item;
explicit browser native Paste supplies device text through the normal input
path. No background device-clipboard read is added.

Account change, sign-out, access revocation and private-session teardown clear
the owner and pending host handoff. An already exported device copy has its own
lifetime. Restart/reload discards the RAM-only item. `application/vnd.otrios.draw+flex`
and `image/png`, custom browser formats, asynchronous host reads, clipboard
history, cross-tab/process sharing and cross-device synchronization are deferred.
The broader API sketches below describe those later capabilities.

## Ownership and lifetime

The common client runtime owns the current item outside any app mount. Navigating
from Draw to another app retains it. Each browser tab and native host instance
has its own clipboard owner. Ordinary app mount replacement or compatible UI
update must not silently clear that owner's item. A full process/page restart
discards it; persistence is not promised across runtime reloads.

Retain the item while switching Spaces within the same authenticated session so
explicit Copy/Paste can move content between destinations the user may edit.
Paste is a new destination operation with its own admission checks. Sign-out,
account change, session teardown or loss of source access clears the internal
item and cancels pending operations. Track provenance only for lifetime/access
invalidation; it does not confer authority to a receiving app. A read-only source
can copy content the viewer is admitted to read.

The OS clipboard has an independent lifetime. After the user explicitly exports
content there, OTriOS cannot promise to revoke it on sign-out or permission loss.
Do not clear unrelated OS clipboard content or claim that clearing the internal
item removes previously exported copies. Reading source data requires current
access; no periodic clipboard scanning, background export or automatic network
synchronization is added.

## Logical item and API

These are proposed contracts, not names of existing Rust exports:

| Record | Information |
| --- | --- |
| `ClipboardItem` | Interface version, local generation, ordered list of representations |
| `Representation` | Logical media type and immutable bounded bytes |
| Local provenance | Source account/access context for invalidation; retained by the owner, not trusted payload metadata |
| Host capabilities | Available read/write modes and representable types; a hint rather than a permission guarantee |
| Operation result | Request/generation identity, local outcome, host outcome and exact types transferred |

One item contains at most eight unique media types. Use normalized lowercase
type/subtype names; define exact accepted parameters in each format contract.
The initial supported identifiers use no parameters. Duplicate type entries,
invalid identifiers and empty representation lists reject the candidate. Every
representation is a complete snapshot of the same source selection or value;
app navigation cannot change it after Copy. Do not expose mutable byte buffers,
live app object references, file descriptors or authority-bearing URLs as a
generic substitute for payload bytes.

Proposed first-delivery limits are 16 MiB per representation, 32 MiB combined
payload bytes per item, 128 bytes per media-type identifier and one pending host
operation per client. Count all alternative representations toward the combined
cap. An old current item and one staged replacement may coexist, bounded at
64 MiB of payload storage; share immutable buffers through host handoff where
possible rather than adding unbounded copies. App-specific decoding limits
(for example Draw's total pixels) remain additional checks. Over-budget Copy
fails without replacing the previous internal item; never silently truncate it.

The common interface provides:

- **Write:** stage and validate a complete item, then atomically replace the
  internal item. Optionally request a host write as part of the same user action.
- **Offer types / read selected type:** expose only the metadata and bytes needed
  by the active paste responder during an explicit Paste interaction. The app
  chooses from its ordered supported types; there is no global preferred format.
- **Read from host:** import one bounded host item on explicit Paste, preserving
  supported representations as one coherent source snapshot.
- **Clear:** release the internal item, advance its generation and cancel pending
  work. It does not imply clearing the host clipboard.
- **Capabilities and completion:** report local availability, host modes and
  asynchronous results without giving an app ambient access to clipboard bytes.

Freeze exact versioned Rust types and browser/native bridge messages before C1
implementation. Reuse the repository's binary bridge conventions for metadata
where applicable and transfer opaque payload bytes without JSON number/byte-array
round trips. The clipboard container is independent of representation codecs:
`application/vnd.otrios.draw+flex` describes Draw bytes, not a requirement that
plain text or PNG acquire an additional FlexBuffers envelope.

## Copy completion and host failure

Validate/render all requested local representations before replacing the internal
item. A failed PNG export cannot leave an editable representation paired with an
old selection's PNG. Eagerly prepare representations for the first delivery;
deferred providers tied to a live app mount are out of scope.

Internal and host writes have distinct outcomes; there is no atomic transaction
spanning OTriOS and an OS clipboard. If the internal write succeeds but the host
write is denied, retain the copied item and report **“Copied in OTriOS; device
clipboard unavailable.”** If only PNG/text reached the host, report that reduced
fidelity and the exact available types. Do not report an OS copy as successful
when only the internal clipboard changed. If local staging fails, keep the old
item and do not begin a host write.

Serialize host operations and tag them with request IDs, clipboard generation
and account/session generation. A late result from an older operation cannot
replace a newer internal item, revive cleared bytes, update a different app's
paste target or report success in another account. Cancellation cannot promise
to retract an OS write already performed; stale completions are ignored locally.
Do not silently retry clipboard reads or writes after the initiating gesture.

## Paste source and responder routing

Route Copy/Paste through the shared first responder and current modal scope.
Focused text editing keeps normal text selection and platform editing behavior;
Draw canvas shortcuts must not intercept it. Apps declare Copy availability and
the paste types accepted at the focused destination. A background app cannot
enumerate or retrieve clipboard payloads. Host event adapters route native field
paste to the field rather than performing a second app paste.

When a host paste event supplies content, that event's item is the source; do
not mix it with representations from an older internal copy. A toolbar Paste
uses an explicit host read when supported. Without host read support, expose
**Paste from OTriOS** using the current internal item. When a host read is denied
or its formats are unsupported, explain that result and offer the internal
alternative if available; never silently substitute stale internal content for
the user's current device clipboard. Frame uses the internal source by default
and labels its clipboard scope in Help.

Negotiate types before transferring or decoding large payloads where the adapter
permits it. The receiving app defines format preference and handles decoding.
Unknown types can be skipped; a selected recognized but invalid payload reports
failure instead of quietly switching to a different representation. For Draw,
prefer its valid FlexBuffers format, then PNG, then text, subject to the text
wrapper rules in RFC 0040. Plain text uses UTF-8; binary formats are opaque to
the common owner. Do not execute clipboard content or fetch external resources
while probing types.

Capture the destination's responder, mount and draft revision before an async
read. Revalidate them and destination authorization before applying the paste.
Moving focus or opening a modal must not redirect an old request into the new
target. Copy changes no shared document state. Paste becomes the receiving app's
normal validated edit and history action; the clipboard service never writes
directly into an app document. Cut is deferred until its copy/delete completion
rules are explicitly specified.

## Representations and adapters

| Representation | Producer/consumer responsibility |
| --- | --- |
| `text/plain` | Shared text actions, links, diagnostics and app text; UTF-8 bytes |
| `image/png` | Apps that render or accept images; complete PNG bytes with app-specific pixel validation |
| `application/vnd.otrios.draw+flex` | Draw's versioned editable selection contract in RFC 0040 |
| Future app types | Explicit bounded codecs and preferences; no universal decoder or automatic format conversion |

The Web adapter translates logical types to the browser's supported clipboard
representations, performs IO from the active user gesture and reports actual
transferred formats. Capability detection cannot prove a later operation will
succeed. Preserve the internal rich item when the OS path supports fewer types.
Host bindings must not parse or reimplement Draw's FlexBuffers codec.

Native Frame initially reports internal clipboard support and no OS bridge.
Its common command interface and payload semantics match Web. A future host can
map media types to native pasteboard identifiers behind this interface without
changing Draw. This RFC does not add X11/Wayland clipboard services to the direct
Linux display host or create a macOS/iOS application.

Text wrappers are app-defined transport fallbacks, not a facility that converts
all binary clipboard content into `text/plain`. For Draw's explicit editable-text
fallback, the versioned base64 wrapper must also count against representation
and item budgets. Keep ordinary human-readable text available when that is the
chosen representation; do not silently replace a text-only user's copy with a
serialized drawing envelope.

## Implementation and compatibility

Public clipboard contracts belong in `crates/otrios-interfaces/` under Apache-2.0.
The owner, bounded storage, command routing, generation/lifetime checks and tests
belong in `crates/otrios-core/` under LGPL-3.0-only. Browser/native adapters expose
capabilities and transport opaque bytes; app code supplies its formats and edit
commands. Reuse shared first-responder routing rather than adding independent
browser and native command owners.

Move existing app-link copying and suitable text actions onto this interface
incrementally. Preserve their existing transfer validation and supported native
field editing. Diagnostics may remain host-owned text producers but should use
the common adapter where they participate in OTriOS clipboard operations. Do not
ship a separate Draw-only clipboard owner as a substitute for the common owner.

The interface/host bridge is versioned independently of individual formats.
This client-local facility alone does not change shared app-state wire bytes or
require a replicated clipboard subtree. Any accompanying shared wire changes
must bump the declared state protocol as usual. Preserve the stable release v1
hello, signed-release verification and compatible rollback. Do not send clipboard
bytes to the authority unless an app's explicit Paste requires its normal asset
staging/publication, or the user invokes an independently authorized transfer.

## Delivery and acceptance

Implement one active slice at a time. C1 is a dependency of Draw DE4; Draw's
earlier editing slices can proceed without clipboard activation.

| Slice | Deliverable | Focused acceptance |
| --- | --- | --- |
| C1: common owner | Bounded immutable multi-format item, shared commands, paste source/target identity, lifetime checks and internal clipboard | Copy and read multiple representations; replace atomically; reject duplicate types/oversized aggregate; retain item across app navigation; clear on account/access invalidation; reject stale completion and wrong responder; internal Frame Copy/Paste |
| C2: host bridge | Browser adapter, per-type outcomes, host Paste and existing text/link integration | User-initiated text round trip; rich item writes supported subsets; denied/unsupported host operation reports scope; external host paste never mixes stale internal bytes; focused text input pastes once; no clipboard data enters shared state merely on Copy |
| Draw DE4 | RFC 0040 format, PNG and text fallback through this owner | Editable Draw and PNG are alternatives for one selection; paste gets fresh identities and one undo step; navigating away and back preserves the internal item; Frame and browser fallback fidelity is accurately labeled |

Use one focused common-owner regression and short live journeys through the
changed commands, plus builds needed for Web/Frame. Record actual browser/OS
format support and physical Mac/iOS clipboard results; synthetic events cannot
qualify platform permission behavior. No new service, account integration or
cross-device clipboard is needed to meet these acceptance gates.
