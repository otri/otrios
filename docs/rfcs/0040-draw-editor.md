<!-- SPDX-License-Identifier: Apache-2.0 -->
# RFC 0040: Draw editing tools and shared objects

Date: 2026-11-23. Status: **implementation in progress; deployment and live acceptance pending**. Builds on [RFC 0039](0039-shared-drawing.md), the
[Draw app](../../apps/touch-trace/README.md), the
[shared shell](../experiments/shared-shell-2026-11-22.md) and
[retained drawing renderer](../experiments/retained-drawing-2026-11-23.md).
The [common clipboard proposal](0041-common-clipboard.md) supplies the shared
owner and host adapters used by this RFC's clipboard slice.

## Intent and scope

Turn Draw's shared ink surface into a small drawing editor with Excalidraw-like
interactions. Keep one shared implementation for Web and native Frame, local
cameras, Space-owned durable content, and the existing signed release lifecycle.
The user supplied the visual references below; they describe interaction and
control grouping. Use OTriOS's [Light/Dark design language](../../DESIGN.md) and
admitted fonts for the actual controls. No Excalidraw code or file compatibility
is required.

The requested scope is:

- Contextual helper text; Move Canvas, Selection, Pen, Text and Erase tools.
- Click selection of strokes/text/objects, box selection and moving a selection.
- Copy/paste with editable vector data and a PNG representation, including PNG
  paste as an image object.
- A canvas scale indicator opening Zoom In, Zoom Out, Zoom to Fit, Zoom to
  Selection and Reset Zoom.
- Undo/Redo, and object erasing with a cancellable 50%-opacity preview.
- Pen color, stroke width, pressure or velocity variation, and opacity.
- Text color, S/M/L/XL font size, Left/Center/Right alignment and opacity.
- Help in the bottom-right corner; tool options integrated into the
  `OTriOS > Draw` header area.

The reference toolbar also depicts shapes, arrows, a line tool, notes, a lock and
a library/menu. Those tools are outside this scope. Stroke selection includes
existing freehand lines; it does not require a separate straight-line tool.
Resize/rotation handles, grouping, layers UI, rich text, arbitrary fonts, SVG
import, image editing, Excalidraw import/export and an unbounded document are
later work. Plain text paste is included as a useful Text-tool input.

## Active proof-of-concept delivery

The active delivery combines this editor with RFC 0041. Clipboard support is
**plain text only**, between Draw and Brass Relay in one running client. Drawing
FlexBuffers, PNG export/paste, image objects and cross-device clipboard are
future work; the richer contracts below reserve their design without making
those formats part of this milestone.

The first implementation keeps the existing `Stroke` identity and points,
adding optional position, style, variable-width samples, text and tombstone
fields. Missing fields preserve the old canonical encoding. An editor stroke is
one logical object, committed on release; renderer chunks remain internal GPU
resources. Existing append-only segment writers are fenced by the drawing epoch.
Editor Clear deletes the current objects and advances that epoch in one batch;
Undo restores with another fresh epoch, never reviving obsolete append traffic.

Ordinary edits compare the captured property value (or complete object SHA-256
for erase) at authority admission. Undo/Redo intentionally omit that precondition
and capture the value actually overwritten as the opposite operation's inverse.
The authority publishes the complete batch and its receipt together. A conflict
publishes no partial object changes. History is local, limited to 32 actions and
4 MiB combined inverse data. Trimming history leaves the shared document intact.
A property inverse never recreates a deleted object.

In v47 the head records up to 254 deleted identities and their painter order.
Live leaves can be reused immediately. A restore allocates any free leaf and
returns to its previous painter position. When deletion records fill, earlier
records expire in painter order, preserving the current batch's inverse. Expired
restores fail explicitly. The first write converts legacy ring order and v46
deleted leaves without replacing live object IDs. The signed app's legacy
`max_segments` field remains 64 for UI compatibility.

One atomic publication allows 256 Merkle edits. Reserving the head and writer
receipt leaves 254 object leaves, so a full-board Clear fits the edit count.
Drawing commands use the 512 KiB state envelope in both directions. Individual
object leaves and inverse receipts must each fit a 64 KiB register. Large edits
can therefore fail before reaching the object count. Rejection leaves the
drawing unchanged. The independent pending queue holds up to 65 commands.

The implementation is bounded to 254 live objects, 12,288 total points, 256 GPU
chunks and 4 KiB per text object. Text additionally admits at most **32 line
fragments** across the drawing (conservative 237-byte fragments, including empty
lines), keeping the combined editor beneath the existing 512-node scene limit.
A candidate exceeding a limit is rejected without truncation. A single outline
surrounds the selection. While text or editor panels are present, at most 16
peer viewport overlays are painted; the presence transport retains its existing
64-peer limit. These are renderer constraints, not paging controls.

