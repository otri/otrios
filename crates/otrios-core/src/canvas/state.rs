// SPDX-License-Identifier: LGPL-3.0-only
//! Server-owned Merkle state, durable receipts and RAM-only optimistic intents.
use super::*;
use crate::merkle::{self, Actor, Authority, Cursor, Edit, Snapshot, Subscription};
use otrios_interfaces::layout::Value;
use std::collections::BTreeMap;
pub(super) mod drawing;
mod oib;
pub use drawing::Drawing;
mod portable;
const ROOT_SCHEMA: &[u8] = b"otrios-canvas-merkle-v1";
const RECEIPTS: usize = 1024;
const RESUME_SECONDS: i64 = 86400;
const SIGNAL_SECONDS: i64 = 300;
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Root {
    format: String,
    scope: String,
    schema: StateSchema,
    actor: Vec<u8>,
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    apply: Option<otrios_interfaces::oib::authoring::ApplyReceipt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    drawing: Option<otrios_interfaces::drawing::EditResult>,
    writer: Vec<u8>,
    sequence: u64,
    digest: Vec<u8>,
    time: i64,
}
#[derive(Clone)]
pub struct Document {
    /// Private structural staging only; never serialized or retained on publish.
    oib_identity_plan: Option<oib::IdentityPlan>,
    oib_ui: Option<std::sync::Arc<Ui>>,
    oib_authored: std::sync::Arc<std::sync::Mutex<Option<oib::AuthoredUi>>>,
    oib_metadata_cache:
        std::sync::Arc<std::sync::Mutex<Option<std::sync::Arc<oib::CachedMetadata>>>>,
    oib_binding_cache: std::sync::Arc<std::sync::Mutex<Option<std::sync::Arc<oib::CachedBinding>>>>,
    oib_source_cache: std::sync::Arc<std::sync::Mutex<Option<std::sync::Arc<oib::CachedSource>>>>,
    oib_compiled_cache: std::sync::Arc<std::sync::Mutex<Vec<oib::CachedCompilation>>>,
    schema: std::sync::Arc<StateSchema>,
    required_fields: u64,
    /// Live subscription snapshots may omit private OIB draft branches. This
    /// trusted construction context is never inferred from checkpoint bytes.
    oib_projection: bool,
    scope: String,
    actor: Actor,
    tree: Snapshot,
    field_hashes: std::sync::Arc<BTreeMap<u16, merkle::Hash>>,
    wall: i64,
    /// Authority policy from admitted UI dependencies; not replicated state.
    signal_fields: u64,
    drawing_enabled: bool,
    drawing_cache: std::sync::Arc<std::sync::Mutex<Option<(merkle::Hash, Drawing)>>>,
    workspace: std::sync::Arc<std::sync::Mutex<merkle::Workspace>>,
}
#[derive(Clone, Default)]
pub struct Session {
    oib_edit: bool,
    drawing_edit: bool,
    writer: Option<[u8; 16]>,
    slot: Option<usize>,
    authority: Option<Authority>,
    subscription: Option<Subscription>,
    initial: bool,
    last_sent: Option<Cursor>,
    selection: Option<StateSelection>,
}
impl Session {
    pub fn set_oib_editable(&mut self, allowed: bool) {
        self.oib_edit = allowed;
    }
    /// Call from trusted admission before generating the first mount. A lease's
    /// coverage is fixed; replacing UI dependencies requires a new lease.
    pub fn set_selection(&mut self, selection: StateSelection) -> Result<()> {
        if self.writer.is_none() || self.subscription.is_some() {
            return Err("State coverage requires a new admitted lease".into());
        }
        self.selection = Some(selection);
        Ok(())
    }
}
fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(err)?;
    Ok(bytes)
}
pub(crate) fn writer_nonce() -> Result<[u8; 16]> {
    random()
}
fn digest(bytes: &[u8]) -> merkle::Hash {
    Sha256::digest(bytes).into()
}
pub(super) fn path(kind: u64, id: usize) -> Vec<u64> {
    vec![kind, (id / 32) as u64, (id % 32) as u64]
}
fn bytes<T: serde::Serialize>(value: &T) -> Result<Vec<u8>> {
    flexbuffers::to_vec(value).map_err(err)
}
fn decode<T: serde::de::DeserializeOwned + serde::Serialize>(data: &[u8]) -> Result<T> {
    check(data)?;
    let v: T = flexbuffers::from_slice(data).map_err(err)?;
    if bytes(&v)? != data {
        return Err("Noncanonical Canvas state payload".into());
    }
    Ok(v)
}
fn payload(tree: &Snapshot, p: &[u64]) -> Result<Vec<u8>> {
    let node = tree.subtree(p).map_err(err)?;
    let register = node.register().ok_or("Missing Canvas register")?;
    let mut values = register.values();
    let (_, _, value) = values.next().ok_or("Empty register")?;
    if values.next().is_some() {
        return Err("Canvas authority must resolve register conflicts".into());
    }
    value
        .map(<[u8]>::to_vec)
        .ok_or_else(|| "Deleted required Canvas register".into())
}
impl Document {
    pub fn new(schema: StateSchema, scope: &str) -> Result<Self> {
        validate_schema(&schema)?;
        if scope.is_empty() || scope.len() > 128 {
            return Err("Invalid State reference".into());
        }
        let actor = random()?;
        let root = Root {
            format: "otrios-canvas-merkle-v1".into(),
            scope: scope.into(),
            schema: schema.clone(),
            actor: actor.to_vec(),
        };
        let field_hashes = std::sync::Arc::new(Self::field_hashes(&schema, scope)?);
        let mut edits = vec![Edit {
            path: vec![],
            schema: digest(ROOT_SCHEMA),
            value: Some(bytes(&root)?),
        }];
        for field in &schema.fields {
            edits.push(Edit {
                path: path(1, usize::from(field.id) - 1),
                schema: field_hashes[&field.id],
                value: Some(bytes(&field.default)?),
            });
        }
        let tree = Snapshot::empty().edit([0; 16], &edits).map_err(err)?.0;
        Ok(Self {
            oib_ui: None,
            oib_identity_plan: None,
            oib_authored: Default::default(),
            oib_metadata_cache: Default::default(),
            oib_binding_cache: Default::default(),
            oib_source_cache: Default::default(),
            oib_compiled_cache: Default::default(),
            required_fields: StateSelection::all(&schema).fields,
            oib_projection: false,
            schema: schema.into(),
            scope: scope.into(),
            actor,
            tree,
            field_hashes,
            wall: 0,
            signal_fields: 0,
            drawing_enabled: false,
            drawing_cache: Default::default(),
            workspace: Default::default(),
        })
    }
    fn field_hashes(schema: &StateSchema, scope: &str) -> Result<BTreeMap<u16, merkle::Hash>> {
        schema
            .fields
            .iter()
            .map(|f| {
                Ok((
                    f.id,
                    digest(
                        &[
                            b"OTriOS\0canvas-field-schema\0v1\0".as_slice(),
                            &bytes(&(scope, &schema.id, f))?,
                        ]
                        .concat(),
                    ),
                ))
            })
            .collect()
    }
    pub fn load(schema: StateSchema, scope: &str, data: &[u8]) -> Result<Self> {
        if data.len() > MAX_BYTES {
            return Err("Canvas state size limit".into());
        }
        let tree = Snapshot::from_bytes(data).map_err(err)?;
        Self::from_tree(schema, scope, tree)
    }
    fn from_tree(schema: StateSchema, scope: &str, tree: Snapshot) -> Result<Self> {
        validate_schema(&schema)?;
        let required = StateSelection::all(&schema).fields;
        Self::from_tree_with_fields(schema, scope, tree, required, false)
    }
    fn from_tree_with_fields(
        schema: StateSchema,
        scope: &str,
        tree: Snapshot,
        required_fields: u64,
        oib_projection: bool,
    ) -> Result<Self> {
        validate_schema(&schema)?;
        let root: Root = decode(&payload(&tree, &[])?)?;
        if root.format != "otrios-canvas-merkle-v1"
            || root.scope != scope
            || root.schema != schema
            || root.actor.len() != 16
        {
            return Err("Wrong Canvas schema/scope".into());
        }
        let actor = root.actor.as_slice().try_into().map_err(err)?;
        let result = Self {
            oib_ui: None,
            oib_identity_plan: None,
            oib_authored: Default::default(),
            oib_metadata_cache: Default::default(),
            oib_binding_cache: Default::default(),
            oib_source_cache: Default::default(),
            oib_compiled_cache: Default::default(),
            field_hashes: std::sync::Arc::new(Self::field_hashes(&schema, scope)?),
            required_fields,
            oib_projection,
            schema: schema.into(),
            scope: scope.into(),
            actor,
            tree,
            wall: 0,
            signal_fields: 0,
            drawing_enabled: false,
            drawing_cache: Default::default(),
            workspace: Default::default(),
        };
        result.validate_tree()?;
        Ok(result)
    }
    fn validate_tree(&self) -> Result<()> {
        self.validate_nodes(None, &self.tree)?;
        for f in &self.schema.fields {
            if self.required_fields & (1 << (f.id - 1)) != 0 {
                self.typed_value(f.id)?;
            }
        }
        Ok(())
    }
    fn validate_changed(&self, next: &Snapshot) -> Result<()> {
        if self.tree.register() != next.register() {
            return Err("Authority changed immutable schema/scope metadata".into());
        }
        self.validate_nodes(Some(&self.tree), next)
    }
    fn validate_nodes(&self, old: Option<&Snapshot>, tree: &Snapshot) -> Result<()> {
        if tree
            .register()
            .is_none_or(|r| r.schema() != digest(ROOT_SCHEMA))
        {
            return Err("Wrong Canvas root kind".into());
        }
        fn retained(old: Option<&Snapshot>, new: &Snapshot) -> Result<()> {
            if let Some(old) = old
                && old.child_keys().any(|k| new.subtree(&[k]).is_err())
            {
                return Err("Canvas structure was removed".into());
            }
            Ok(())
        }
        retained(old, tree)?;
        for kind in tree.child_keys() {
            if !(1..=5).contains(&kind) {
                return Err("Unknown Canvas subtree".into());
            }
            if kind == 5 {
                self.validate_drawing(tree)?;
                continue;
            }
            if kind == 4 {
                if old.is_some_and(|o| {
                    o.subtree(&[4])
                        .ok()
                        .zip(tree.subtree(&[4]).ok())
                        .is_some_and(|(a, b)| a.hash() == b.hash())
                }) {
                    continue;
                }
                self.validate_oib(old, tree)?;
                continue;
            }
            let branch = tree.subtree(&[kind]).map_err(err)?;
            let previous = old.and_then(|s| s.subtree(&[kind]).ok());
            if previous.as_ref().is_some_and(|p| p.hash() == branch.hash()) {
                continue;
            }
            if branch.register().is_some() {
                return Err("Invalid Canvas branch".into());
            }
            retained(previous.as_ref(), &branch)?;
            for bucket in branch.child_keys() {
                if bucket >= 32 {
                    return Err("Canvas bucket bound".into());
                }
                let group = branch.subtree(&[bucket]).map_err(err)?;
                let before = previous.as_ref().and_then(|p| p.subtree(&[bucket]).ok());
                if before.as_ref().is_some_and(|p| p.hash() == group.hash()) {
                    continue;
                }
                if group.register().is_some() {
                    return Err("Invalid Canvas bucket".into());
                }
                retained(before.as_ref(), &group)?;
                for key in group.child_keys() {
                    if key >= 32 {
                        return Err("Canvas key bound".into());
                    }
                    let leaf = group.subtree(&[key]).map_err(err)?;
                    if before
                        .as_ref()
                        .and_then(|p| p.subtree(&[key]).ok())
                        .is_some_and(|p| p.hash() == leaf.hash())
                    {
                        continue;
                    }
                    if leaf.child_keys().next().is_some() {
                        return Err("Unexpected Canvas descendants".into());
                    }
                    let slot = (bucket * 32 + key) as usize;
                    let schema = if kind == 1 {
                        *self
                            .field_hashes
                            .get(&u16::try_from(slot + 1).map_err(err)?)
                            .ok_or("Unknown field")?
                    } else {
                        self.extra_schema(kind, slot)
                    };
                    if leaf.register().is_none_or(|r| r.schema() != schema) {
                        return Err("Wrong Canvas leaf schema".into());
                    }
                    let data = payload(tree, &path(kind, slot))?;
                    match kind {
                        1 => {
                            let f = self.field(u16::try_from(slot + 1).map_err(err)?)?;
                            let value: Value = decode(&data)?;
                            validate_value(f, &value)?;
                        }
                        2 => {
                            let r: Receipt = decode(&data)?;
                            if r.writer.len() != 32 || r.digest.len() != 32 || r.time < 0 {
                                return Err("Invalid receipt".into());
                            }
                            if let Some(apply) = &r.apply
                                && (apply.sequence == 0
                                    || apply.sequence > r.sequence
                                    || apply.digest.len() != 32
                                    || apply.property_versions.len()
                                        > otrios_interfaces::oib::authoring::MAX_OPERATIONS
                                    || apply
                                        .property_versions
                                        .iter()
                                        .any(|version| version.len() != 32)
                                    || (matches!(
                                        apply.result,
                                        otrios_interfaces::oib::authoring::ApplyResult::Rejected { .. }
                                    ) && !apply.property_versions.is_empty())
                                    || (apply.sequence == r.sequence && apply.digest != r.digest)
                                    || matches!(&apply.result, otrios_interfaces::oib::authoring::ApplyResult::Rejected { message } if message.is_empty() || message.len() > 256)
                                    || matches!(&apply.result, otrios_interfaces::oib::authoring::ApplyResult::Accepted { generation, structural_generation } if *generation == 0 || *structural_generation == 0))
                            {
                                return Err("Invalid OIB Apply receipt".into());
                            }
                        }
                        3 => {
                            self.field(u16::try_from(slot + 1).map_err(err)?)?;
                            let signal: Vec<(i64, f32)> = decode(&data)?;
                            if signal.len() > 301
                                || signal.windows(2).any(|p| p[0].0 >= p[1].0)
                                || signal.iter().any(|(t, v)| {
                                    *t < 0 || !v.is_finite() || !(0. ..=100.).contains(v)
                                })
                            {
                                return Err("Invalid signal window".into());
                            }
                        }
                        _ => unreachable!(),
                    }
                }
            }
        }
        Ok(())
    }
    pub fn save(&self) -> Result<Vec<u8>> {
        let data = self.tree.to_bytes().map_err(err)?;
        if data.len() > MAX_BYTES {
            return Err("Canvas state byte budget exhausted".into());
        }
        Ok(data)
    }
    pub fn journal_delta(&self, base: &Self) -> Result<Vec<u8>> {
        self.tree.delta_bytes(&base.tree).map_err(err)
    }
    pub fn journal_roots(data: &[u8]) -> Result<(merkle::Hash, merkle::Hash)> {
        Snapshot::delta_roots(data).map_err(err)
    }
    pub fn root_hash(&self) -> merkle::Hash {
        self.tree.hash()
    }
    pub fn replay(&mut self, data: &[u8]) -> Result<()> {
        let tree = self.tree.apply_delta(data).map_err(err)?;
        self.validate_changed(&tree)?;
        let baseline_changed = self.tree.subtree(&[4, 0]).ok().map(|tree| tree.hash())
            != tree.subtree(&[4, 0]).ok().map(|tree| tree.hash());
        self.tree = tree;
        if baseline_changed {
            self.oib_reconcile_ui()?;
        }
        Ok(())
    }
    pub fn schema(&self) -> &StateSchema {
        &self.schema
    }
    pub fn scope(&self) -> &str {
        &self.scope
    }
    pub fn set_wall_time(&mut self, time: i64) {
        self.wall = time.max(0);
    }
    /// Only admitted UI signal selectors request retained history. Configuration
    /// is RAM-only authority policy; loading a checkpoint does not enable it.
    pub fn set_signal_fields(&mut self, fields: &[u16]) -> Result<()> {
        let mut mask = 0;
        for id in fields {
            let field = self.field(*id)?;
            if !matches!(field.default, Value::Number(_) | Value::Boolean(_)) {
                return Err("Signal requires a numeric or Boolean field".into());
            }
            mask |= 1_u64 << (id - 1);
        }
        self.signal_fields = mask;
        Ok(())
    }
    fn field(&self, id: u16) -> Result<&Field> {
        self.schema
            .fields
            .iter()
            .find(|f| f.id == id)
            .ok_or_else(|| "Field outside Canvas schema".into())
    }
    pub fn typed_value(&self, id: u16) -> Result<Value> {
        let f = self.field(id)?;
        if self.required_fields & (1 << (id - 1)) == 0 {
            return Err("Canvas field is outside the admitted materialization".into());
        }
        let v = decode(&payload(&self.tree, &path(1, usize::from(id) - 1))?)?;
        validate_value(f, &v)?;
        Ok(v)
    }
    pub fn value(&self, id: u16) -> Result<u16> {
        match self.typed_value(id)? {
            Value::Number(n) if n.fract() == 0. => Ok(n as u16),
            _ => Err("Canvas field is not a normalized number".into()),
        }
    }
    fn validate_commands(&self, commands: &[(u16, Value)], authority: bool) -> Result<()> {
        if commands.len() > MAX_FIELDS {
            return Err("Canvas command batch limit".into());
        }
        let mut ids = 0_u64;
        for (id, v) in commands {
            let f = self.field(*id)?;
            let bit = 1_u64 << (*id - 1); // Admitted fields are 1..=64.
            if ids & bit != 0 || (!authority && !f.writable) {
                return Err("Read-only or duplicated Canvas field".into());
            }
            ids |= bit;
            validate_value(f, v)?;
        }
        Ok(())
    }
    fn extra_schema(&self, kind: u64, slot: usize) -> merkle::Hash {
        digest(
            &[
                b"OTriOS\0canvas-metadata-schema\0v1\0".as_slice(),
                &(self.scope.len() as u32).to_le_bytes(),
                self.scope.as_bytes(),
                &kind.to_le_bytes(),
                &(slot as u64).to_le_bytes(),
            ]
            .concat(),
        )
    }
    fn change(&mut self, commands: &[(u16, Value)], extra: Vec<Edit>) -> Result<bool> {
        let mut edits = extra;
        for (id, value) in commands {
            if self.typed_value(*id)? == *value {
                continue;
            }
            let slot = usize::from(*id) - 1;
            edits.push(Edit {
                path: path(1, slot),
                schema: self.field_hashes[id],
                value: Some(bytes(value)?),
            });
            let n = match value {
                Value::Number(n) => Some(*n / 10.),
                Value::Boolean(b) => Some(if *b { 100. } else { 0. }),
                _ => None,
            };
            if let Some(n) =
                n.filter(|_| self.wall > 0 && self.signal_fields & (1_u64 << slot) != 0)
            {
                let p = path(3, slot);
                let mut samples: Vec<(i64, f32)> = payload(&self.tree, &p)
                    .ok()
                    .map(|b| decode(&b))
                    .transpose()?
                    .unwrap_or_default();
                samples.retain(|(t, _)| {
                    *t > self.wall.saturating_sub(SIGNAL_SECONDS) && *t < self.wall
                });
                samples.push((self.wall, n));
                edits.push(Edit {
                    path: p,
                    schema: self.extra_schema(3, slot),
                    value: Some(bytes(&samples)?),
                });
            }
        }
        if edits.is_empty() {
            return Ok(false);
        }
        let next = self
            .tree
            .edit_with_workspace(
                self.actor,
                &edits,
                &mut *self.workspace.lock().map_err(err)?,
            )
            .map_err(err)?
            .0;
        if next.canonical_bytes() > MAX_BYTES - 8192 {
            return Err("Canvas state byte budget exhausted".into());
        }
        self.tree = next;
        Ok(true)
    }
    pub fn set_typed(&mut self, commands: &[(u16, Value)]) -> Result<bool> {
        self.validate_commands(commands, false)?;
        self.change(commands, vec![])
    }
    pub fn set(&mut self, commands: &[(u16, u16)]) -> Result<bool> {
        self.set_typed(
            &commands
                .iter()
                .map(|(id, v)| (*id, Value::Number(f32::from(*v))))
                .collect::<Vec<_>>(),
        )
    }
    pub fn set_typed_authority(&mut self, commands: &[(u16, Value)]) -> Result<bool> {
        self.validate_commands(commands, true)?;
        self.change(commands, vec![])
    }
    pub fn signal(&self, id: u16, now: i64, seconds: u32) -> Vec<[f32; 2]> {
        if id == 0 || seconds == 0 || seconds > 86400 {
            return vec![];
        }
        let samples: Vec<(i64, f32)> = payload(&self.tree, &path(3, usize::from(id) - 1))
            .ok()
            .and_then(|b| decode(&b).ok())
            .unwrap_or_default();
        let start = now.saturating_sub(i64::from(seconds));
        samples
            .into_iter()
            .filter(|(t, _)| *t > start && *t <= now)
            .map(|(t, v)| [(t - start) as f32 / seconds as f32, v])
            .collect()
    }
    fn receipts(&self) -> Result<Vec<(usize, Receipt)>> {
        let Ok(branch) = self.tree.subtree(&[2]) else {
            return Ok(vec![]);
        };
        let mut out = Vec::new();
        for bucket in branch.child_keys() {
            let group = branch.subtree(&[bucket]).map_err(err)?;
            for key in group.child_keys() {
                let slot = (bucket * 32 + key) as usize;
                out.push((slot, decode(&payload(&self.tree, &path(2, slot))?)?));
            }
        }
        Ok(out)
    }
    fn receipt(&self, writer: &[u8; 16]) -> Result<Option<(usize, Receipt)>> {
        let hash = hash(writer);
        Ok(self.receipts()?.into_iter().find(|(_, r)| r.writer == hash))
    }
    fn admit(&mut self, writer: &[u8; 16], resume: u64) -> Result<bool> {
        let records = self.receipts()?;
        if let Some((_, record)) = records.iter().find(|(_, r)| r.writer == hash(writer)) {
            if resume > record.sequence.saturating_add(1) {
                return Err("Writer resume sequence is ahead".into());
            }
            if self.wall.saturating_sub(record.time) <= RESUME_SECONDS {
                return Ok(false);
            }
        }
        if resume > 0 {
            return Err("Pending writer receipt expired; no uncertain intent replayed".into());
        }
        let existing = records
            .iter()
            .find(|(_, r)| r.writer == hash(writer))
            .map(|(slot, _)| *slot);
        let slot = existing
            .or_else(|| (0..RECEIPTS).find(|i| !records.iter().any(|(slot, _)| slot == i)))
            .or_else(|| {
                records
                    .iter()
                    .filter(|(_, r)| self.wall.saturating_sub(r.time) > RESUME_SECONDS)
                    .min_by_key(|(_, r)| r.time)
                    .map(|(s, _)| *s)
            })
            .ok_or("Writer receipt capacity exhausted")?;
        let receipt = Receipt {
            apply: None,
            drawing: None,
            writer: hash(writer),
            sequence: 0,
            digest: vec![0; 32],
            time: self.wall,
        };
        self.change(
            &[],
            vec![Edit {
                path: path(2, slot),
                schema: self.extra_schema(2, slot),
                value: Some(bytes(&receipt)?),
            }],
        )
    }
    pub fn open_session(&mut self, writer: &[u8], resume: u64) -> Result<(Session, bool)> {
        self.open_admitted_session(writer, resume, true)
    }
    /// Read admission does not allocate durable writer receipts, even when the
    /// app schema supports edits for other participants.
    pub fn open_read_session(&mut self, writer: &[u8]) -> Result<Session> {
        self.open_admitted_session(writer, 0, false)
            .map(|(session, _)| session)
    }
    fn open_admitted_session(
        &mut self,
        writer: &[u8],
        resume: u64,
        edit: bool,
    ) -> Result<(Session, bool)> {
        let writer: [u8; 16] = writer.try_into().map_err(|_| "Invalid writer nonce")?;
        let writable =
            edit && (self.drawing_enabled || self.schema.fields.iter().any(|field| field.writable));
        if !writable && resume != 0 {
            return Err("Read-only scope cannot resume an issued write".into());
        }
        // Read-only scopes have no possible client intents to deduplicate. Their
        // leases/cursors live in RAM; subscribing must not append durable state.
        let changed = writable && self.admit(&writer, resume)?;
        let slot = if writable {
            self.receipt(&writer)?.map(|(slot, _)| slot)
        } else {
            None
        };
        let authority = Authority::new(u64::from_le_bytes(random()?), self.tree.clone());
        Ok((
            Session {
                oib_edit: false,
                drawing_edit: writable && self.drawing_enabled,
                writer: Some(writer),
                slot,
                authority: Some(authority),
                subscription: None,
                initial: true,
                last_sent: None,
                selection: None,
            },
            changed,
        ))
    }
    pub fn receive(&mut self, session: &mut Session, data: &[u8]) -> Result<bool> {
        let _profile = crate::canvas::profiling::span("state.document.receive");
        let request = decode_state_request(data)?;
        if let StateRequest::Hello { writer, resume } = request {
            if session.writer.is_some() {
                return Err("Writer already bound to this lease".into());
            }
            let (next, changed) = self.open_session(&writer, resume)?;
            *session = next;
            return Ok(changed);
        }
        let writer = session
            .writer
            .ok_or("State write without admitted writer")?;
        match request {
            StateRequest::OibApply { sequence, apply } => {
                if !session.oib_edit {
                    return Err("OIB editing requires Space Admin admission".into());
                }
                let slot = session.slot.ok_or("Missing OIB writer receipt")?;
                let mut receipt: Receipt = decode(&payload(&self.tree, &path(2, slot))?)?;
                if receipt.writer != hash(&writer) {
                    return Err("OIB writer receipt retired".into());
                }
                let digest = hash(&bytes(&("oib-apply-v1", &apply))?);
                if sequence <= receipt.sequence {
                    if sequence != receipt.sequence || receipt.digest != digest {
                        return Err("Changed OIB replay".into());
                    }
                    return Ok(false);
                }
                if sequence
                    != receipt
                        .sequence
                        .checked_add(1)
                        .ok_or("Writer sequence exhausted")?
                {
                    return Err("OIB intent sequence gap".into());
                }
                let (mut candidate, result) = match self.oib_apply_candidate(writer, &apply) {
                    Ok(candidate) => {
                        let status = candidate.oib_status()?;
                        (
                            candidate,
                            otrios_interfaces::oib::authoring::ApplyResult::Accepted {
                                generation: status.generation,
                                structural_generation: status.structural_generation,
                            },
                        )
                    }
                    Err(mut message) => {
                        while message.len() > 256 {
                            message.pop();
                        }
                        (
                            self.clone(),
                            otrios_interfaces::oib::authoring::ApplyResult::Rejected { message },
                        )
                    }
                };
                receipt.sequence = sequence;
                receipt.digest = digest.clone();
                receipt.time = self.wall;
                receipt.apply = Some(otrios_interfaces::oib::authoring::ApplyReceipt {
                    sequence,
                    digest,
                    property_versions: if matches!(
                        result,
                        otrios_interfaces::oib::authoring::ApplyResult::Accepted { .. }
                    ) {
                        candidate.oib_apply_property_versions(&apply)?
                    } else {
                        vec![]
                    },
                    result,
                });
                candidate.change(
                    &[],
                    vec![Edit {
                        path: path(2, slot),
                        schema: self.extra_schema(2, slot),
                        value: Some(bytes(&receipt)?),
                    }],
                )?;
                self.tree = candidate.tree;
                Ok(true)
            }
            StateRequest::OibInstance {
                epoch,
                sequence,
                operation,
            } => {
                if !session.oib_edit {
                    return Err("OIB editing requires Space Admin admission".into());
                }
                self.check_oib_epoch(&epoch)?;
                let slot = session.slot.ok_or("Missing OIB writer receipt")?;
                let mut receipt: Receipt = decode(&payload(&self.tree, &path(2, slot))?)?;
                if receipt.writer != hash(&writer) {
                    return Err("OIB writer receipt retired".into());
                }
                let digest = hash(&bytes(&("oib-instances-v2", &epoch, &operation))?);
                if sequence <= receipt.sequence {
                    if sequence != receipt.sequence || receipt.digest != digest {
                        return Err("Changed OIB replay".into());
                    }
                    return Ok(false);
                }
                if sequence
                    != receipt
                        .sequence
                        .checked_add(1)
                        .ok_or("Writer sequence exhausted")?
                {
                    return Err("OIB intent sequence gap".into());
                }
                let mut candidate = self.clone();
                candidate.oib_instance_write(writer, &operation)?;
                receipt.sequence = sequence;
                receipt.digest = digest;
                receipt.time = self.wall;
                candidate.change(
                    &[],
                    vec![Edit {
                        path: path(2, slot),
                        schema: self.extra_schema(2, slot),
                        value: Some(bytes(&receipt)?),
                    }],
                )?;
                self.tree = candidate.tree;
                Ok(true)
            }
            StateRequest::OibWrite {
                epoch,
                sequence,
                changes,
            } => {
                if !session.oib_edit {
                    return Err("OIB editing requires Space Admin admission".into());
                }
                self.check_oib_epoch(&epoch)?;
                let slot = session.slot.ok_or("Missing OIB writer receipt")?;
                let mut receipt: Receipt = decode(&payload(&self.tree, &path(2, slot))?)?;
                if receipt.writer != hash(&writer) {
                    return Err("OIB writer receipt retired".into());
                }
                let digest = hash(&bytes(&("oib-v2", &epoch, &changes))?);
                if sequence <= receipt.sequence {
                    if sequence != receipt.sequence || receipt.digest != digest {
                        return Err("Changed OIB replay".into());
                    }
                    return Ok(false);
                }
                if sequence
                    != receipt
                        .sequence
                        .checked_add(1)
                        .ok_or("Writer sequence exhausted")?
                {
                    return Err("OIB intent sequence gap".into());
                }
                let mut candidate = self.clone();
                candidate.oib_write(writer, &changes)?;
                receipt.sequence = sequence;
                receipt.digest = digest;
                receipt.time = self.wall;
                candidate.change(
                    &[],
                    vec![Edit {
                        path: path(2, slot),
                        schema: self.extra_schema(2, slot),
                        value: Some(bytes(&receipt)?),
                    }],
                )?;
                self.tree = candidate.tree;
                Ok(true)
            }
            StateRequest::Drawing { sequence, command } => {
                self.receive_drawing(session, writer, sequence, command)
            }
            StateRequest::Write { sequence, values } => {
                self.validate_commands(&values, false)?;
                if values.is_empty() {
                    return Err("Empty state write".into());
                }
                let slot = session.slot.ok_or("Missing writer slot")?;
                let mut receipt: Receipt = decode(&payload(&self.tree, &path(2, slot))?)?;
                if receipt.writer != hash(&writer) {
                    return Err("Writer receipt no longer retained".into());
                }
                let d = hash(&bytes(&values)?);
                if sequence <= receipt.sequence {
                    if sequence == receipt.sequence && receipt.digest != d {
                        return Err("Changed replay at same intent sequence".into());
                    }
                    return Ok(false);
                }
                if sequence
                    != receipt
                        .sequence
                        .checked_add(1)
                        .ok_or("Writer sequence exhausted")?
                {
                    return Err("State intent sequence gap".into());
                }
                receipt.sequence = sequence;
                receipt.digest = d;
                receipt.time = self.wall;
                self.change(
                    &values,
                    vec![Edit {
                        path: path(2, slot),
                        schema: self.extra_schema(2, slot),
                        value: Some(bytes(&receipt)?),
                    }],
                )
            }
            StateRequest::Ack {
                authority,
                lease,
                sequence,
                root,
            } => {
                let hash: merkle::Hash = root.try_into().map_err(|_| "Invalid state ACK digest")?;
                session
                    .subscription
                    .as_mut()
                    .ok_or("ACK before mount")?
                    .acknowledge(
                        Cursor {
                            epoch: authority,
                            lease,
                            sequence,
                        },
                        Some(hash),
                    )
                    .map_err(err)?;
                Ok(false)
            }
            StateRequest::Resync => {
                session
                    .subscription
                    .as_mut()
                    .ok_or("Resync before mount")?
                    .resync();
                Ok(false)
            }
            StateRequest::Hello { .. } => unreachable!(),
        }
    }
    pub fn generate(&self, session: &mut Session) -> Result<Option<Vec<u8>>> {
        let Some(authority) = &mut session.authority else {
            return Ok(None);
        };
        if authority.snapshot().hash() != self.tree.hash() {
            authority
                .publish(authority.snapshot().hash(), self.tree.clone())
                .map_err(err)?;
        }
        if session.subscription.is_none() {
            let mut selection = session
                .selection
                .clone()
                .unwrap_or_else(|| StateSelection::all(&self.schema));
            selection.drawing |= self.drawing_enabled;
            let coverage = selection.coverage_oib(session.slot, session.oib_edit)?;
            session.subscription = Some(
                authority
                    .subscribe_coverage(&[vec![]], coverage)
                    .map_err(err)?,
            );
        }
        let sub = session
            .subscription
            .as_mut()
            .ok_or("Missing state subscription")?;
        let Some(offer) = authority.offer(sub).map_err(err)? else {
            return Ok(None);
        };
        if !session.initial && session.last_sent == Some(offer.cursor) {
            return Ok(None);
        }
        session.last_sent = Some(offer.cursor);
        let response = if session.initial {
            session.initial = false;
            StateResponse::Mount {
                authority: offer.cursor.epoch,
                lease: offer.cursor.lease,
                frame: offer.bytes().to_vec(),
            }
        } else {
            StateResponse::Update {
                frame: offer.bytes().to_vec(),
            }
        };
        encode_state_response(&response).map(Some)
    }
}

