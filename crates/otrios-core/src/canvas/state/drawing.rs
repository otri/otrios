// SPDX-License-Identifier: LGPL-3.0-only
//! Shared ink lives in the app Merkle tree: ordered identities and reusable live object leaves.
use super::*;
use otrios_interfaces::drawing::{
    COORDINATE_LIMIT, Change, Command, EditResult, MAX_SEGMENTS, Stroke, Value,
};
// One atomic Clear can change every live leaf, the head and the writer receipt.
pub(crate) const MAX_OBJECTS: usize = merkle::MAX_EDITS - 2;
const MAX_DRAWING_POINTS: usize = 12_288;
const MAX_GPU_CHUNKS: usize = 256;
const MAX_PENDING: usize = 65;
const MAX_DELETED: usize = 254;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Head {
    epoch: [u8; 16],
    cursor: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sequence: Option<u64>,
    // A deleted identity retains painter order independently of leaf reuse.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    deleted: Vec<([u8; 16], u64)>,
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    owner: [u8; 32],
    stroke: Stroke,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    order: Option<u64>,
}
#[derive(Clone, Debug, Default)]
pub struct Drawing {
    pub epoch: [u8; 16],
    pub strokes: Vec<Stroke>,
}
pub(super) fn command_bytes(command: &Command) -> usize {
    match command {
        Command::Put(s) => 32 + s.points.len() * 8,
        Command::Clear { .. } => 32,
        Command::Edit { .. } => {
            flexbuffers::to_vec(command).map_or(super::super::MAX_BYTES, |b| b.len())
        }
    }
}
pub fn validate_command(command: &Command) -> Result<()> {
    match command {
        Command::Put(s)
            if s.id == [0; 16]
                || (!s.deleted && s.points.is_empty())
                || s.points.len() > MAX_DRAWING_POINTS
                || s.position
                    .iter()
                    .any(|n| n.unsigned_abs() > COORDINATE_LIMIT as u32)
                || (!s.widths.is_empty() && s.widths.len() != s.points.len())
                || s.widths.iter().any(|n| !(64..=192).contains(n))
                || s.style
                    .as_ref()
                    .is_some_and(|v| v.width == 0 || v.width > 64)
                || s.text.as_ref().is_some_and(|t| {
                    t.value.len() > 4096 || t.size < 8 || t.size > 96 || t.align > 2
                })
                || s.points
                    .iter()
                    .flatten()
                    .any(|n| n.unsigned_abs() > COORDINATE_LIMIT as u32) =>
        {
            Err("Drawing segment exceeds bounds".into())
        }
        Command::Clear { expected, next } if expected == next || *next == [0; 16] => {
            Err("Drawing Clear requires a fresh epoch".into())
        }
        Command::Edit { nonce, changes, .. }
            if *nonce == [0; 16] || changes.is_empty() || changes.len() > MAX_OBJECTS + 1 =>
        {
            Err("Drawing edit bounds".into())
        }
        _ => Ok(()),
    }
}
impl Drawing {
    fn budgets(&self) -> (usize, usize, usize, usize) {
        let (mut points, mut chunks, mut text, mut fragments) = (0, 0, 0, 0);
        for stroke in self.strokes.iter().filter(|s| !s.deleted) {
            points += stroke.points.len();
            if let Some(t) = &stroke.text {
                text += t.value.len();
                fragments += text_fragments(&t.value);
            } else {
                chunks += stroke.points.len().saturating_sub(1).max(1).div_ceil(63);
            }
        }
        (points, chunks, text, fragments)
    }
    pub(crate) fn pen_capacity(&self) -> usize {
        let (points, chunks, _, _) = self.budgets();
        if chunks >= MAX_GPU_CHUNKS
            || self.strokes.iter().filter(|s| !s.deleted).count() >= MAX_OBJECTS
        {
            return 0;
        }
        MAX_DRAWING_POINTS
            .saturating_sub(points)
            .min((MAX_GPU_CHUNKS - chunks) * 63 + 1)
    }
    fn apply(&mut self, command: &Command) {
        match command {
            Command::Clear { expected, next } if self.epoch == *expected => {
                self.epoch = *next;
                self.strokes.clear();
            }
            Command::Put(stroke) if stroke.epoch == self.epoch => {
                if let Some(old) = self.strokes.iter_mut().find(|s| s.id == stroke.id) {
                    if !old.deleted && !stroke.deleted && stroke.points.starts_with(&old.points) {
                        *old = stroke.clone();
                    }
                } else if let Ok((next, _)) = self.edited(&[Change::Create(stroke.clone())]) {
                    *self = next;
                }
            }
            Command::Edit { epoch, changes, .. } if *epoch == self.epoch => {
                if let Ok((next, _)) = self.edited(changes) {
                    *self = next;
                }
            }
            _ => {}
        }
    }
    pub fn edited(&self, changes: &[Change]) -> Result<(Self, Vec<Change>)> {
        let mut next = self.clone();
        let mut positions: BTreeMap<_, _> = next
            .strokes
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id, i))
            .collect();
        let mut inverse = vec![];
        for change in changes {
            match change {
                Change::Epoch { next: epoch } => {
                    if *epoch == [0; 16] || *epoch == next.epoch {
                        return Err("Clear requires a fresh epoch".into());
                    }
                    next.epoch = *epoch;
                    for s in &mut next.strokes {
                        s.epoch = *epoch;
                    }
                    inverse.push(Change::Epoch {
                        next: writer_nonce()?,
                    });
                }
                Change::Create(stroke) => {
                    if stroke.epoch != next.epoch
                        || stroke.deleted
                        || positions.insert(stroke.id, next.strokes.len()).is_some()
                    {
                        return Err("Drawing creation identity changed".into());
                    }
                    inverse.push(Change::Delete {
                        id: stroke.id,
                        expected: None,
                    });
                    next.strokes.push(stroke.clone());
                }
                Change::Restore(stroke) => {
                    if stroke.deleted {
                        return Err("Restoration requires a live object".into());
                    }
                    let old = positions
                        .get(&stroke.id)
                        .and_then(|&i| next.strokes.get_mut(i))
                        .filter(|s| s.deleted)
                        .ok_or("Object is live or its deletion record expired")?;
                    inverse.push(Change::Delete {
                        id: stroke.id,
                        expected: None,
                    });
                    *old = stroke.clone();
                    old.epoch = next.epoch;
                }
                Change::Delete { id, expected } => {
                    let old = positions
                        .get(id)
                        .and_then(|&i| next.strokes.get_mut(i))
                        .filter(|s| !s.deleted)
                        .ok_or("Object was deleted")?;
                    if expected.is_some_and(|h| h != object_hash(old)) {
                        return Err("Object changed during erase".into());
                    }
                    inverse.push(Change::Restore(old.clone()));
                    *old = Stroke {
                        epoch: next.epoch,
                        id: *id,
                        deleted: true,
                        ..Stroke::default()
                    };
                }
                Change::Set {
                    id,
                    expected,
                    value,
                } => {
                    let old = positions
                        .get(id)
                        .and_then(|&i| next.strokes.get_mut(i))
                        .filter(|s| !s.deleted)
                        .ok_or("Object was deleted")?;
                    let current = property(old, value)?;
                    if expected.as_ref().is_some_and(|v| *v != current) {
                        return Err("Property changed during edit".into());
                    }
                    inverse.push(Change::Set {
                        id: *id,
                        expected: None,
                        value: current,
                    });
                    set_property(old, value)?;
                }
            }
        }
        let live = next.strokes.iter().filter(|s| !s.deleted).count();
        if live > MAX_OBJECTS {
            return Err(format!("Drawing is full ({MAX_OBJECTS} objects)"));
        }
        let mut excess = (next.strokes.len() - live).saturating_sub(MAX_DELETED);
        // Never discard a marker required by this batch's own inverse.
        if excess > 0 {
            let previous: std::collections::BTreeSet<_> = self
                .strokes
                .iter()
                .filter(|s| s.deleted)
                .map(|s| s.id)
                .collect();
            next.strokes.retain(|s| {
                if s.deleted && excess > 0 && previous.contains(&s.id) {
                    excess -= 1;
                    false
                } else {
                    true
                }
            });
            if excess != 0 {
                return Err("Too many deletions in one drawing edit".into());
            }
        }
        for stroke in &next.strokes {
            validate_command(&Command::Put(stroke.clone()))?;
        }
        let (points, chunks, text, fragments) = next.budgets();
        if fragments > otrios_interfaces::drawing::MAX_TEXT_FRAGMENTS {
            return Err("Drawing text scene budget exceeded (32 line fragments)".into());
        }
        if points > MAX_DRAWING_POINTS || text > 65536 || chunks > MAX_GPU_CHUNKS {
            return Err("Drawing geometry/text capacity exceeded".into());
        }
        if next.strokes.iter().filter(|s| !s.deleted).any(|s| {
            s.points.iter().any(|p| {
                (0..2).any(|i| {
                    (i64::from(p[i]) + i64::from(s.position[i])).unsigned_abs()
                        > COORDINATE_LIMIT as u64
                })
            })
        }) {
            return Err("Moved object exceeds world bounds".into());
        }
        inverse.reverse();
        Ok((next, inverse))
    }
}
pub fn text_fragments(text: &str) -> usize {
    text.split('\n')
        .map(|line| line.len().max(1).div_ceil(237))
        .sum()
}
pub fn object_hash(s: &Stroke) -> [u8; 32] {
    Sha256::digest(flexbuffers::to_vec(s).expect("bounded drawing object")).into()
}
pub fn property(s: &Stroke, key: &Value) -> Result<Value> {
    let style = s.style.clone().unwrap_or_default();
    Ok(match key {
        Value::Position(_) => Value::Position(s.position),
        Value::Color(_) => Value::Color(style.color),
        Value::Width(_) => Value::Width(style.width),
        Value::Opacity(_) => Value::Opacity(style.opacity),
        Value::Variable(_) => Value::Variable(style.variable),
        Value::Text(_) => Value::Text(s.text.as_ref().ok_or("Not a text object")?.value.clone()),
        Value::Size(_) => Value::Size(s.text.as_ref().ok_or("Not a text object")?.size),
        Value::Align(_) => Value::Align(s.text.as_ref().ok_or("Not a text object")?.align),
    })
}
fn set_property(s: &mut Stroke, value: &Value) -> Result<()> {
    match value {
        Value::Position(v) => s.position = *v,
        Value::Color(v) => s.style.get_or_insert_with(Default::default).color = *v,
        Value::Width(v) => s.style.get_or_insert_with(Default::default).width = *v,
        Value::Opacity(v) => s.style.get_or_insert_with(Default::default).opacity = *v,
        Value::Variable(v) => s.style.get_or_insert_with(Default::default).variable = *v,
        Value::Text(v) => s.text.as_mut().ok_or("Not a text object")?.value = v.clone(),
        Value::Size(v) => s.text.as_mut().ok_or("Not a text object")?.size = *v,
        Value::Align(v) => s.text.as_mut().ok_or("Not a text object")?.align = *v,
    }
    Ok(())
}
struct DrawingIndex {
    board: Drawing,
    // None denotes a deleted identity with no live leaf.
    locations: BTreeMap<[u8; 16], (Option<usize>, u64, [u8; 32])>,
    legacy_slots: Vec<usize>,
}
impl Document {
    pub fn configure_drawing(&mut self, ui: &Ui) -> Result<bool> {
        self.drawing_enabled = matches!(ui.presentation,Some(Presentation::TouchPad{ink:Some(options),..})if options.drawing.is_some());
        if !self.drawing_enabled {
            return Ok(false);
        }
        if payload(&self.tree, &path(5, 0)).is_ok() {
            return Ok(false);
        }
        self.change(
            &[],
            vec![Edit {
                path: path(5, 0),
                schema: self.extra_schema(5, 0),
                value: Some(bytes(&Head {
                    epoch: [0; 16],
                    cursor: 0,
                    sequence: None,
                    deleted: vec![],
                })?),
            }],
        )
    }
    pub fn drawing(&self) -> Result<Drawing> {
        let hash = self.tree.subtree(&[5]).map_err(|e| e.to_string())?.hash();
        if let Some((_, drawing)) = self
            .drawing_cache
            .lock()
            .map_err(|_| "Drawing cache poisoned")?
            .as_ref()
            .filter(|(key, _)| *key == hash)
        {
            return Ok(drawing.clone());
        }
        let _profile = super::super::profiling::span("state.drawing.decode");
        let (_, entries) = self.drawing_entries(&self.tree)?;
        let drawing = entries.board;
        *self
            .drawing_cache
            .lock()
            .map_err(|_| "Drawing cache poisoned")? = Some((hash, drawing.clone()));
        Ok(drawing)
    }
    pub(super) fn validate_drawing(&self, tree: &Snapshot) -> Result<()> {
        self.drawing_entries(tree)?.1.board.edited(&[])?;
        Ok(())
    }
    fn drawing_entries(&self, tree: &Snapshot) -> Result<(Head, DrawingIndex)> {
        let head: Head = decode(&payload(tree, &path(5, 0))?)?;
        if usize::from(head.cursor) >= MAX_SEGMENTS
            || head.deleted.len() > MAX_DELETED
            || (head.sequence.is_none() && !head.deleted.is_empty())
        {
            return Err("Invalid drawing head".into());
        }
        let mut index = DrawingIndex {
            board: Drawing {
                epoch: head.epoch,
                strokes: vec![],
            },
            locations: BTreeMap::new(),
            legacy_slots: vec![],
        };
        let mut orders = std::collections::BTreeSet::new();
        let mut insert = |stroke: Stroke, slot, order, owner| -> Result<()> {
            if stroke.id == [0; 16]
                || head.sequence.is_some_and(|n| order > n)
                || !orders.insert(order)
                || index
                    .locations
                    .insert(stroke.id, (slot, order, owner))
                    .is_some()
            {
                return Err("Invalid drawing identity or order".into());
            }
            index.board.strokes.push(stroke);
            Ok(())
        };
        for &(id, order) in &head.deleted {
            insert(
                Stroke {
                    id,
                    epoch: head.epoch,
                    deleted: true,
                    ..Default::default()
                },
                None,
                order,
                [0; 32],
            )?;
        }
        let branch = tree.subtree(&[5]).map_err(err)?;
        if branch.register().is_some() {
            return Err("Invalid drawing branch".into());
        }
        for bucket in branch.child_keys() {
            if bucket > (MAX_OBJECTS / 32) as u64 {
                return Err("Drawing bucket bound".into());
            }
            let group = branch.subtree(&[bucket]).map_err(err)?;
            if group.register().is_some() {
                return Err("Invalid drawing bucket".into());
            }
            for key in group.child_keys() {
                if key >= 32 {
                    return Err("Drawing key bound".into());
                }
                let slot = (bucket * 32 + key) as usize;
                if slot > MAX_OBJECTS || (head.sequence.is_none() && slot > MAX_SEGMENTS) {
                    return Err("Drawing slot bound".into());
                }
                let leaf = group.subtree(&[key]).map_err(err)?;
                let register = leaf.register().ok_or("Missing drawing register")?;
                if leaf.child_keys().next().is_some()
                    || register.schema() != self.extra_schema(5, slot)
                {
                    return Err("Drawing leaf schema".into());
                }
                if slot == 0 {
                    continue;
                }
                let mut values = register.values();
                let (_, _, raw) = values.next().ok_or("Empty drawing register")?;
                if values.next().is_some() {
                    return Err("Drawing register conflict".into());
                }
                let Some(raw) = raw else { continue };
                let e: Entry = decode(raw)?;
                validate_command(&Command::Put(e.stroke.clone()))?;
                if e.stroke.epoch != head.epoch || e.stroke.deleted {
                    index.legacy_slots.push(slot);
                }
                if e.stroke.epoch != head.epoch {
                    continue;
                }
                let order = if head.sequence.is_some() {
                    e.order.ok_or("Missing drawing order")?
                } else {
                    ((slot - 1 + MAX_SEGMENTS - usize::from(head.cursor)) % MAX_SEGMENTS + 1) as u64
                };
                insert(e.stroke, Some(slot), order, e.owner)?;
            }
        }
        index
            .board
            .strokes
            .sort_by_key(|s| index.locations[&s.id].1);
        Ok((head, index))
    }
    fn drawing_write(&mut self, writer: [u8; 16], command: &Command) -> Result<bool> {
        validate_command(command)?;
        let (head, index) = self.drawing_entries(&self.tree)?;
        let mut after = index.board.clone();
        match command {
            Command::Clear { expected, next } if *expected == head.epoch => {
                after.epoch = *next;
                after.strokes.clear();
            }
            Command::Put(s) if s.epoch == head.epoch => {
                if let Some((_, _, owner)) = index.locations.get(&s.id) {
                    if *owner != <[u8; 32]>::from(Sha256::digest(writer)) {
                        return Err("Drawing segment belongs to another writer".into());
                    }
                    let old = after
                        .strokes
                        .iter_mut()
                        .find(|o| o.id == s.id)
                        .ok_or("Missing drawing object")?;
                    if old.deleted || old.points.starts_with(&s.points) {
                        return Ok(false);
                    }
                    if !s.points.starts_with(&old.points) || s.deleted {
                        return Err("Drawing segments only append".into());
                    }
                    *old = s.clone();
                    after.edited(&[])?;
                } else {
                    after = after.edited(&[Change::Create(s.clone())])?.0;
                }
            }
            _ => return Ok(false),
        }
        let edits = self.drawing_edits(head, &index, &after, writer)?;
        self.change(&[], edits)
    }
    fn drawing_edits(
        &self,
        mut head: Head,
        index: &DrawingIndex,
        after: &Drawing,
        writer: [u8; 16],
    ) -> Result<Vec<Edit>> {
        let legacy = head.sequence.is_none();
        let mut sequence = head.sequence.unwrap_or(MAX_SEGMENTS as u64);
        head.cursor = 0;
        head.epoch = after.epoch;
        head.deleted.clear();
        let old: BTreeMap<_, _> = index.board.strokes.iter().map(|s| (s.id, s)).collect();
        let mut vacant: std::collections::BTreeSet<_> = (1..=MAX_OBJECTS).collect();
        let mut values = BTreeMap::new();
        for &slot in &index.legacy_slots {
            values.insert(slot, None);
        }
        for s in &after.strokes {
            if let Some(&(Some(slot), _, _)) = index.locations.get(&s.id) {
                if !s.deleted {
                    vacant.remove(&slot);
                }
            }
        }
        for &(slot, _, _) in index.locations.values() {
            if let Some(slot) = slot
                && vacant.contains(&slot)
            {
                values.insert(slot, None);
            }
        }
        for stroke in &after.strokes {
            let (slot, order) = if let Some(&(slot, order, _)) = index.locations.get(&stroke.id) {
                (slot, order)
            } else {
                sequence = sequence.checked_add(1).ok_or("Drawing order exhausted")?;
                (None, sequence)
            };
            if stroke.deleted {
                head.deleted.push((stroke.id, order));
                continue;
            }
            if !legacy && old.get(&stroke.id) == Some(&stroke) {
                continue;
            }
            let slot = slot
                .or_else(|| vacant.pop_first())
                .ok_or("Drawing storage full")?;
            values.insert(
                slot,
                Some(bytes(&Entry {
                    owner: Sha256::digest(writer).into(),
                    stroke: stroke.clone(),
                    order: Some(order),
                })?),
            );
        }
        head.sequence = Some(sequence);
        values.insert(0, Some(bytes(&head)?));
        Ok(values
            .into_iter()
            .map(|(slot, value)| Edit {
                path: path(5, slot),
                schema: self.extra_schema(5, slot),
                value,
            })
            .collect())
    }
    pub(super) fn receive_drawing(
        &mut self,
        session: &Session,
        writer: [u8; 16],
        sequence: u64,
        command: Command,
    ) -> Result<bool> {
        if !session.drawing_edit || !self.drawing_enabled {
            return Err("Drawing write requires admitted edit access".into());
        }
        let slot = session.slot.ok_or("Drawing writer receipt missing")?;
        let mut receipt: Receipt = decode(&payload(&self.tree, &path(2, slot))?)?;
        if receipt.writer != hash(&writer) {
            return Err("Drawing writer receipt retired".into());
        }
        let digest = hash(&bytes(&("drawing-v1", &command))?);
        if sequence <= receipt.sequence {
            if sequence != receipt.sequence || receipt.digest != digest {
                return Err("Changed drawing replay".into());
            }
            return Ok(false);
        }
        if sequence
            != receipt
                .sequence
                .checked_add(1)
                .ok_or("Drawing sequence exhausted")?
        {
            return Err("Drawing sequence gap".into());
        }
        let mut candidate = self.clone();
        let mut edits = vec![];
        if let Command::Edit {
            epoch,
            nonce,
            changes,
        } = &command
        {
            validate_command(&command)?;
            let (head, index) = self.drawing_entries(&self.tree)?;
            let board = &index.board;
            let outcome = if *epoch == board.epoch {
                board.edited(changes)
            } else {
                Err("Drawing epoch changed".into())
            };
            let result = match outcome {
                Ok((next, inverse)) => match self.drawing_edits(head, &index, &next, writer) {
                    Ok(changes) => {
                        edits = changes;
                        EditResult {
                            nonce: *nonce,
                            inverse,
                            error: None,
                        }
                    }
                    Err(error) => EditResult {
                        nonce: *nonce,
                        inverse: vec![],
                        error: Some(error),
                    },
                },
                Err(error) => EditResult {
                    nonce: *nonce,
                    inverse: vec![],
                    error: Some(error),
                },
            };
            // The receipt shares the document's 512 KiB ceiling. A separate 4 MiB
            // sum over all writers was unreachable and scanned 1024 slots per edit.
            receipt.drawing = Some(result);
        } else {
            candidate.drawing_write(writer, &command)?;
            receipt.drawing = None;
        }
        receipt.sequence = sequence;
        receipt.digest = digest;
        receipt.time = self.wall;
        let receipt_edit = |r: &Receipt| -> Result<Edit> {
            Ok(Edit {
                path: path(2, slot),
                schema: self.extra_schema(2, slot),
                value: Some(bytes(r)?),
            })
        };
        if let Command::Edit { nonce, .. } = &command
            && bytes(&receipt)?.len() > merkle::MAX_VALUE_BYTES
        {
            edits.clear();
            receipt.drawing = Some(EditResult {
                nonce: *nonce,
                inverse: vec![],
                error: Some("Undo data too large for one edit. Select fewer objects.".into()),
            });
        }
        edits.push(receipt_edit(&receipt)?);
        if let Err(error) = candidate.change(&[], edits) {
            if let Command::Edit { nonce, .. } = &command {
                candidate = self.clone();
                receipt.drawing = Some(EditResult {
                    nonce: *nonce,
                    inverse: vec![],
                    error: Some(error),
                });
                candidate.change(&[], vec![receipt_edit(&receipt)?])?;
            } else {
                return Err(error);
            }
        }
        self.tree = candidate.tree;
        Ok(true)
    }
}
impl StateAdapter {
    pub fn drawing_result(&self) -> Option<EditResult> {
        let slot = self.slot?;
        let raw = payload(&self.doc.tree, &path(2, slot)).ok()?;
        let receipt: Receipt = decode(&raw).ok()?;
        receipt.drawing
    }
    pub(crate) fn drawing_hash(&self) -> Option<merkle::Hash> {
        self.doc.tree.subtree(&[5]).ok().map(|tree| tree.hash())
    }
    pub fn drawing(&self) -> Result<Drawing> {
        let mut result = self.doc.drawing()?;
        if let Some(command) = self.flight.as_ref().and_then(|f| f.drawing.as_ref()) {
            result.apply(command);
        }
        for command in &self.drawing_pending {
            result.apply(command);
        }
        Ok(result)
    }
    pub fn queue_drawing(&mut self, command: Command) -> Result<bool> {
        if self.read_only {
            return Ok(false);
        }
        validate_command(&command)?;
        if matches!(command, Command::Clear { .. }) {
            self.drawing_pending.clear();
        }
        if let Command::Put(s) = &command {
            if let Some(old) = self
                .drawing_pending
                .iter_mut()
                .find(|c| matches!(c,Command::Put(o)if o.id==s.id&&o.epoch==s.epoch))
            {
                *old = command;
                return Ok(true);
            }
        }
        if self.drawing_pending.len() >= MAX_PENDING {
            return Err("Drawing pending budget".into());
        }
        self.drawing_pending.push_back(command);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ui() -> Ui {
        Ui {
            format: "otrios-canvas-v2".into(),
            ui_ref: "app:drawing/ui".into(),
            title: "Drawing".into(),
            state_schema: StateSchema {
                id: "drawing-test-v1".into(),
                fields: vec![],
            },
            layout: vec![],
            selectors: vec![],
            handlers: vec![],
            navigation: vec![],
            behavior: None,
            presentation: Some(Presentation::TouchPad {
                control: 1,
                ink: Some(InkOptions {
                    drawing: Some(otrios_interfaces::drawing::Options {
                        reference: [1280, 800],
                        grid: 80,
                    }),
                    lifetime_ms: None,
                    max_segments: 64,
                    fullscreen: true,
                }),
            }),
        }
    }
    fn pump(doc: &mut Document, s: &mut Session, c: &mut StateAdapter) {
        for _ in 0..30 {
            let mut changed = false;
            while let Some(b) = c.generate().unwrap() {
                doc.receive(s, &b).unwrap();
                changed = true;
            }
            if let Some(b) = doc.generate(s).unwrap() {
                c.receive(&b).unwrap();
                changed = true;
            }
            if !changed {
                return;
            }
        }
        panic!("Drawing sync did not settle");
    }
    #[test]
    fn editor_batches_capture_current_peer_values_and_do_not_publish_partial_conflicts() {
        let ui = ui();
        let mut doc = Document::new(ui.state_schema.clone(), "editor").unwrap();
        doc.configure_drawing(&ui).unwrap();
        let mut a = StateAdapter::for_ui(&ui, "editor", &[], [1; 16]).unwrap();
        let mut b = StateAdapter::for_ui(&ui, "editor", &[], [2; 16]).unwrap();
        let (mut sa, mut sb) = (Session::default(), Session::default());
        pump(&mut doc, &mut sa, &mut a);
        pump(&mut doc, &mut sb, &mut b);
        let run = |client: &mut StateAdapter,
                   session: &mut Session,
                   doc: &mut Document,
                   nonce: u8,
                   changes: Vec<Change>| {
            client
                .queue_drawing(Command::Edit {
                    epoch: [0; 16],
                    nonce: [nonce; 16],
                    changes,
                })
                .unwrap();
            pump(doc, session, client);
            client.drawing_result().unwrap()
        };
        let stroke = Stroke {
            epoch: [0; 16],
            id: [8; 16],
            points: vec![[20, 40], [200, 400]],
            ..Default::default()
        };
        let legacy = bytes(&Entry {
            owner: [0; 32],
            stroke: stroke.clone(),
            order: None,
        })
        .unwrap();
        #[derive(serde::Serialize)]
        struct OldStroke {
            epoch: [u8; 16],
            id: [u8; 16],
            points: Vec<[i32; 2]>,
        }
        #[derive(serde::Serialize)]
        struct OldEntry {
            owner: [u8; 32],
            stroke: OldStroke,
        }
        assert_eq!(
            legacy,
            bytes(&OldEntry {
                owner: [0; 32],
                stroke: OldStroke {
                    epoch: [0; 16],
                    id: [8; 16],
                    points: stroke.points.clone()
                }
            })
            .unwrap(),
            "legacy canonical state needs no destructive rewrite"
        );
        assert!(
            run(&mut a, &mut sa, &mut doc, 1, vec![Change::Create(stroke)])
                .error
                .is_none()
        );
        pump(&mut doc, &mut sb, &mut b);
        let moved = run(
            &mut a,
            &mut sa,
            &mut doc,
            2,
            vec![Change::Set {
                id: [8; 16],
                expected: Some(Value::Position([0, 0])),
                value: Value::Position([80, 0]),
            }],
        );
        pump(&mut doc, &mut sb, &mut b);
        assert!(
            run(
                &mut b,
                &mut sb,
                &mut doc,
                3,
                vec![
                    Change::Set {
                        id: [8; 16],
                        expected: None,
                        value: Value::Position([320, 0])
                    },
                    Change::Set {
                        id: [8; 16],
                        expected: None,
                        value: Value::Color([0, 160, 0])
                    }
                ]
            )
            .error
            .is_none()
        );
        // Alice submits a history inverse before receiving Bob's latest edit.
        let undone = run(&mut a, &mut sa, &mut doc, 4, moved.inverse);
        assert_eq!(doc.drawing().unwrap().strokes[0].position, [0, 0]);
        assert_eq!(
            doc.drawing().unwrap().strokes[0]
                .style
                .as_ref()
                .unwrap()
                .color,
            [0, 160, 0]
        );
        assert!(undone.inverse.iter().any(|c| matches!(
            c,
            Change::Set {
                value: Value::Position([320, 0]),
                ..
            }
        )));
        let redone = run(&mut a, &mut sa, &mut doc, 5, undone.inverse);
        assert_eq!(doc.drawing().unwrap().strokes[0].position, [320, 0]);
        let before = doc.drawing().unwrap().strokes.clone();
        let failed = run(
            &mut a,
            &mut sa,
            &mut doc,
            6,
            vec![
                Change::Set {
                    id: [8; 16],
                    expected: None,
                    value: Value::Color([255, 0, 0]),
                },
                Change::Set {
                    id: [8; 16],
                    expected: Some(Value::Position([0, 0])),
                    value: Value::Position([4, 4]),
                },
            ],
        );
        assert!(failed.error.is_some());
        assert_eq!(doc.drawing().unwrap().strokes, before);
        let deleted = run(
            &mut a,
            &mut sa,
            &mut doc,
            7,
            vec![Change::Delete {
                id: [8; 16],
                expected: None,
            }],
        );
        assert!(doc.drawing().unwrap().strokes[0].deleted);
        assert!(
            run(&mut a, &mut sa, &mut doc, 8, redone.inverse)
                .error
                .is_some(),
            "property undo cannot resurrect a peer-deleted object"
        );
        assert!(
            run(&mut a, &mut sa, &mut doc, 9, deleted.inverse)
                .error
                .is_none()
        );
        let saved = doc.save().unwrap();
        let recovered = Document::load(ui.state_schema.clone(), "editor", &saved).unwrap();
        assert_eq!(recovered.drawing().unwrap().strokes, before);
        let creates = (9..=255)
            .filter(|id| *id != 240)
            .chain(1..=7)
            .map(|id| {
                Change::Create(Stroke {
                    epoch: [0; 16],
                    id: [id; 16],
                    points: vec![[0, 0], [4, 4]],
                    widths: vec![128, 128],
                    style: Some(Default::default()),
                    ..Default::default()
                })
            })
            .collect();
        assert!(run(&mut a, &mut sa, &mut doc, 10, creates).error.is_none());
        assert!(
            run(
                &mut a,
                &mut sa,
                &mut doc,
                11,
                vec![Change::Delete {
                    id: [9; 16],
                    expected: None
                }]
            )
            .error
            .is_none()
        );
        assert!(
            run(
                &mut a,
                &mut sa,
                &mut doc,
                12,
                vec![Change::Create(Stroke {
                    epoch: [0; 16],
                    id: [240; 16],
                    points: vec![[0, 0]],
                    ..Default::default()
                })]
            )
            .error
            .is_none()
        );
        let ordered = doc
            .drawing()
            .unwrap()
            .strokes
            .into_iter()
            .filter(|s| !s.deleted)
            .map(|s| s.id)
            .collect::<Vec<_>>();
        assert_eq!(ordered[0], [8; 16]);
        assert_eq!(ordered[1], [10; 16]);
        assert_eq!(
            ordered.last(),
            Some(&[240; 16]),
            "reusing a deleted slot must not rotate existing painter order"
        );
        assert_eq!(ordered.len(), MAX_OBJECTS);
        let recovered =
            Document::load(ui.state_schema.clone(), "editor", &doc.save().unwrap()).unwrap();
        assert_eq!(
            recovered.drawing().unwrap().strokes,
            doc.drawing().unwrap().strokes
        );
        assert!(
            recovered
                .drawing()
                .unwrap()
                .strokes
                .iter()
                .any(|s| s.id == [9; 16] && s.deleted)
        );
        // Capacity never rotates the first live object or overwrites the marker.
        let extra = Stroke {
            id: [9; 16],
            points: vec![[0, 0]],
            ..Default::default()
        };
        let full = doc.drawing().unwrap();
        assert!(full.edited(&[Change::Restore(extra.clone())]).is_err());
        let (swapped, _) = full
            .edited(&[
                Change::Delete {
                    id: [240; 16],
                    expected: None,
                },
                Change::Restore(extra),
            ])
            .unwrap();
        assert_eq!(swapped.strokes[1].id, [9; 16]);
        assert!(!swapped.strokes[1].deleted);
        assert_eq!(full.pen_capacity(), 0);
        let mut clear = ordered
            .iter()
            .map(|id| Change::Delete {
                id: *id,
                expected: None,
            })
            .collect::<Vec<_>>();
        clear.push(Change::Epoch { next: [99; 16] });
        let cleared = run(&mut a, &mut sa, &mut doc, 13, clear);
        assert_eq!(cleared.error, None);
        assert!(doc.drawing().unwrap().strokes.iter().all(|s| s.deleted));
        b.queue_drawing(Command::Put(Stroke {
            epoch: [0; 16],
            id: [241; 16],
            points: vec![[0, 0]],
            ..Default::default()
        }))
        .unwrap();
        pump(&mut doc, &mut sb, &mut b);
        assert!(doc.drawing().unwrap().strokes.iter().all(|s| s.deleted));
        a.queue_drawing(Command::Edit {
            epoch: [99; 16],
            nonce: [14; 16],
            changes: cleared.inverse,
        })
        .unwrap();
        pump(&mut doc, &mut sa, &mut a);
        assert_eq!(a.drawing_result().unwrap().error, None);
        let restored = doc.drawing().unwrap();
        assert_ne!(restored.epoch, [99; 16]);
        assert_ne!(restored.epoch, [0; 16]);
        assert_eq!(
            restored
                .strokes
                .iter()
                .filter(|s| !s.deleted)
                .map(|s| s.id)
                .collect::<Vec<_>>(),
            ordered
        );
    }
    #[test]
    fn legacy_order_and_deleted_identity_survive_leaf_reuse() {
        let ui = ui();
        let mut doc = Document::new(ui.state_schema.clone(), "legacy").unwrap();
        doc.configure_drawing(&ui).unwrap();
        let stroke = |id| Stroke {
            id: [id; 16],
            points: vec![[1, 2]],
            ..Default::default()
        };
        let edit = |slot, value| Edit {
            path: path(5, slot),
            schema: doc.extra_schema(5, slot),
            value: Some(value),
        };
        // v46 placed a tombstone between two live objects in painter order,
        // even when their physical slots were in the opposite order.
        let mut edits = vec![edit(
            0,
            bytes(&Head {
                epoch: [0; 16],
                cursor: 3,
                sequence: Some(3),
                deleted: vec![],
            })
            .unwrap(),
        )];
        for (slot, id) in [(1, 3), (2, 2), (3, 1)] {
            let mut s = stroke(id);
            if id == 2 {
                s.deleted = true;
                s.points.clear();
            }
            edits.push(edit(
                slot,
                bytes(&Entry {
                    owner: [0; 32],
                    stroke: s,
                    order: Some(id.into()),
                })
                .unwrap(),
            ));
        }
        doc.change(&[], edits).unwrap();
        let mut doc =
            Document::load(ui.state_schema.clone(), "legacy", &doc.save().unwrap()).unwrap();
        let apply = |doc: &mut Document, change| {
            let (head, index) = doc.drawing_entries(&doc.tree).unwrap();
            let after = index.board.edited(&[change]).unwrap().0;
            let edits = doc.drawing_edits(head, &index, &after, [1; 16]).unwrap();
            doc.change(&[], edits).unwrap();
        };
        apply(&mut doc, Change::Create(stroke(4)));
        assert_eq!(
            decode::<Entry>(&payload(&doc.tree, &path(5, 2)).unwrap())
                .unwrap()
                .stroke
                .id,
            [4; 16]
        );
        let mut doc = Document::load(ui.state_schema, "legacy", &doc.save().unwrap()).unwrap();
        apply(&mut doc, Change::Restore(stroke(2)));
        assert_eq!(
            doc.drawing().unwrap().strokes,
            (1..=4).map(stroke).collect::<Vec<_>>()
        );
    }
    #[test]
    fn shared_drawing_merges_writers_clear_fences_old_strokes_and_recovers() {
        let ui = ui();
        let mut doc = Document::new(ui.state_schema.clone(), "drawing").unwrap();
        doc.configure_drawing(&ui).unwrap();
        let mut a = StateAdapter::for_ui(&ui, "drawing", &[], [1; 16]).unwrap();
        let mut b = StateAdapter::for_ui(&ui, "drawing", &[], [2; 16]).unwrap();
        let (mut sa, mut sb) = (Session::default(), Session::default());
        pump(&mut doc, &mut sa, &mut a);
        pump(&mut doc, &mut sb, &mut b);
        let stroke = |id| {
            Command::Put(Stroke {
                epoch: [0; 16],
                id: [id; 16],
                points: vec![[0, 0], [100, 200]],
                ..Stroke::default()
            })
        };
        a.queue_drawing(stroke(1)).unwrap();
        b.queue_drawing(stroke(2)).unwrap();
        pump(&mut doc, &mut sa, &mut a);
        pump(&mut doc, &mut sb, &mut b);
        pump(&mut doc, &mut sa, &mut a);
        assert_eq!(a.drawing().unwrap().strokes.len(), 2);
        assert_eq!(b.drawing().unwrap().strokes.len(), 2);
        let saved = doc.save().unwrap();
        let mut recovered = Document::load(ui.state_schema.clone(), "drawing", &saved).unwrap();
        recovered.configure_drawing(&ui).unwrap();
        assert_eq!(recovered.drawing().unwrap().strokes.len(), 2);
        b.queue_drawing(stroke(3)).unwrap();
        a.queue_drawing(Command::Clear {
            expected: [0; 16],
            next: [9; 16],
        })
        .unwrap();
        pump(&mut doc, &mut sa, &mut a);
        pump(&mut doc, &mut sb, &mut b);
        assert!(doc.drawing().unwrap().strokes.is_empty());
        assert!(b.drawing().unwrap().strokes.is_empty());
        assert_eq!(b.drawing().unwrap().epoch, [9; 16]);
        let mut read = doc.open_read_session(&[3; 16]).unwrap();
        let denied = encode_state_request(&StateRequest::Drawing {
            sequence: 1,
            command: stroke(4),
        })
        .unwrap();
        assert!(doc.receive(&mut read, &denied).is_err());
    }
}