The initial text presentation is an annotation layer above ink. Ink objects
retain stable painter order across edits, delete/restore and slot reuse. A single
interleaved painter stack for text and ink and Shift-additive selection remain
follow-ups. Selection actions provide Select All and Clear Selection without
modifiers. Property controls label each differing property as mixed and leave
its choices unselected. A chosen value applies to every applicable selected object; mixed
ink/text selections expose both stroke and text properties. They preserve
separate defaults for new objects.
The toolbar occupies the first navigation row whenever the measured breadcrumb,
account controls and six 48-unit tool targets fit; otherwise it uses a second
row. Camera Fit reserves the resulting helper/action bounds.
Properties open explicitly through Style; the narrow sheet and Help/Zoom menus
scroll with a pinned close control.

Browser pens provide PointerEvent pressure; Frame and other inputs use velocity
variation. The admitted Roboto profile preserves UTF-8 text but displays fallback glyphs
for characters outside its coverage; no new script shaping/font fallback engine
is added. Physical iPad pressure, Safari direct-touch behavior and Frame
performance require device acceptance. No such result is implied by compilation
or by headless Chromium checks. State protocol is v47; release-control opening
hello remains v1. Deployment must update the authority and clients together and
qualify a rollback capable of reading the extended object fields.

## User-supplied references

These PNGs are unchanged copies of the user's reference screenshots, supplied
for this proposal; they are not OTriOS implementation captures. Their original
third-party UI appearance is not covered by the repository's original-code
license declaration.

| Reference | Use in Draw |
| --- | --- |
| [Toolbar](assets/0040-draw-editor/toolbar.png) | Icon buttons, selected-tool treatment and shortcut hints; only the scoped tools |
| [Helper text](assets/0040-draw-editor/helper-text.png) | Quiet contextual instruction below the header |
| [Zoom menu](assets/0040-draw-editor/zoom-menu.png) | Scale trigger, all five zoom actions and adjacent Undo/Redo |
| [Uniform pen](assets/0040-draw-editor/pen-uniform.png) | Color swatches, width, pressure choice and opacity |
| [Pressure pen](assets/0040-draw-editor/pen-pressure.png) | Selected variable-width mode and color state |

The screenshots show Background controls. Filled shapes and a pen background
picker are excluded: freehand ink has stroke color and opacity. PNG export has
a transparent background. The two pen references represent the same properties
panel with different selections, not separate tools.

## Existing foundation and required changes

RFC 0039 supplies independent cameras, a square world grid, shared stroke
replication, durable app state, scoped viewport presence and retained GPU chunks.
The current drawing document is a bounded ring of 64 append-only segments, each
with at most 192 points. Only its owning writer can append to a segment; Clear
changes the drawing epoch. Old segments are evicted when the ring fills. These
contracts cannot express moving someone else's stroke, text, reversible deletion
or undo of a complete long stroke.

This RFC proposes editable logical objects and bounded property edit batches
inside that same app document. It does not add a general transaction engine,
another service, a second WebSocket or another authority. Keep the existing
`touch-trace` app identity, `/draw` route, selected Space, collection and data
identity. Camera, selection, tool defaults, drafts and undo stacks are local.
Do not store them in the shared Merkle tree.

## Workspace and command placement

Keep the global breadcrumb and account access visible. On a wide viewport, the
header area can hold the tool group alongside `OTriOS > Draw`. On a narrow
viewport, wrap the same group into a second header row; do not scale the controls
down with the drawing. This is a Draw-specific extension of DESIGN.md's separate
app-toolbar layout, not a change to other apps' headers. Reserve the header's
actual bounds from the drawing area so Fit and selection centering do not place
content underneath it.

Tool order is Move Canvas, Selection, Pen, Text, Erase. Start in Pen to retain
the current draw-on-touch behavior. Tools stay selected until changed. Put
Copy/Paste in the Selection actions, with keyboard shortcuts where available.
Keep the scale trigger and Undo/Redo at bottom left, Help at bottom right.
Breadcrumb navigation replaces the drawing's separate Exit button. Keep existing
Clear accessible as a labeled secondary action, away from frequent tool taps;
Clear becomes one undoable drawing edit rather than silently retiring history.

Show Pen or Text properties in a compact side panel when that tool is active.
With a selection, show the properties supported by its object types and an
explicit mixed state for differing values. Editing a mixed property's control
sets that property on every applicable selected object. Changing properties with
no selection changes the next object's local defaults. Selection does not
silently overwrite those defaults.

