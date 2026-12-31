<!-- SPDX-License-Identifier: Apache-2.0 -->
# Draw

Draw is a shared world-space editor at `/draw`, retaining its stable `touch-trace`
app/data identity. The initial reference view is 1280×800; each participant keeps
an independent camera, selection, tool defaults, draft and Undo/Redo history.
The shared breadcrumb returns to Home.

The header offers Hand, Selection, Pen, Text and Erase, plus Style. Selection
supports click, box selection and moving objects. Pen provides five colors,
three widths, pressure/velocity variation and opacity. Text provides those
colors, S/M/L/XL size, alignment and opacity. Menus expose zoom in/out, fit,
selection fit and reset; Help and Undo/Redo sit along the bottom. Clear is in
Help and is undoable. Erase previews flagged objects at half opacity; release
commits, Escape or another touch cancels.

One finger uses the selected tool; two fingers pan and pinch. Mouse right/middle
or Space drag temporarily pans. Wheel behavior follows the authenticated profile's
Developer Mode Scroll: Pan / Zoom switch. Browser pen pressure is used when
available; other inputs use smoothed velocity. Physical iPad and Frame acceptance
for this editor is pending.

Copy/Paste currently carries **plain text** between Draw and Brass Relay in the
same running client. Paste OTriOS uses that session's internal clipboard; browser
native Paste imports device text. Relay paste edits its composer without sending.
Images, vector clipboard and cross-device synchronization are deferred.

Editor objects are durable Space-owned data in the existing Merkle tree with
normal Edit permissions. Per-property edits publish atomically with their inverse
receipt. Undo overwrites only the user's affected properties and captures the
current values for Redo, including intervening peer edits. History is local and
bounded; navigation/reload does not persist it. Camera and clipboard are not
shared app data.

Limits are 254 live objects, 12,288 total points, 256 GPU chunks, 4 KiB per text
object and 32 text line fragments across the drawing. Each object and each
undo receipt must fit a 64 KiB register. A large erase may require smaller
selections. New edits never evict live artwork. Deleted identities retain their
painter positions independently of reusable storage slots, up to 254 records.
Text is initially an annotation layer above ink. See [RFC 0040](../../docs/rfcs/0040-draw-editor.md) for the active
implementation profile and follow-ups, and [RFC 0041](../../docs/rfcs/0041-common-clipboard.md)
for clipboard ownership and lifetime. See the
[document storage deployment](../../docs/experiments/draw-document-2026-12-31.md).

Calibration, legacy local ink and the Components pad's shared ghost trails remain
independent modes.