#[derive(Clone)]
struct Flight {
    drawing: Option<otrios_interfaces::drawing::Command>,
    oib_apply: Option<otrios_interfaces::oib::authoring::Apply>,
    oib_epoch: Option<Vec<u8>>,
    oib: Vec<otrios_interfaces::oib::Change>,
    oib_instance: Option<otrios_interfaces::oib::InstanceOperation>,
    sequence: u64,
    values: Vec<(u16, Value)>,
    sent: bool,
    issued_at: u64,
}
/// Bounded scheduling of unissued continuous numeric assignments. Transactions
/// and issued causal writes are never split or replaced by this policy.
#[derive(Clone, Copy, Debug)]
pub struct DispatchPolicy {
    interval_ms: u64,
    max_fields: usize,
}
impl Default for DispatchPolicy {
    fn default() -> Self {
        Self {
            interval_ms: 33,
            max_fields: MAX_FIELDS,
        }
    }
}
impl DispatchPolicy {
    pub fn new(interval_ms: u64, max_fields: usize) -> Result<Self> {
        if interval_ms > 1000 || !(1..=MAX_FIELDS).contains(&max_fields) {
            return Err("Dispatch policy outside bounded limits".into());
        }
        Ok(Self {
            interval_ms,
            max_fields,
        })
    }
}
/// Maximum retained value payload across pending and issued intents. This is
/// separate from wire size and excludes allocator/container overhead.
pub const MAX_INTENT_PAYLOAD_BYTES: usize = MAX_BYTES / 2;