On phones, use a dismissible properties sheet with a scrollable body. Lists and
help scroll rather than page. Keep every tool and menu command reachable at
320 CSS pixels wide, in landscape and with the software keyboard open. Use
48-unit effective touch targets. Menus close on outside activation or Escape;
the dismissing pointer must not also draw or delete an object. Restore focus to
the opener. Modal sheets retain their input barrier. Decorative helper text,
selection outlines and viewport presence explicitly pass input through.

## Tools and gestures

### Move Canvas and camera controls

Move Canvas drags the local camera with a mouse, stylus or one finger. In any
tool, middle/right mouse drag or holding Space temporarily pans; releasing Space
restores the selected tool. Two direct-touch contacts pan and pinch in any tool.
Adding the second touch cancels the uncommitted single-pointer edit before
starting the camera gesture. Lifting back to one finger cannot resume drawing,
selection movement or erasing until all contacts have lifted.

Preserve current Safari direct-touch ownership, chronological sample batching,
pinch anchoring and the authenticated Developer Mode wheel Pan/Zoom preference.
Do not let app pinch also trigger browser navigation or apply a second zoom.
Header and property controls are not drawing contacts. Pen pressure cannot
be inferred from a second finger.

The scale indicator shows the camera's existing relative zoom (100% is the
initial reference fit), rounded for display only. It is independent of backing
pixel ratio and OS/browser magnification. The initial reference remains
1280×800; viewport changes retain local center and relative magnification.

| Command | Proposed behavior | Shortcut outside a text editor |
| --- | --- | --- |
| Zoom In | Multiply zoom by 1.25 around the usable canvas center | Cmd/Ctrl + `+` or `=` |
| Zoom Out | Divide zoom by 1.25 around the usable canvas center | Cmd/Ctrl + `-` |
| Zoom to Fit | Fit all visible objects, including text/image bounds, with 32 units of screen padding | Shift+1 |
| Zoom to Selection | Fit selected visible objects with the same padding; disabled without selection | Shift+2 |
| Reset Zoom | Set zoom to 100%, preserving the current world center | Shift+0 |

Retain the current zoom bounds of 1/1024 through 32. Fit uses the unobscured
canvas area and handles a single point or a zero-size bound without division by
zero. Fit on an empty drawing restores the initial reference center and zoom.
Reset Zoom is deliberately different: it restores magnification without moving
to another part of the drawing. Camera actions never enter Undo/Redo.

### Selection

Click a visible stroke, text block or PNG object to select the topmost hit object.
Hit-test stroke segments using their visible width plus a screen-space tolerance
(initially six logical screen units); do not select empty areas of a stroke's
bounding box. Text uses its laid-out block bounds; images use their rectangles.
For completely transparent objects, retain a bounds-based selection target so
they remain recoverable. Selection and its outline remain local.

Click empty canvas to clear selection. Drag from empty canvas to box-select
objects intersecting the rectangle, independent of drag direction. Shift-click
toggles one object; Shift-box adds intersecting objects. On touch, the same box
gesture works in Selection; a selection action also exposes Clear Selection.
No modifier key is required to perform basic selection or movement.

Drag an already selected object to move the entire selection; dragging an
unselected hit selects and moves that object. Use a small screen-space drag
threshold so a click does not write a zero-distance edit. Show a local preview,
then commit one edit batch on release. Escape, pointer cancellation or a second
touch cancels the preview with no durable movement. Remote changes to the same
translation property make the final ordinary edit batch conflict rather than
overwrite newer movement; a remote color change does not block the move.
Remote deletion removes an ID from selection. No resize or rotate handles are
shown in this milestone.

### Pen

One uninterrupted pen gesture creates one selectable stroke object, even when
its geometry uses several immutable chunks. Width is in world units and scales
with the camera. Use round joins/caps and keep smoothing bounded; stored output
must render consistently on both hosts without recomputing it from device speed.

| Property | Proposed initial choices |
| --- | --- |
| Stroke color | Ink `#1E1E1E`, Red `#E03131`, Green `#2F9E44`, Blue `#1971C2`, Orange `#F08C00` |
| Stroke width | Thin 1, Medium 2, Thick 4 world units; default Medium |
| Pressure | Uniform or Variable; default Uniform |
| Opacity | 0–100%, default 100%; slider with value and keyboard adjustment |

These are fixed artwork colors, not theme variables. Changing UI appearance must
not recolor shared drawing content. Ink/background contrast remains visible in
both appearances; use an appropriate canvas surface without altering artwork.

Variable mode uses normalized stylus pressure when the host supplies meaningful
pressure samples. Extend the shared sample contract with optional pointer type,
pressure and source time; preserve coalesced samples in time order. Mouse/touch
placeholder pressure must select the velocity fallback. Clamp and smooth either
input to a bounded width multiplier (initially 0.5–1.5); faster velocity produces
thinner strokes. Missing, repeated or invalid timestamps cannot produce spikes
or non-finite widths. Store quantized per-point width values, including terminal
caps, so replicas, clipboard and undo reproduce the same geometry. Uniform
strokes store constant width. Pressure support on a physical iPad/Pencil is an
acceptance result to obtain, not a capability claimed by this RFC.

