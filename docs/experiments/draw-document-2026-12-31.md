<!-- SPDX-License-Identifier: Apache-2.0 -->
# Draw document storage, 2026-12-31

This change builds on the live Draw editor through `e38783e`. State protocol
v47 reads v46 ordered entries and older ring snapshots. The release-control
hello remains v1. The editor and authority count live objects separately from
deleted identities. See [RFC 0040](../rfcs/0040-draw-editor.md) for limits.

- `cargo test --locked -p otrios-core --features canvas --lib drawing` passed
  eight tests. The full-board case exercises 254 objects, deletion and reuse,
  save/load, capacity rejection, Clear and its inverse through the state
  adapter. A migration test reads v46-style out-of-order leaves, reuses a
  deleted slot, reloads, and restores the original painter order.
- `node --test scripts/test-dashboard-session.mjs` passed all 15 session tests.
- Built the Linux Canvas authority and bundle checker, the Wasm Web host,
  and ARMv7 direct host and Monitoring binary. Verified both signed closures
  on the build host and OrbStack against the existing publisher. The first
  rollback transfer contained AppleDouble sidecars and failed verification.
  Repacking without Mac metadata passed before activation. The catalog,
  authority bundles and update contracts match the previous release.
- Activated the authority with the matching pointer after the import guard.
  Public health reported available state. The initial Frame check preceded
  automatic adoption. After adoption, `scripts/check-frame-release.py` verified
  the running native binary, confirmed state and ready stream on Monitoring.
  No physical input test or broad preflight was run.

Signed release `ebc1aba9f7ea4ae9cc8e8e122b8c9738035f0a4519da08036d760d058b879e5c`.
Compatible rollback `ac01f4f21e80dc950219aff0b56ed3f38e360eb9a20f9e46de31ec0c94c30200`
uses the v47 document reader and the earlier pen admission rule. Matching
authority binaries and pointer are in the existing OrbStack code rollback
directory under `draw-document-v47`. The rollback was verified but not activated.
The v46 runtime cannot load a document written with v47 deletion records.

The Public drawing changed between the v46 and v47 browser checks. Once it
settled for ten seconds, headless Chrome showed 18 objects and 957 points.
One temporary stroke produced 19 objects and 961 points. Undo, Redo and Undo
alternated between those counts. Reload confirmed 18 objects and 957 points
with no runtime exceptions. The 254-object test used an isolated document.