/// Read-only RAM queue diagnostics. Ages use the host's monotonic clock, never
/// wall time. Payload counts exclude containers, authoritative trees and codecs.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize)]
pub struct DispatchUsage {
    pub pending_fields: usize,
    pub issued_fields: usize,
    pub pending_payload_bytes: usize,
    pub issued_payload_bytes: usize,
    pub pending_age_ms: Option<u64>,
    pub issued_age_ms: Option<u64>,
    pub ready_in_ms: Option<u64>,
}
fn value_payload_bytes(value: &Value) -> usize {
    match value {
        Value::Number(_) | Value::Color(_) => 4,
        Value::Boolean(_) => 1,
        Value::Text(s) => s.len(),
        Value::Series(v) => v.len() * 4,
        Value::TimedSeries(v) => v.len() * 8,
    }
}
/// Canonical retained view size, not allocator/RSS accounting. The replica and
/// document normally share one immutable root; do not add their sizes together.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize)]
pub struct StateUsage {
    pub selected_nodes: usize,
    pub selected_canonical_bytes: usize,
    pub replica_root_shared: bool,
}
/// RAM-only pending intents, separate from authoritative causal metadata.
pub struct StateAdapter {
    doc: Document,
    oib_style_mode: otrios_interfaces::oib::styles::Mode,
    read_only: bool,
    writer: [u8; 16],
    replica: Option<merkle::Replica>,
    pending: BTreeMap<u16, Value>,
    drawing_pending: std::collections::VecDeque<otrios_interfaces::drawing::Command>,
    pending_since: Option<u64>,
    dispatch: DispatchPolicy,
    clock: u64,
    last_issue: Option<u64>,
    deadline: Option<u64>,
    flight: Option<Flight>,
    acknowledged: u64,
    slot: Option<usize>,
    ack: Option<(Cursor, merkle::Hash)>,
    hello_sent: bool,
    resync: bool,
}
impl StateAdapter {
    pub fn new(schema: StateSchema, scope: &str, data: &[u8], writer: [u8; 16]) -> Result<Self> {
        validate_schema(&schema)?;
        let selection = StateSelection::all(&schema);
        Self::with_selection(schema, scope, data, writer, selection)
    }
    pub fn for_ui(ui: &Ui, scope: &str, data: &[u8], writer: [u8; 16]) -> Result<Self> {
        let admitted = super::oib::graph::materialize(ui)?;
        let ui = &admitted;
        let mut result = Self::with_selection(
            ui.state_schema.clone(),
            scope,
            data,
            writer,
            StateSelection::from_ui(ui)?,
        )?;
        if super::oib::seed(ui).is_some()
            && !data.is_empty()
            && result.doc.tree.subtree(&[4, 0]).is_err()
        {
            return Err("Missing admitted OIB state".into());
        }
        result.doc.configure_oib(ui)?;
        result.doc.configure_drawing(ui)?;
        Ok(result)
    }
    fn with_selection(
        schema: StateSchema,
        scope: &str,
        data: &[u8],
        writer: [u8; 16],
        selection: StateSelection,
    ) -> Result<Self> {
        let transport = !data.is_empty() && decode_state_response(data).is_ok();
        let mut doc = if data.is_empty() || transport {
            Document::new(schema, scope)?
        } else {
            Document::load(schema, scope, data)?
        };
        doc.required_fields = selection.fields;
        let mut result = Self {
            doc,
            oib_style_mode: otrios_interfaces::oib::styles::Mode::Dark,
            read_only: false,
            writer,
            replica: None,
            pending: BTreeMap::new(),
            pending_since: None,
            dispatch: DispatchPolicy::default(),
            clock: 0,
            last_issue: None,
            deadline: None,
            flight: None,
            drawing_pending: Default::default(),
            acknowledged: 0,
            slot: None,
            ack: None,
            hello_sent: false,
            resync: false,
        };
        if transport {
            result.receive(data)?;
        }
        Ok(result)
    }
    /// A RAM-only fixture for Designer Test. Transport ownership, receipts and
    /// queued authority commands stay on the original adapter. This adapter is
    /// never passed to generate/receive; its bounded intent overlay is local.
    pub(in crate::canvas) fn preview_clone(&self) -> Self {
        let mut pending = self
            .flight
            .as_ref()
            .map_or_else(BTreeMap::new, |f| f.values.iter().cloned().collect());
        pending.extend(self.pending.clone());
        Self {
            doc: self.doc.clone(),
            oib_style_mode: self.oib_style_mode,
            read_only: false,
            writer: self.writer,
            replica: None,
            pending,
            pending_since: None,
            dispatch: self.dispatch,
            clock: self.clock,
            last_issue: None,
            deadline: None,
            flight: None,
            drawing_pending: Default::default(),
            acknowledged: 0,
            slot: None,
            ack: None,
            hello_sent: true,
            resync: false,
        }
    }
    pub fn restore_pending(&mut self, old: &Self) -> Result<()> {
        if self.read_only {
            return Ok(());
        }
        if self.writer != old.writer || self.doc.scope != old.doc.scope {
            return Err("Pending intent scope mismatch".into());
        }
        self.pending = old.pending.clone();
        self.drawing_pending = old.drawing_pending.clone();
        self.pending_since = old.pending_since;
        self.dispatch = old.dispatch;
        self.clock = old.clock;
        self.last_issue = old.last_issue;
        self.deadline = old.deadline;
        self.flight = old.flight.clone();
        if let Some(f) = &mut self.flight {
            f.sent = false;
        }
        self.reconcile()?;
        Ok(())
    }
    fn reconcile(&mut self) -> Result<()> {
        if self.replica.is_some()
            && let Some(epoch) = self.flight.as_ref().and_then(|f| f.oib_epoch.as_ref())
            && *epoch != self.doc.oib_epoch()?
        {
            self.flight = None;
            self.acknowledged = 0;
        }
        let record = if let Some(slot) = self.slot {
            let record: Receipt = decode(&payload(&self.doc.tree, &path(2, slot))?)?;
            if record.writer != hash(&self.writer) {
                return Err("Writer receipt retired; uncertain intent not replayed".into());
            }
            Some(record)
        } else {
            None
        };
        let sequence = record.as_ref().map_or(0, |r| r.sequence);
        if let Some(flight) = &self.flight
            && let Some(apply) = &flight.oib_apply
            && sequence >= flight.sequence
        {
            let expected = Self::oib_apply_digest(apply)?;
            if record
                .as_ref()
                .and_then(|r| r.apply.as_ref())
                .is_none_or(|r| r.sequence != flight.sequence || r.digest != expected)
            {
                return Err(
                    "Apply receipt identity changed; uncertain working copy retained".into(),
                );
            }
        }
        self.acknowledged = self.acknowledged.max(sequence);
        if self.flight.as_ref().is_some_and(|f| f.sequence <= sequence) {
            self.flight = None;
        }
        Ok(())
    }
    pub fn resume_sequence(&self) -> u64 {
        self.flight.as_ref().map_or(0, |f| f.sequence)
    }
    /// Presentation policy only. The authority independently enforces each write.
    pub fn set_read_only(&mut self, read_only: bool) {
        self.read_only = read_only;
        if read_only {
            self.pending.clear();
            self.drawing_pending.clear();
            self.pending_since = None;
            self.flight = None;
            self.deadline = None;
        }
    }
    pub fn reconnect(&mut self) {
        if let Some(f) = &mut self.flight {
            f.sent = false;
        }
        self.hello_sent = false;
    }
    pub fn confirmed(&self) -> bool {
        self.pending.is_empty()
            && self.drawing_pending.is_empty()
            && self.flight.is_none()
            && self.replica.is_some()
    }
    pub fn schema(&self) -> &StateSchema {
        self.doc.schema()
    }
    pub fn value(&self, id: u16) -> Result<u16> {
        match self.typed_value(id)? {
            Value::Number(n) => Ok(n as u16),
            _ => Err("Not a normalized number".into()),
        }
    }
    pub fn typed_value(&self, id: u16) -> Result<Value> {
        self.pending
            .get(&id)
            .or_else(|| {
                self.flight
                    .as_ref()
                    .and_then(|f| f.values.iter().find(|(k, _)| *k == id).map(|(_, v)| v))
            })
            .cloned()
            .map(Ok)
            .unwrap_or_else(|| self.doc.typed_value(id))
    }
    pub fn set_wall_time(&mut self, time: i64) {
        self.doc.set_wall_time(time);
    }
    pub fn signal(&self, id: u16, time: i64, seconds: u32) -> Vec<[f32; 2]> {
        self.doc.signal(id, time, seconds)
    }
    pub fn set(&mut self, values: &[(u16, u16)]) -> Result<bool> {
        self.set_typed(
            &values
                .iter()
                .map(|(id, v)| (*id, Value::Number(f32::from(*v))))
                .collect::<Vec<_>>(),
        )
    }
    pub fn set_dispatch_policy(&mut self, policy: DispatchPolicy) {
        self.dispatch = policy;
        if let Some(deadline) = &mut self.deadline {
            *deadline = (*deadline).min(self.last_issue.map_or(self.clock, |at| {
                at.saturating_add(policy.interval_ms).max(self.clock)
            }));
        }
    }
    /// Host monotonic milliseconds; backwards samples cannot postpone a batch.
    pub fn advance(&mut self, now: u64) {
        self.clock = self.clock.max(now);
    }
    pub fn pending_count(&self) -> usize {
        self.pending.len()
            + self.drawing_pending.len()
            + self.flight.as_ref().map_or(0, |f| {
                f.values.len()
                    + usize::from(f.drawing.is_some())
                    + f.oib.len()
                    + usize::from(f.oib_instance.is_some())
                    + usize::from(f.oib_apply.is_some())
            })
    }
    pub fn state_usage(&self) -> StateUsage {
        StateUsage {
            selected_nodes: self.doc.tree.node_count(),
            selected_canonical_bytes: self.doc.tree.canonical_bytes(),
            replica_root_shared: self
                .replica
                .as_ref()
                .and_then(|r| r.snapshot())
                .is_some_and(|tree| tree.shares_root(&self.doc.tree)),
        }
    }
    pub fn dispatch_usage(&self) -> DispatchUsage {
        DispatchUsage {
            pending_fields: self.pending.len() + self.drawing_pending.len(),
            issued_fields: self.flight.as_ref().map_or(0, |f| {
                f.values.len()
                    + usize::from(f.drawing.is_some())
                    + f.oib.len()
                    + usize::from(f.oib_instance.is_some())
                    + usize::from(f.oib_apply.is_some())
            }),
            pending_payload_bytes: self
                .pending
                .values()
                .map(value_payload_bytes)
                .sum::<usize>()
                + self
                    .drawing_pending
                    .iter()
                    .map(drawing::command_bytes)
                    .sum::<usize>(),
            issued_payload_bytes: self.flight.as_ref().map_or(0, |f| {
                f.values
                    .iter()
                    .map(|(_, v)| value_payload_bytes(v))
                    .sum::<usize>()
                    + f.drawing.as_ref().map_or(0, drawing::command_bytes)
            }),
            pending_age_ms: self.pending_since.map(|at| self.clock.saturating_sub(at)),
            issued_age_ms: self
                .flight
                .as_ref()
                .map(|f| self.clock.saturating_sub(f.issued_at)),
            ready_in_ms: self.deadline.map(|at| at.saturating_sub(self.clock)),
        }
    }
    /// Finish a gesture immediately; acknowledgements and replay bypass this timer.
    pub fn flush_pending(&mut self) {
        self.deadline = (!self.pending.is_empty()).then_some(self.clock);
    }
    pub fn defer(&mut self, values: &[(u16, u16)]) -> Result<bool> {
        if values.len() > MAX_FIELDS {
            return Err("Canvas command batch limit".into());
        }
        // Bounded numeric staging uses stack storage, not a Vec per touch sample.
        let mut numeric: [(u16, Value); MAX_FIELDS] =
            std::array::from_fn(|_| (0, Value::Number(0.)));
        for ((id, number), slot) in values.iter().zip(&mut numeric) {
            *slot = (*id, Value::Number(f32::from(*number)));
        }
        self.defer_typed(&numeric[..values.len()])
    }
    /// Stage an already typed component result with ordinary gesture coalescing.
    pub fn defer_typed(&mut self, values: &[(u16, Value)]) -> Result<bool> {
        let changed = self.queue(values)?;
        if changed && self.deadline.is_none() {
            self.deadline = Some(self.last_issue.map_or(self.clock, |at| {
                at.saturating_add(self.dispatch.interval_ms).max(self.clock)
            }));
        }
        if self.pending.len() >= self.dispatch.max_fields {
            self.flush_pending();
        }
        Ok(changed)
    }
    pub fn set_typed(&mut self, values: &[(u16, Value)]) -> Result<bool> {
        let changed = self.queue(values)?;
        if changed {
            self.flush_pending();
        }
        Ok(changed)
    }
    fn queue(&mut self, values: &[(u16, Value)]) -> Result<bool> {
        if self.read_only {
            return Ok(false);
        }
        self.doc.validate_commands(values, false)?;
        // Check the whole candidate before copying payloads into the queue or
        // changing the overlay. Replacement frees its previous pending payload in this budget;
        // immutable issued values remain charged until durably confirmed.
        let usage = self.dispatch_usage();
        let mut retained = usage.pending_payload_bytes + usage.issued_payload_bytes;
        let mut changed = 0_u64;
        for (index, (id, value)) in values.iter().enumerate() {
            if self.typed_value(*id)? == *value {
                continue;
            }
            changed |= 1 << index;
            retained -= self.pending.get(id).map_or(0, value_payload_bytes);
            retained += value_payload_bytes(value);
        }
        if retained > MAX_INTENT_PAYLOAD_BYTES {
            return Err("Canvas RAM intent payload limit".into());
        }
        for (index, (id, value)) in values.iter().enumerate() {
            if changed & (1 << index) != 0 {
                self.pending.insert(*id, value.clone());
                self.pending_since.get_or_insert(self.clock);
            }
        }
        Ok(changed != 0)
    }
    pub fn generate(&mut self) -> Result<Option<Vec<u8>>> {
        if std::mem::take(&mut self.resync) {
            return encode_state_request(&StateRequest::Resync).map(Some);
        }
        if let Some((c, root)) = self.ack.take() {
            return encode_state_request(&StateRequest::Ack {
                authority: c.epoch,
                lease: c.lease,
                sequence: c.sequence,
                root: root.to_vec(),
            })
            .map(Some);
        }
        if self.replica.is_none() {
            if self.hello_sent {
                return Ok(None);
            }
            self.hello_sent = true;
            return encode_state_request(&StateRequest::Hello {
                writer: self.writer.to_vec(),
                resume: self.resume_sequence(),
            })
            .map(Some);
        }
        if self.flight.is_none()
            && let Some(command) = self.drawing_pending.pop_front()
        {
            self.flight = Some(Flight {
                drawing: Some(command),
                oib_apply: None,
                oib_epoch: None,
                oib: vec![],
                oib_instance: None,
                sequence: self
                    .acknowledged
                    .checked_add(1)
                    .ok_or("Drawing sequence exhausted")?,
                values: vec![],
                sent: false,
                issued_at: self.clock,
            });
        }
        if self.flight.is_none() && !self.pending.is_empty() {
            if self.deadline.is_some_and(|at| self.clock < at) {
                return Ok(None);
            }
            self.deadline = None;
            self.last_issue = Some(self.clock);
            self.pending_since = None;
            let values = std::mem::take(&mut self.pending).into_iter().collect();
            self.flight = Some(Flight {
                drawing: None,
                oib_apply: None,
                oib_epoch: None,
                sequence: self
                    .acknowledged
                    .checked_add(1)
                    .ok_or("Intent sequence exhausted")?,
                values,
                oib: vec![],
                oib_instance: None,
                sent: false,
                issued_at: self.clock,
            });
        }
        if let Some(f) = &mut self.flight
            && !f.sent
        {
            f.sent = true;
            if let Some(command) = &f.drawing {
                return encode_state_request(&StateRequest::Drawing {
                    sequence: f.sequence,
                    command: command.clone(),
                })
                .map(Some);
            }
            if let Some(apply) = &f.oib_apply {
                return encode_state_request(&StateRequest::OibApply {
                    sequence: f.sequence,
                    apply: apply.clone(),
                })
                .map(Some);
            }
            if let Some(operation) = &f.oib_instance {
                return encode_state_request(&StateRequest::OibInstance {
                    epoch: f.oib_epoch.clone().ok_or("Missing captured OIB epoch")?,
                    sequence: f.sequence,
                    operation: operation.clone(),
                })
                .map(Some);
            }
            if !f.oib.is_empty() {
                return encode_state_request(&StateRequest::OibWrite {
                    epoch: f.oib_epoch.clone().ok_or("Missing captured OIB epoch")?,
                    sequence: f.sequence,
                    changes: f.oib.clone(),
                })
                .map(Some);
            }
            return encode_state_request(&StateRequest::Write {
                sequence: f.sequence,
                values: f.values.clone(),
            })
            .map(Some);
        }
        Ok(None)
    }
    pub fn receive(&mut self, data: &[u8]) -> Result<bool> {
        let _profile = crate::canvas::profiling::span("state.adapter.receive");
        let response = decode_state_response(data)?;
        let mounting = matches!(response, StateResponse::Mount { .. });
        let (mut replica, frame) = match response {
            StateResponse::Mount {
                authority,
                lease,
                frame,
            } => (
                merkle::Replica::for_lease(authority, lease, vec![]).map_err(err)?,
                frame,
            ),
            StateResponse::Update { frame } => (
                self.replica.clone().ok_or("State update before mount")?,
                frame,
            ),
        };
        match replica.apply(&frame) {
            Ok(_) => {}
            Err(merkle::Error::ResyncRequired) => {
                self.resync = true;
                if let Some(f) = &mut self.flight {
                    f.sent = false;
                }
                return Ok(false);
            }
            Err(e) => return Err(err(e)),
        }
        let tree = replica.snapshot().ok_or("Missing Canvas subtree")?.clone();
        let old = self.doc.tree.hash();
        let mut next = if mounting {
            Document::from_tree_with_fields(
                self.doc.schema.as_ref().clone(),
                &self.doc.scope,
                tree,
                self.doc.required_fields,
                true,
            )?
        } else {
            self.doc.validate_changed(&tree)?;
            let mut next = self.doc.clone();
            next.tree = tree;
            next
        };
        if mounting {
            self.slot = next.receipt(&self.writer)?.map(|(slot, _)| slot);
        }
        if let Some(ui) = &self.doc.oib_ui {
            if mounting {
                next.configure_oib(ui)?;
            } else {
                // validate_changed already checked immutable seed identity and
                // the active closure against this admitted UI. A property delta
                // is not another package admission or seed migration.
                if self.doc.tree.subtree(&[4, 0]).ok().map(|tree| tree.hash())
                    != next.tree.subtree(&[4, 0]).ok().map(|tree| tree.hash())
                {
                    next.oib_reconcile_ui()?;
                }
            }
        }
        if mounting && self.replica.is_some() && next.actor != self.doc.actor {
            // A fresh collection may discard unconfirmed RAM intents. Never
            // rebase an old document's work onto a new incarnation.
            self.flight = None;
            self.pending.clear();
            self.drawing_pending.clear();
            self.pending_since = None;
            self.deadline = None;
            self.acknowledged = 0;
        }
        next.drawing_enabled = self.doc.drawing_enabled;
        next.wall = self.doc.wall;
        let cursor = replica.cursor().ok_or("Missing state cursor")?;
        self.ack = Some((cursor, next.tree.hash()));
        self.doc = next;
        self.replica = Some(replica);
        self.hello_sent = true;
        self.reconcile()?;
        Ok(old != self.doc.tree.hash())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn schema() -> StateSchema {
        StateSchema {
            id: "merkle-adapter-test-v1".into(),
            fields: vec![
                Field {
                    id: 1,
                    name: "one".into(),
                    default: Value::Number(0.),
                    writable: true,
                },
                Field {
                    id: 2,
                    name: "two".into(),
                    default: Value::Text("seed".into()),
                    writable: true,
                },
                Field {
                    id: 3,
                    name: "authority".into(),
                    default: Value::Boolean(false),
                    writable: false,
                },
            ],
        }
    }
    fn client(id: u8) -> StateAdapter {
        StateAdapter::new(schema(), "test", &[], [id; 16]).unwrap()
    }
    fn pump(doc: &mut Document, s: &mut Session, c: &mut StateAdapter) {
        for _ in 0..20 {
            let mut progress = false;
            while let Some(b) = c.generate().unwrap() {
                doc.receive(s, &b).unwrap();
                progress = true;
            }
            if let Some(b) = doc.generate(s).unwrap() {
                c.receive(&b).unwrap();
                progress = true;
            }
            if !progress {
                assert!(c.confirmed());
                return;
            }
        }
        panic!("adapter did not settle");
    }
    #[test]
    fn resource_accounting_tracks_shared_authority_and_separate_ram_intents() {
        let mut doc = Document::new(schema(), "test").unwrap();
        let mut client = client(1);
        let mut session = Session::default();
        assert!(!client.state_usage().replica_root_shared);
        pump(&mut doc, &mut session, &mut client);
        let state = client.state_usage();
        assert!(state.replica_root_shared);
        assert!(state.selected_nodes > 0 && state.selected_canonical_bytes > 0);
        client.advance(100);
        client.defer(&[(1, 500)]).unwrap();
        assert_eq!(
            client.state_usage(),
            state,
            "RAM intents do not edit the authoritative snapshot"
        );
        assert_eq!(client.dispatch_usage().pending_payload_bytes, 4);
        pump(&mut doc, &mut session, &mut client);
        assert!(client.state_usage().replica_root_shared);
        assert_eq!(client.dispatch_usage(), DispatchUsage::default());
    }
    #[test]
    fn dispatch_deadline_coalesces_without_postponing_and_control_bypasses_it() {
        let mut doc = Document::new(schema(), "test").unwrap();
        let mut c = client(1);
        let mut session = Session::default();
        pump(&mut doc, &mut session, &mut c);
        c.advance(100);
        c.defer(&[(1, 100)]).unwrap();
        let first = c.generate().unwrap().unwrap();
        assert!(matches!(
            decode_state_request(&first).unwrap(),
            StateRequest::Write { sequence: 1, .. }
        ));
        doc.receive(&mut session, &first).unwrap();
        c.receive(&doc.generate(&mut session).unwrap().unwrap())
            .unwrap();
        c.advance(101);
        c.defer(&[(1, 200)]).unwrap();
        let ack = c.generate().unwrap().unwrap();
        assert!(
            matches!(
                decode_state_request(&ack).unwrap(),
                StateRequest::Ack { .. }
            ),
            "ACK bypasses a deferred write"
        );
        doc.receive(&mut session, &ack).unwrap();
        assert!(c.generate().unwrap().is_none());
        c.advance(120);
        c.defer(&[(1, 700)]).unwrap();
        c.advance(132);
        assert!(c.generate().unwrap().is_none());
        c.advance(133);
        let next = c.generate().unwrap().unwrap();
        assert!(
            matches!(decode_state_request(&next).unwrap(), StateRequest::Write { sequence: 2, values } if values == vec![(1, Value::Number(700.))])
        );
        doc.receive(&mut session, &next).unwrap();
        c.receive(&doc.generate(&mut session).unwrap().unwrap())
            .unwrap();
        // Explicit final release must not wait for another 33 ms interval.
        c.advance(134);
        c.defer(&[(1, 900)]).unwrap();
        c.flush_pending();
        pump(&mut doc, &mut session, &mut c);
        assert_eq!(doc.value(1).unwrap(), 900);
        // A new idle gesture does not inherit an old force-flush flag.
        c.flush_pending();
        c.advance(135);
        c.defer(&[(1, 800)]).unwrap();
        c.advance(1);
        assert!(c.generate().unwrap().is_none());
        c.advance(167);
        pump(&mut doc, &mut session, &mut c);
        assert_eq!(doc.value(1).unwrap(), 800);
    }
    #[test]
    fn dispatch_keeps_issued_replay_atomic_and_rebases_the_latest_unsent_value() {
        let mut doc = Document::new(schema(), "test").unwrap();
        let mut c = client(1);
        let mut session = Session::default();
        pump(&mut doc, &mut session, &mut c);
        c.set_dispatch_policy(DispatchPolicy::new(100, 1).unwrap());
        c.defer(&[(1, 100)]).unwrap();
        let issued = c.generate().unwrap().unwrap();
        c.advance(1);
        c.defer(&[(1, 900)]).unwrap();
        assert_eq!(c.pending_count(), 2);
        assert!(c.generate().unwrap().is_none(), "one uncertain write only");
        c.reconnect();
        let replay = c.generate().unwrap().unwrap();
        assert_eq!(replay, issued, "issued values/sequence are immutable");
        doc.receive(&mut session, &replay).unwrap();
        c.receive(&doc.generate(&mut session).unwrap().unwrap())
            .unwrap();
        let ack = c.generate().unwrap().unwrap();
        assert!(matches!(
            decode_state_request(&ack).unwrap(),
            StateRequest::Ack { .. }
        ));
        // The configured field threshold flushes the whole queued assignment.
        let latest = c.generate().unwrap().unwrap();
        assert!(
            matches!(decode_state_request(&latest).unwrap(), StateRequest::Write { sequence: 2, values } if values == vec![(1,Value::Number(900.))])
        );
        assert!(DispatchPolicy::new(1001, 1).is_err());
        assert!(DispatchPolicy::new(1, 0).is_err());
        assert!(DispatchPolicy::new(1, MAX_FIELDS + 1).is_err());
    }
    #[test]
    fn dispatch_accounting_keeps_original_age_across_coalescing_replay_and_restore() {
        let mut doc = Document::new(schema(), "test").unwrap();
        let mut c = client(1);
        let mut session = Session::default();
        pump(&mut doc, &mut session, &mut c);
        c.advance(100);
        c.defer(&[(1, 100)]).unwrap();
        let issued = c.generate().unwrap().unwrap();
        c.advance(110);
        c.defer(&[(1, 200)]).unwrap();
        c.advance(120);
        c.defer(&[(1, 300)]).unwrap();
        let usage = c.dispatch_usage();
        assert_eq!(usage.pending_fields, 1);
        assert_eq!(usage.issued_fields, 1);
        assert_eq!(usage.pending_payload_bytes, 4);
        assert_eq!(usage.issued_payload_bytes, 4);
        assert_eq!(usage.pending_age_ms, Some(10));
        assert_eq!(usage.issued_age_ms, Some(20));
        assert_eq!(usage.ready_in_ms, Some(13));
        c.reconnect();
        assert_eq!(c.generate().unwrap().unwrap(), issued);
        assert_eq!(
            c.dispatch_usage(),
            usage,
            "replay cannot reset measured age"
        );
        let mut restored = client(1);
        restored.restore_pending(&c).unwrap();
        assert_eq!(restored.dispatch_usage(), usage);
        doc.receive(&mut session, &issued).unwrap();
        c.advance(140);
        c.flush_pending();
        pump(&mut doc, &mut session, &mut c);
        assert_eq!(c.dispatch_usage(), DispatchUsage::default());
        assert_eq!(doc.value(1).unwrap(), 300);
    }
    #[test]
    fn intent_payload_budget_checks_a_whole_batch_before_mutation_and_counts_flight() {
        let schema = StateSchema {
            id: "large-intents".into(),
            fields: (1..=18)
                .map(|id| Field {
                    id,
                    name: format!("series-{id}"),
                    default: Value::TimedSeries(vec![]),
                    writable: true,
                })
                .collect(),
        };
        let mut doc = Document::new(schema.clone(), "budget").unwrap();
        let mut c = StateAdapter::new(schema, "budget", &[], [1; 16]).unwrap();
        let mut session = Session::default();
        pump(&mut doc, &mut session, &mut c);

        let large = Value::TimedSeries(vec![[0., 1.]; MAX_SERIES_POINTS]);
        let assignments: Vec<_> = (1..=17).map(|id| (id, large.clone())).collect();
        assert!(c.set_typed(&assignments).is_err());
        assert_eq!(c.dispatch_usage(), DispatchUsage::default());
        assert_eq!(c.typed_value(1).unwrap(), Value::TimedSeries(vec![]));
        c.set_typed(&assignments[..16]).unwrap();
        assert_eq!(
            c.dispatch_usage().pending_payload_bytes,
            16 * MAX_SERIES_POINTS * 8
        );
        let issued = c.generate().unwrap().unwrap();
        assert_eq!(c.dispatch_usage().issued_fields, 16);
        assert!(c.set_typed(&[(17, large.clone())]).is_err());
        assert_eq!(c.dispatch_usage().pending_fields, 0);
        // A no-op against the issued overlay consumes no extra budget.
        assert!(!c.set_typed(&assignments[..16]).unwrap());
        doc.receive(&mut session, &issued).unwrap();
        pump(&mut doc, &mut session, &mut c);
        assert_eq!(c.dispatch_usage(), DispatchUsage::default());
        c.set_typed(&[(17, large)]).unwrap();
        assert_eq!(c.dispatch_usage().pending_fields, 1);
    }
    #[test]
    fn read_admission_of_editable_documents_has_no_receipts_or_write_capability() {
        let schema = StateSchema {
            id: "editable".into(),
            fields: vec![Field {
                id: 1,
                name: "value".into(),
                default: Value::Number(0.),
                writable: true,
            }],
        };
        let mut doc = Document::new(schema, "read-admission").unwrap();
        let original = doc.save().unwrap();
        for id in 0..1030_u64 {
            let mut writer = [0; 16];
            writer[..8].copy_from_slice(&id.to_le_bytes());
            let mut session = doc.open_read_session(&writer).unwrap();
            assert!(session.slot.is_none());
            assert!(doc.generate(&mut session).unwrap().is_some());
            let write = encode_state_request(&StateRequest::Write {
                sequence: 1,
                values: vec![(1, Value::Number(99.))],
            })
            .unwrap();
            assert!(doc.receive(&mut session, &write).is_err());
            let hello = encode_state_request(&StateRequest::Hello {
                writer: writer.to_vec(),
                resume: 0,
            })
            .unwrap();
            assert!(doc.receive(&mut session, &hello).is_err());
        }
        assert_eq!(doc.save().unwrap(), original);
        assert!(doc.receipts().unwrap().is_empty());
    }

    #[test]
    fn read_only_leases_never_allocate_durable_receipts_and_still_follow_authority_updates() {
        let schema = StateSchema {
            id: "read-only".into(),
            fields: vec![Field {
                id: 1,
                name: "status".into(),
                default: Value::Number(0.),
                writable: false,
            }],
        };
        let mut doc = Document::new(schema.clone(), "read-only").unwrap();
        let root = doc.root_hash();
        let saved = doc.save().unwrap();
        for id in 0..1030_u64 {
            let mut writer = [0; 16];
            writer[..8].copy_from_slice(&id.to_le_bytes());
            let (mut session, changed) = doc.open_session(&writer, 0).unwrap();
            assert!(!changed);
            assert!(session.slot.is_none());
            let mounted = doc.generate(&mut session).unwrap().unwrap();
            assert!(
                doc.generate(&mut session).unwrap().is_none(),
                "mounted bytes are already in flight"
            );
            let mut client =
                StateAdapter::new(schema.clone(), "read-only", &mounted, writer).unwrap();
            assert!(client.confirmed());
            assert_eq!(client.value(1).unwrap(), 0);
            assert!(client.set(&[(1, 900)]).is_err());
            doc.receive(&mut session, &client.generate().unwrap().unwrap())
                .unwrap();
            assert!(doc.generate(&mut session).unwrap().is_none());
        }
        assert_eq!(doc.root_hash(), root);
        assert_eq!(doc.save().unwrap(), saved);
        assert!(doc.receipts().unwrap().is_empty());
        assert!(
            doc.open_session(&[8; 16], 1).is_err(),
            "no uncertain write can resume in a read-only scope"
        );
        let (mut session, _) = doc.open_session(&[9; 16], 0).unwrap();
        let mut client = StateAdapter::new(
            schema,
            "read-only",
            &doc.generate(&mut session).unwrap().unwrap(),
            [9; 16],
        )
        .unwrap();
        doc.receive(&mut session, &client.generate().unwrap().unwrap())
            .unwrap();
        doc.set_typed_authority(&[(1, Value::Number(123.))])
            .unwrap();
        client
            .receive(&doc.generate(&mut session).unwrap().unwrap())
            .unwrap();
        assert_eq!(client.value(1).unwrap(), 123);
        assert!(client.confirmed());
    }
    #[test]
    fn ram_pending_writes_coalesce_and_receipts_survive_durable_reload() {
        let mut doc = Document::new(schema(), "test").unwrap();
        let mut c = client(1);
        let mut s = Session::default();
        pump(&mut doc, &mut s, &mut c);
        c.set(&[(1, 100)]).unwrap();
        c.set(&[(1, 700)]).unwrap();
        assert_eq!(doc.value(1).unwrap(), 0);
        assert_eq!(c.value(1).unwrap(), 700);
        assert!(!c.confirmed());
        pump(&mut doc, &mut s, &mut c);
        assert_eq!(doc.value(1).unwrap(), 700);
        assert_eq!(doc.receipt(&[1; 16]).unwrap().unwrap().1.sequence, 1);
        let restored = Document::load(schema(), "test", &doc.save().unwrap()).unwrap();
        assert_eq!(restored.value(1).unwrap(), 700);
        assert_eq!(restored.receipt(&[1; 16]).unwrap().unwrap().1.sequence, 1);
    }
    #[test]
    fn lost_ack_reconnect_does_not_replay_over_a_newer_peer_write() {
        let mut doc = Document::new(schema(), "test").unwrap();
        let mut a = client(1);
        let mut b = client(2);
        let mut sa = Session::default();
        let mut sb = Session::default();
        pump(&mut doc, &mut sa, &mut a);
        pump(&mut doc, &mut sb, &mut b);
        a.set(&[(1, 300)]).unwrap();
        let intent = a.generate().unwrap().unwrap();
        doc.receive(&mut sa, &intent).unwrap();
        assert!(!a.confirmed());
        b.set(&[(1, 900)]).unwrap();
        pump(&mut doc, &mut sb, &mut b);
        assert_eq!(doc.value(1).unwrap(), 900);
        let persisted = doc.save().unwrap();
        let mut restarted = Document::load(schema(), "test", &persisted).unwrap();
        let (mut new_session, _) = restarted
            .open_session(&[1; 16], a.resume_sequence())
            .unwrap();
        let mount = restarted.generate(&mut new_session).unwrap().unwrap();
        let mut resumed = StateAdapter::new(schema(), "test", &mount, [1; 16]).unwrap();
        resumed.restore_pending(&a).unwrap();
        assert_eq!(resumed.value(1).unwrap(), 900);
        assert!(resumed.confirmed());
        pump(&mut restarted, &mut new_session, &mut resumed);
        assert_eq!(restarted.value(1).unwrap(), 900);
        assert!(!doc.receive(&mut sa, &intent).unwrap());
        assert_eq!(doc.value(1).unwrap(), 900);
    }
    #[test]
    fn unaccepted_flight_and_a_newer_ram_edit_rebase_without_dropping_either() {
        let mut doc = Document::new(schema(), "test").unwrap();
        let mut c = client(1);
        let mut s = Session::default();
        pump(&mut doc, &mut s, &mut c);
        c.set(&[(1, 200)]).unwrap();
        let _lost = c.generate().unwrap().unwrap();
        c.set(&[(1, 800)]).unwrap();
        let (mut s, _) = doc.open_session(&[1; 16], c.resume_sequence()).unwrap();
        let mount = doc.generate(&mut s).unwrap().unwrap();
        let mut next = StateAdapter::new(schema(), "test", &mount, [1; 16]).unwrap();
        next.restore_pending(&c).unwrap();
        assert_eq!(next.value(1).unwrap(), 800);
        pump(&mut doc, &mut s, &mut next);
        assert_eq!(doc.value(1).unwrap(), 800);
        assert_eq!(doc.receipt(&[1; 16]).unwrap().unwrap().1.sequence, 2);
    }
    #[test]
    fn all_policy_checks_precede_mutation_including_replayed_or_malformed_batches() {
        let mut doc = Document::new(schema(), "test").unwrap();
        let mut c = client(1);
        let mut s = Session::default();
        pump(&mut doc, &mut s, &mut c);
        let old = doc.save().unwrap();
        for values in [
            vec![(1, Value::Number(200.)), (3, Value::Boolean(true))],
            vec![(1, Value::Text("wrong".into()))],
            vec![(1, Value::Number(1001.))],
            vec![(2, Value::Text("x".repeat(MAX_TEXT_BYTES + 1)))],
            vec![(1, Value::Number(1.)), (1, Value::Number(2.))],
            vec![],
        ] {
            let encoded = encode_state_request(&StateRequest::Write {
                sequence: 1,
                values,
            });
            if let Ok(data) = encoded {
                assert!(doc.receive(&mut s, &data).is_err());
            } else {
                // The packed encoder rejects oversized values before a packet
                // can enter the authority; its state must still be untouched.
            }
            assert_eq!(doc.save().unwrap(), old);
        }
        assert!(
            doc.receive(
                &mut s,
                &encode_state_request(&StateRequest::Hello {
                    writer: vec![2; 16],
                    resume: 0
                })
                .unwrap()
            )
            .is_err()
        );
        c.set(&[(1, 500)]).unwrap();
        let good = c.generate().unwrap().unwrap();
        doc.receive(&mut s, &good).unwrap();
        let committed = doc.save().unwrap();
        let bad = encode_state_request(&StateRequest::Write {
            sequence: 1,
            values: vec![(1, Value::Number(1.))],
        })
        .unwrap();
        assert!(doc.receive(&mut s, &bad).is_err());
        assert_eq!(doc.save().unwrap(), committed);
    }
    #[test]
    fn journal_replay_is_root_chained_and_only_changed_nodes_are_transferred() {
        let mut doc = Document::new(schema(), "test").unwrap();
        let checkpoint = doc.clone();
        let mut c = client(1);
        let mut s = Session::default();
        pump(&mut doc, &mut s, &mut c);
        let admission = doc.journal_delta(&checkpoint).unwrap();
        let before = doc.clone();
        c.set(&[(1, 600)]).unwrap();
        pump(&mut doc, &mut s, &mut c);
        let record = doc.journal_delta(&before).unwrap();
        assert!(record.len() < doc.save().unwrap().len());
        let mut restored = checkpoint;
        restored.replay(&admission).unwrap();
        restored.replay(&record).unwrap();
        assert_eq!(restored.root_hash(), doc.root_hash());
        assert!(restored.replay(&record).is_err());
        let old = restored.root_hash();
        let mut corrupt = record;
        let last = corrupt.len() - 1;
        corrupt[last] ^= 1;
        assert!(restored.replay(&corrupt).is_err());
        assert_eq!(restored.root_hash(), old);
    }
    #[test]
    fn signals_are_bounded_by_server_time_and_expire_without_writing_state() {
        let mut doc = Document::new(schema(), "test").unwrap();
        doc.set_signal_fields(&[1]).unwrap();
        for t in 1..=400 {
            doc.set_wall_time(t);
            doc.set(&[(1, if t % 2 == 0 { 1000 } else { 0 })]).unwrap();
        }
        let signal = doc.signal(1, 400, 300);
        assert!(signal.len() <= 300);
        assert!(signal.len() > 290);
        let before = doc.root_hash();
        assert!(doc.signal(1, 701, 300).is_empty());
        assert_eq!(doc.root_hash(), before);
    }
    #[test]
    fn unrequested_history_is_absent_and_retention_changes_do_not_mutate_old_samples() {
        let mut doc = Document::new(schema(), "test").unwrap();
        doc.set_wall_time(1);
        doc.set(&[(1, 100)]).unwrap();
        assert!(doc.tree.subtree(&[3]).is_err());
        doc.set_signal_fields(&[1, 3]).unwrap();
        doc.set_wall_time(2);
        doc.set(&[(1, 200)]).unwrap();
        doc.set_typed_authority(&[(3, Value::Boolean(true))])
            .unwrap();
        assert_eq!(doc.signal(1, 2, 300).len(), 1);
        assert_eq!(doc.signal(3, 2, 300).len(), 1);
        // Failed policy updates are atomic; a text field cannot request a signal.
        assert!(doc.set_signal_fields(&[2]).is_err());
        doc.set_wall_time(3);
        doc.set(&[(1, 300)]).unwrap();
        assert_eq!(doc.signal(1, 3, 300).len(), 2);
        let old_history = doc.tree.subtree(&[3]).unwrap();
        let checkpoint = doc.save().unwrap();
        let mut restored = Document::load(schema(), "test", &checkpoint).unwrap();
        restored.set_wall_time(4);
        restored.set(&[(1, 400)]).unwrap();
        assert!(!old_history.shares_root(&restored.tree.subtree(&[3]).unwrap()));
        assert_eq!(
            old_history.hash(),
            restored.tree.subtree(&[3]).unwrap().hash()
        );
        doc.set_signal_fields(&[]).unwrap();
        doc.set_wall_time(4);
        doc.set(&[(1, 400)]).unwrap();
        assert!(old_history.shares_root(&doc.tree.subtree(&[3]).unwrap()));
        assert_eq!(doc.signal(1, 4, 300).len(), 2);
    }
    #[test]
    fn writer_capacity_and_expired_uncertain_replays_fail_explicitly() {
        let mut doc = Document::new(schema(), "test").unwrap();
        doc.wall = 100;
        let mut edits = Vec::new();
        for slot in 0..RECEIPTS {
            let token = (slot as u128).to_le_bytes();
            let receipt = Receipt {
                apply: None,
                drawing: None,
                writer: hash(&token),
                sequence: 1,
                digest: vec![0; 32],
                time: 100,
            };
            edits.push(Edit {
                path: path(2, slot),
                schema: doc.extra_schema(2, slot),
                value: Some(bytes(&receipt).unwrap()),
            });
        }
        for chunk in edits.chunks(256) {
            doc.tree = doc.tree.edit(doc.actor, chunk).unwrap().0;
        }
        assert!(doc.open_session(&[255; 16], 0).is_err());
        doc.wall = RESUME_SECONDS + 101;
        assert!(doc.open_session(&0_u128.to_le_bytes(), 1).is_err());
        assert!(doc.open_session(&[255; 16], 0).is_ok());
    }
}