While drawing, retain completed immutable geometry chunks and rebuild only the
active tail. Publish the durable logical stroke at gesture completion so a
cancelled gesture leaves no durable fragments. An optional remote live preview
uses the admitted ephemeral channel with bounded lifetime and the same access
scope; it is not a second durable object or an undo step. This changes the current
prefix-publication boundary and must be explicit in implementation acceptance.

### Text

With Text selected, click to place a text editor in world coordinates. Double
click selected text, or use Edit Text, to reopen it. Use the shared text responder
and host editing adapters for selection, composition and software keyboard input.
The browser may supply its native editing field; text layout, object bounds,
hit-testing and committed rendering remain shared runtime responsibilities.

Use the same five-color palette and opacity control as Pen, one admitted font,
and these proposed sizes: S 20, M 28, L 36, XL 48 world units; default M.
Alignment is Left, Center or Right within the block's natural multiline width;
default Left. Preserve explicit newlines. No wrapping width, rich spans or font
picker is added. Shared font metrics determine each line and the block bounds;
browser DOM metrics cannot determine replicated geometry. Full Unicode shaping
remains subject to the existing text renderer's supported contract.

Enter inserts a newline. Cmd/Ctrl+Enter, Done or clicking outside commits the
complete text edit as one history action; Escape restores the pre-edit object.
Empty new text creates no object. Committing an existing object as empty deletes
it through the same conditional batch. IME composition must finish before commit
or release adoption. A conflicting remote text-content edit leaves the local
draft available for copying/retrying and does not overwrite remote text; an
unrelated style change is preserved. Text selection and
native editing shortcuts take precedence over canvas shortcuts. Local character
undo during editing stays in that editor; committed object undo uses Draw history.

### Erase

Erase removes whole objects rather than splitting stroke geometry. On pointer
down and movement, accumulate objects hit by the pointer's swept path; include
intermediate segments between sparse samples. Preview flagged objects at **50%
of their authored opacity**, without changing their stored style. Flags are local
and do not hide content on other clients. Use the same stroke hit geometry as
Selection; text and images use their visible bounds.

Proposed commit rule: release the primary pointer to delete all flagged objects
in one undoable batch. **Before that release**, Escape, a second touch, tapping
the active Erase control again or pointer cancellation aborts the whole preview.
Suppress the remainder of that gesture after abort. A second touch may then
start normal camera pan/pinch. Once a deletion is committed, Undo restores it;
the next independent tap starts a new erase gesture. This defines “second tap
aborts” without a time-dependent double-tap that deletes and then resurrects data.
Confirm this interpretation during interaction review before implementing Erase.
Changing tools also cancels uncommitted erase flags. An empty sweep writes no edit.

## Copy, paste and image objects

Use [RFC 0041's common OTriOS clipboard](0041-common-clipboard.md): one item with
multiple typed representations, retained across app navigation in one client
session. Draw supplies its formats and paste edits; it does not own a separate
clipboard service or add cross-device synchronization. The common interface's
16 MiB per-representation and 32 MiB combined item limits apply in addition to
Draw's object/image admission limits.

Copy serializes the selection in painter order, its relative positions, styles,
stroke widths and text into one versioned Draw clipboard payload. Include
referenced PNG bytes, not privileged server URLs. Use the application-specific
media type **`application/vnd.otrios.draw+flex`**, carrying a FlexBuffers root map.
This reuses the repository's FlexBuffers codec foundation and keeps point arrays,
exact integers and embedded asset bytes in a binary representation. The host
adapter chooses the platform's supported clipboard type spelling; the logical
payload remains identical across hosts.

The proposed v1 root has these fields:

| Field | Logical type | Meaning |
| --- | --- | --- |
| `format` | UTF-8 string | `otrios-draw-clipboard` |
| `version` | Unsigned integer | `1`; reject unsupported versions |
| `objects` | Ordered vector of closed typed object maps | Selection in painter order, with relative positions and explicit stroke/text/image properties |
| `assets` | Vector of closed asset maps | Unique SHA-256-sorted entries containing `sha256`, PNG `bytes`, `width` and `height`; exact referenced asset closure |

Use typed integer vectors for quantized stroke coordinates/widths and binary
blobs for PNG bytes. The [FlexBuffers documentation](https://flatbuffers.dev/flexbuffers/)
describes both typed vectors and blobs. Freeze the nested object schema and
canonical encoding profile with DE4 fixtures before shipping. Use the locked
Rust serializer with unique sorted map keys, explicit field types and bounds;
do not assume FlexBuffers itself defines one canonical encoding or enforces the
Draw schema. Reject duplicate/unknown fields, unexpected numeric types, invalid
offsets, excessive nesting and inconsistent asset references. Verify each PNG's
exact bytes with standard SHA-256; a matching hash grants no authority.

Validate all bytes again on paste through the shared Rust codec, including in
the Wasm host; do not add a separate JavaScript object-format parser. Original
object IDs, writer receipts, Space grants and revision tokens confer no authority
in the destination. Cap the complete clipboard envelope at 16 MiB, including
embedded assets, and validate object counts, text, point and decoded-pixel budgets
before allocating decoded objects or image resources.

A single Copy action offers multiple representations of the same selection:

- Editable Draw FlexBuffers vector/object data where supported, preserving stroke
  and text fidelity plus embedded PNG references/bytes.
- A transparent PNG raster of the selection's visual bounds, with no grid,
  camera presence, handles, helper text or editor chrome. Use shared geometry,
  admitted fonts and a bounded export scale; do not capture the screen viewport.
- Plain text for text content. If a platform cannot carry the custom format,
  an explicitly versioned Draw text envelope can provide the fidelity fallback:
  `OTRIOS-DRAW-FLEX:1:` followed by base64 of the same FlexBuffers bytes. This is
  a transport wrapper, not a second JSON schema. Recognize only that explicit
  prefix, check wrapper/payload versions agree, bound encoded and decoded sizes
  to the same 16 MiB ceiling, and apply the same payload validation after decoding.
  Optional SVG output can provide vector interchange, but is not an SVG importer
  or a required first-delivery format.

Prefer a supported valid Draw payload on paste, then PNG, then ordinary text.
Recognized but malformed/oversized Draw data reports an error and does not
silently paste its PNG alternative or partial objects. Ordinary text becomes a
text object; pasting inside a text editor instead uses normal text editing.
PNG-only data creates a bounded image object. It supports selection, movement,
opacity, erase, copy/paste and history; cropping/resizing and other image editing
remain deferred. Decode and validate actual PNG bytes, dimensions and decoded
pixel count before admission. Reject external image URLs and active content.

Pasted objects receive fresh identities and target-epoch revisions, are placed
around the usable canvas center, and become the selection. Repeated pastes offset
by a small screen-space amount. One paste is one atomic edit and undo step;
failed decoding, asset staging or capacity admission creates no objects. Image
bytes must be staged under the destination's existing authorization before their
references publish. The proposed Draw-owned asset closure must include clipboard,
checkpoint and explicit portable-export handling; do not assume chat's asset
ownership automatically covers Draw.

The common Web adapter performs clipboard IO from a user gesture and reports
capability and permission failure without changing the drawing. If the internal
copy succeeds but the OS write is denied, report “Copied in OTriOS; device
clipboard unavailable,” preserving the rich internal item. A Paste action uses
the common source/first-responder rules; never poll the clipboard or silently
replace external content with an older internal copy. Feature-detect rich formats
and document actual Mac/iOS/browser results. Existing Frame has no OS clipboard
integration: the common in-session Copy/Paste preserves object fidelity there,
and Help labels that scope. Native Apple pasteboard integration belongs to an
eventual Apple host adapter; it is not a new macOS/iOS app in this milestone.

## Shared object and edit contract

### Records and bounds

Replace append-only segments as the user-facing unit with stable logical
objects. Proposed records are a versioned drawing head and bounded object slots;
immutable stroke chunks and PNG blobs are referenced resources, not independent
selectable objects. Persist explicit painter order; IDs/hashes do not determine
overlap order. All shared arithmetic uses bounded canonical world coordinates.

| Record | Information |
| --- | --- |
| Drawing head | Format version, drawing epoch, stable slot allocation/order metadata |
| Object slot | Slot generation, fresh random 128-bit object ID, monotonically increasing structural and property revisions, live/deleted state, object kind, translation, opacity |
| Stroke | Color, base width, Uniform/Variable mode, ordered immutable point/width chunks |
| Text | UTF-8 text, font resource, size, alignment, color, block anchor |
| PNG | Immutable content hash, admitted pixel dimensions, world rectangle |
| Edit batch | Epoch, target slot/ID/generation, explicit property write sets and expected property revisions for ordinary edits, structural preconditions, writer sequence |
| History result | Exact accepted before/after values for the written properties or object lifecycle changes, bound to the command receipt |

Retain the current ±65,536-world-unit coordinate domain. Proposed initial limits
are 64 live objects, 12,288 total stroke points (the existing 64×192 bound),
192 points per storage chunk, 4 KiB UTF-8 per text object, 64 KiB total text,
64 mutations per batch and the existing 512 KiB state-message ceiling. A long
stroke may occupy several chunks but consumes one live object. The renderer may
subdivide storage chunks into its existing 64-point GPU chunks.

For PNGs, initially admit at most 32 distinct owned assets of 256 KiB each,
1,024×1,024 pixels per asset and four million decoded pixels across the active
drawing. These are proposed Draw admission caps, aligned with existing portable
asset byte bounds, not a claim of current Draw support. Clip export dimensions to
at most 2,048 per axis and four million pixels; report any necessary scale reduction.
Reject over-budget input explicitly, without silently removing old artwork.
Validate encoded batch size and total candidate state before mutation; an object
or selection may fit per-record caps and still exceed an aggregate cap.

Reuse a deleted storage slot only with a fresh generation and object ID. Compare
epoch, generation, ID and relevant revisions on every mutation; delayed history
cannot target its new occupant. Undo/Redo intentionally overwrite current values
on the same live identity as described below. Keep at most the current tombstone for
each bounded slot, instead of an unbounded deletion log. Initial capacity failure
is explicit; it no longer evicts the oldest object as RFC 0039's ring did.

### Publication, conflicts and access

An Edit batch is a drawing-specific candidate update: validate authorization,
epoch, identity, structural preconditions, referenced resources and all bounds
before publishing any affected leaf. Ordinary edits also check expected revisions
for the properties they write. Reject the entire batch if a required precondition
fails. Disjoint properties on the same object can change independently; do not
replace a complete object record to change its color or position. Concurrent
ordinary edits to the same property report a conflict. Undo/Redo have the explicit
overwrite policy below rather than requiring the historical property revision
to remain current. Creation and z-order append may be serialized by the existing
authority without making an unrelated object revision a conflict. Duplicate
request receipts retain exact replay behavior.

Treat translation as one atomic vector property, text content as one property,
and each independently editable style field as its own property. Keep geometry
and point-width data together where independent updates would create an invalid
stroke. Derived bounds are recalculated from accepted properties, not overwritten
from a stale whole-object snapshot. Existence and object kind are structural
operations with the identity and resource checks above.

All admitted Draw editors may move, style or erase any object in that drawing;
the originating writer is attribution, not an object-level permission lock.
Read-only viewers may pan, select, inspect, copy and send existing scoped presence;
they cannot create, paste, edit, erase, undo writes or Clear. Authority checks
remain decisive when stale UI still exposes an action. Clear atomically deletes
the current object set and advances the drawing epoch, fencing unfinished strokes
from the previous epoch. It also checks the head's membership revision so a
concurrent insertion causes a conflict instead of being silently omitted. Its
inverse can restore matching tombstones into the current epoch; it never moves
the epoch backward. Rejection or disconnect must remove speculative
committed-state overlays or clearly retain a local draft
for retry. No successful edit can leak across Space or app boundaries.

### Undo and Redo

The selected model is **per-user property history with dynamically captured
inverses**, including overwrite-and-restore when another peer changed the same
property. This decision replaces the initial proposal to block history on any
remote object revision change. It follows the principle described in
[Figma's published multiplayer design](https://www.figma.com/blog/how-figmas-multiplayer-technology-works/):
traversing Undo, copying something, and traversing Redo should return to the
starting document when no new edits intervene. This is a Draw behavior choice,
not a claim to reproduce every detail of Figma's current implementation.

Keep a bounded client-local stack of inverse batches for this mount,
initially 32 completed actions and 4 MiB combined history payload. Evict whole
oldest actions when either bound is reached. Pin any referenced image resources
within that same budget; release pins on history eviction. No persistent or
cross-device undo stack is introduced.

One pen stroke, text commit, move, property adjustment, paste, erase sweep or
Clear is one action. Coalesce a continuous opacity slider drag into one action.
Camera motion, selection and tool choices are never history actions. A new
successful local edit clears Redo; failed edits and camera changes do not.
Incoming peer edits do not enter this user's history or clear Redo.

Each action records exactly the identities and properties it wrote and the values
those writes replaced. Undo sets only those properties to their recorded previous
values. At the authority's publication point, capture the current values actually
replaced by Undo and construct Redo from that capture. Redo uses the same procedure
to construct the next Undo. Never reuse a fixed original forward action for Redo
or restore a whole-document snapshot. Unrelated objects and properties retain
their current values.

For example, an object's translation starts at [0, 0]. Alice moves it to [20, 0],
then Bob moves it to [80, 0] and colors it green. Alice's Undo sets translation
to [0, 0], preserves green, and records [80, 0] for Redo. Her Redo returns it to
[80, 0], still green. Bob's move is temporarily overwritten by Undo; it is not
protected by a stale-value conflict. If a peer changes translation between Undo
and Redo, Redo may overwrite that newer translation too, and the next Undo must
restore the value Redo actually replaced. The round-trip guarantee assumes no
intervening edits; it is not a promise to suppress later peers' actions.

Capture inverses atomically with the accepted writes, including peer writes that
arrived after the client submitted its command. The versioned command result
must deliver the exact before/after values or immutable references to them;
coalesced state notifications alone are insufficient. Exact request replay must
return the same result without applying the operation or recording history twice.
Bound result retention and resource pins explicitly before DE1 implementation;
apply backpressure or reject before mutation if the result cannot be retained
and delivered. The history entry changes stacks only after successful acceptance.
An action already satisfied by the current state can advance as a no-op, with
a matching no-op inverse so Redo does not invent a change.

Creation and deletion require lifecycle inverses. Undoing a creation deletes that
same object and captures its current full state for Redo, including peer edits
made since creation. Undoing a deletion recreates the saved object only while its
slot generation/tombstone still matches. Redo of that restoration captures the
restored object's current properties before deleting it again. A missing live
target, incompatible epoch/kind, reused slot, revoked permission or resource
limit can still make a structural history operation unavailable. Ordinary
property Undo must not resurrect an object another peer deleted. Report such
failures without partial publication or moving the stack cursor, and offer a
labeled way to discard the blocked entry. Redo of Clear deletes only the objects
restored by its Undo, preserving unrelated objects added since; epoch fencing
still advances monotonically. No history operation may write to a new occupant
of a reused slot.

Do not allow Undo while a gesture/text draft is unfinished or its command is
unacknowledged; Cancel/Done finishes that local lifecycle first. History is
reset when the mount, Space, dataset or incompatible release changes. A
disconnected client may discard unconfirmed RAM edits on upgrade, following
the current PoC policy. Connected adoption waits for confirmed edits, finished
gestures and completed composition.

## Help, shortcuts and accessibility

Put a labeled Help (`?`) control at bottom right. Its pop-up explains the active
tool, mouse/touch/stylus gestures, cancellation, clipboard support and shortcuts.
Keep contextual helper text concise, for example: “Hold Space and drag to move
the canvas, or use the hand tool.” Change it for touch and the active tool;
do not tell a touch-only user to hold a scroll wheel.

| Action | Proposed shortcut |
| --- | --- |
| Move Canvas / Selection / Pen / Text / Erase | H / V / P / T / E |
| Copy / Paste | Cmd/Ctrl+C / Cmd/Ctrl+V |
| Undo / Redo | Cmd/Ctrl+Z / Cmd/Ctrl+Shift+Z |
| Select All objects / Delete selected | Cmd/Ctrl+A / Backspace or Delete |
| Cancel draft/gesture; otherwise dismiss menu or clear selection | Escape, applied to the innermost active interaction |
| Help | `?` |

Use semantic names, checked selected-tool states, disabled action states and
visible focus. Do not rely on color or icons alone. Every core command has an
on-screen route; keyboard shortcuts supplement touch controls. Route commands
through shared responder focus. Do not intercept typing/composition, OS clipboard
operations in a focused field or browser shortcuts outside the active drawing.
Use the platform's modifier labels in Help. Zoom shortcuts are captured only
while the drawing owns command focus.

## Implementation boundaries and compatibility

- Runtime state validation, hit-testing, tools, history, geometry, selection,
  text layout and their tests belong in `crates/otrios-core/` under LGPL-3.0-only.
- Versioned records, commands and optional input sample fields belong in
  `crates/otrios-interfaces/`; app controls and supported declarative bindings
  belong in `apps/touch-trace/` and reusable authoring code. These retain Apache-2.0.
- Wasm/native adapters provide device samples, text composition, clipboard IO,
  PNG codec/asset IO and GPU transport. They must not create a second browser-only
  editor, use DOM state as the drawing authority or copy runtime implementation
  into permissive host packages.
- Clipboard lifetime, storage, capability outcomes and command routing use the
  common owner in RFC 0041; Draw implements only its representations and paste
  semantics. Clipboard data is local until explicitly pasted into app state.
- Keep camera transforms as uniforms and resource identities stable across pan,
  zoom, selection and erase opacity preview. Move should reuse local stroke
  geometry via object translation; style/opacity should avoid reuploading points.
  Text/image changes invalidate only affected resources. Preserve world/UI layer
  order, clipping and explicit overlay input pass-through.
- Bump the declared state protocol for the new wire format; choose the next
  unused version when implementing. Browser, native and authority identifiers
  must agree. Preserve release-control v1 and the stable opening hello on the
  existing shared connection. Old state codecs cannot decode new drawing bytes,
  but cannot prevent discovery of the current signed release.

Provide an explicit, idempotent conversion from the RFC 0039 drawing version.
Preserve each retained segment's world points and painter order, assigning
default legacy appearance and fresh revisions. Legacy data lacks reliable
cross-segment gesture identity, so do not invent it: each legacy segment becomes
one independently selectable stroke. New strokes have one logical ID across
their chunks. Preserve existing app/dataset identity and unrelated app state.
Do not silently truncate an over-budget conversion; fail with an operator-visible
reason. Record the format version so restart cannot repeat conversion.

New-version state may be unreadable by the old runtime. Before activation,
provide a known compatible signed code rollback that can read the new state,
or qualify an explicit reverse conversion alongside rollback. Merely retaining
the pre-change binary is insufficient. Migration/recovery qualification warrants
the targeted state safeguards in the project's development instructions; ordinary
UI iteration does not require repeated inventories or backups. Portable app-data
export remains explicitly unsupported until its complete drawing/asset closure
is implemented and tested; selection clipboard support does not imply full export.

## Delivery and acceptance gates

These are ordered implementation slices, not claims that the whole proposal is
the current active milestone. Activate and implement one slice at a time. Each
slice uses the existing signed Frame/Web environment, verifies the complete
release closure, retains compatible rollback and records focused live results.
Do not deploy an incomplete slice as if the editor were finished.
Draw DE4 depends on RFC 0041's common owner and uses its qualified host adapters;
the earlier drawing slices do not depend on a universal or synchronized clipboard.

| Slice | Deliverable | Required focused evidence |
| --- | --- | --- |
| DE1: editable ink | Bounded property/batch contract, legacy conversion, per-user dynamic history, header tools, Selection/Move, camera menu, helpers and Help | Existing drawing survives conversion/restart; click/box select and multi-move; all five zoom actions; undo/redo one complete long stroke and move; ordinary same-property conflicts and independent-property merges; peer overwrite-and-restore round trip; accepted inverse capture and exact replay; cancel/pinch leaves no partial edit |
| DE2: pen and erase | Palette, width, Uniform/Variable pressure, opacity, properties and cancellable object erase | Styles agree on Frame/Web; local half-opacity erase preview, sparse-sample hits, release commit, Escape/second-touch/Erase-toggle abort, one-step restore; pressure or velocity fallback and tail-only geometry rebuilding |
| DE3: text | Text creation/editing, sizes, alignment, opacity, text hit bounds and history | Multiline text agrees on both hosts; composition/Done/Escape; selected text move; ordinary same-text-property conflict with independent peer style preserved; keyboard opening and rotation keep editing controls reachable |
| DE4: clipboard | Common clipboard integration (RFC 0041), versioned FlexBuffers format, bounded PNG export/import, image objects and asset lifetime | Cross-host binary/text-wrapper conformance fixtures; Mac/iOS cross-app PNG and same-app vector/text round trips; image copy/paste/erase/undo; multi-format preference and scoped failure; read-only copy; Frame internal fidelity and item retained across app navigation; rejected oversized/malformed data and failed asset staging leave no partial paste |

The final journey covers drawing two styled strokes, adding multiline text,
box-selecting and moving both types, fitting selection, copying/pasting with
fresh identities, erasing with cancel then commit, Undo/Redo and Reset Zoom.
Repeat the changed interaction on the live native Frame and a browser, plus
physical iPhone/iPad checks for direct gestures, software keyboard, clipboard
and Pencil pressure where available. A synthetic pointer replay does not count
as physical Safari or stylus acceptance. Inspect both Light and Dark, clipped
controls, a narrow viewport, menu barriers and the read-only action set.

Use one focused existing regression or a short live journey plus the builds
needed for each slice. Add tests for meaningful new invariants: atomic conflicts,
property-local history, overwrite-and-restore through repeated Undo/Redo,
authoritative inverse capture with an in-flight peer edit, unchanged history on
rejection, structural non-resurrection, bounded paste and complete-gesture undo.
Broaden checks only
for an observed failure or named integration risk; do not run a full preflight
for each UI iteration. Report actual commands, results, release hashes and
unavailable device qualification, without claiming general Linux IPC acceptance.

## Decisions to confirm during implementation review

The proposal selects release-to-commit Erase with second-contact/tool-toggle
cancellation. If “second tap” instead means a pending erase selection that stays
after release, review that explicit confirmation interaction before DE2.
The fixed swatches, widths, font sizes, zoom step and initial resource/history
caps above are proposed defaults to tune through focused live feedback. Verify
available platform clipboard representations before DE4; document fallback
fidelity and do not promise cross-application editable Draw vectors where the
receiving app does not understand the format.
