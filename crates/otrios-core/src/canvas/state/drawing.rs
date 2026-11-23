// SPDX-License-Identifier: LGPL-3.0-only
//! Shared ink lives in the app Merkle tree: one head and one leaf per segment.
use super::*;
use otrios_interfaces::drawing::{
    COORDINATE_LIMIT, Change, Command, EditResult, MAX_SEGMENTS, Stroke, Value,
};
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Head {
    epoch: [u8; 16],
    cursor: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sequence: Option<u64>,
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
                || s.points.len() > 12_288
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
            if *nonce == [0; 16] || changes.is_empty() || changes.len() > 65 =>
        {
            Err("Drawing edit bounds".into())
        }
        _ => Ok(()),
    }
}
impl Drawing {
    fn apply(&mut self, command: &Command) {
        match command {
            Command::Clear { expected, next } if self.epoch == *expected => {
                self.epoch = *next;
                self.strokes.clear();
            }
            Command::Put(stroke) if stroke.epoch == self.epoch => {
                if let Some(old) = self.strokes.iter_mut().find(|s| s.id == stroke.id) {
                    if stroke.points.starts_with(&old.points) {
                        *old = stroke.clone();
                    }
                } else {
                    if self.strokes.len() == MAX_SEGMENTS {
                        self.strokes.remove(0);
                    }
                    self.strokes.push(stroke.clone());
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
                        || next.strokes.iter().any(|s| s.id == stroke.id)
                    {
                        return Err("Drawing creation identity changed".into());
                    }
                    if next.strokes.len() == MAX_SEGMENTS {
                        let free = next
                            .strokes
                            .iter()
                            .position(|s| s.deleted)
                            .ok_or("Drawing is full (64 objects)")?;
                        next.strokes.remove(free);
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
                    let old = next
                        .strokes
                        .iter_mut()
                        .find(|s| s.id == stroke.id && s.deleted)
                        .ok_or("Deleted object's slot has been reused")?;
                    inverse.push(Change::Delete {
                        id: stroke.id,
                        expected: None,
                    });
                    *old = stroke.clone();
                    old.epoch = next.epoch;
                }
                Change::Delete { id, expected } => {
                    let old = next
                        .strokes
                        .iter_mut()
                        .find(|s| s.id == *id && !s.deleted)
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
                    let old = next
                        .strokes
                        .iter_mut()
                        .find(|s| s.id == *id && !s.deleted)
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
        let mut points = 0;
        let mut text = 0;
        let mut chunks = 0;
        let mut fragments = 0;
        for stroke in &next.strokes {
            validate_command(&Command::Put(stroke.clone()))?;
            if !stroke.deleted {
                points += stroke.points.len();
                text += stroke.text.as_ref().map_or(0, |t| t.value.len());
                fragments += stroke.text.as_ref().map_or(0, |t| text_fragments(&t.value));
                if stroke.text.is_none() {
                    chunks += (stroke.points.len().saturating_sub(1).max(1) + 62) / 63;
                }
            }
        }
        if fragments > otrios_interfaces::drawing::MAX_TEXT_FRAGMENTS {
            return Err("Drawing text scene budget exceeded (32 line fragments)".into());
        }
        if points > 12_288 || text > 65536 || chunks > 256 {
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
        let head: Head = decode(&payload(&self.tree, &path(5, 0))?)?;
        let mut strokes = vec![];
        // Ring order keeps the oldest retained segment first.
        for index in 0..MAX_SEGMENTS {
            let slot = (usize::from(head.cursor) + index) % MAX_SEGMENTS + 1;
            if let Ok(raw) = payload(&self.tree, &path(5, slot)) {
                let e: Entry = decode(&raw)?;
                if e.stroke.epoch == head.epoch {
                    strokes.push((e.order.unwrap_or(strokes.len() as u64), e.stroke));
                }
            }
        }
        if head.sequence.is_some() {
            strokes.sort_by_key(|(order, _)| *order);
        }
        let drawing = Drawing {
            epoch: head.epoch,
            strokes: strokes.into_iter().map(|(_, stroke)| stroke).collect(),
        };
        *self
            .drawing_cache
            .lock()
            .map_err(|_| "Drawing cache poisoned")? = Some((hash, drawing.clone()));
        Ok(drawing)
    }
    pub(super) fn validate_drawing(&self, tree: &Snapshot) -> Result<()> {
        let head: Head = decode(&payload(tree, &path(5, 0))?)?;
        if usize::from(head.cursor) >= MAX_SEGMENTS {
            return Err("Drawing cursor bound".into());
        }
        let mut drawing = Drawing {
            epoch: head.epoch,
            strokes: vec![],
        };
        let mut identities = std::collections::BTreeSet::new();
        let mut orders = std::collections::BTreeSet::new();
        let branch = tree.subtree(&[5]).map_err(err)?;
        if branch.register().is_some() {
            return Err("Invalid drawing branch".into());
        }
        for bucket in branch.child_keys() {
            if bucket > 2 {
                return Err("Drawing bucket bound".into());
            }
            let group = branch.subtree(&[bucket]).map_err(err)?;
            if group.register().is_some() {
                return Err("Invalid drawing bucket".into());
            }
            for key in group.child_keys() {
                let slot = (bucket * 32 + key) as usize;
                if key >= 32 || slot > MAX_SEGMENTS {
                    return Err("Drawing slot bound".into());
                }
                let leaf = group.subtree(&[key]).map_err(err)?;
                if leaf.child_keys().next().is_some()
                    || leaf
                        .register()
                        .is_none_or(|r| r.schema() != self.extra_schema(5, slot))
                {
                    return Err("Drawing leaf schema".into());
                }
                if slot > 0 {
                    let entry: Entry = decode(&payload(tree, &path(5, slot))?)?;
                    validate_command(&Command::Put(entry.stroke.clone()))?;
                    if entry.stroke.epoch == head.epoch {
                        if !identities.insert(entry.stroke.id) {
                            return Err("Duplicate drawing identity".into());
                        }
                        if let Some(sequence) = head.sequence {
                            let order = entry.order.ok_or("Missing drawing order")?;
                            if order > sequence || !orders.insert(order) {
                                return Err("Invalid drawing order".into());
                            }
                        }
                        drawing.strokes.push(entry.stroke);
                    }
                }
            }
        }
        drawing.edited(&[])?;
        Ok(())
    }
    fn drawing_write(&mut self, writer: [u8; 16], command: &Command) -> Result<bool> {
        validate_command(command)?;
        let mut head: Head = decode(&payload(&self.tree, &path(5, 0))?)?;
        let mut edits = vec![];
        match command {
            Command::Clear { expected, next } if head.epoch == *expected => {
                head.epoch = *next;
                head.cursor = 0;
            }
            Command::Put(stroke) if stroke.epoch == head.epoch => {
                let mut found = None;
                for slot in 1..=MAX_SEGMENTS {
                    if let Ok(raw) = payload(&self.tree, &path(5, slot)) {
                        let old: Entry = decode(&raw)?;
                        if old.stroke.epoch == head.epoch && old.stroke.id == stroke.id {
                            if old.owner != Sha256::digest(writer).as_slice() {
                                return Err("Drawing segment belongs to another writer".into());
                            }
                            if old.stroke.points.starts_with(&stroke.points) {
                                return Ok(false);
                            }
                            if !stroke.points.starts_with(&old.stroke.points) {
                                return Err("Drawing segments only append".into());
                            }
                            found = Some(slot);
                            break;
                        }
                    }
                }
                let slot = found.unwrap_or(usize::from(head.cursor) + 1);
                if found.is_none() {
                    head.cursor = ((usize::from(head.cursor) + 1) % MAX_SEGMENTS) as u16;
                }
                let order = if let Some(sequence) = head.sequence {
                    if found.is_none() {
                        let next = sequence.checked_add(1).ok_or("Drawing order exhausted")?;
                        head.sequence = Some(next);
                        Some(next)
                    } else {
                        payload(&self.tree, &path(5, slot))
                            .ok()
                            .and_then(|b| decode::<Entry>(&b).ok())
                            .and_then(|e| e.order)
                    }
                } else {
                    None
                };
                edits.push(Edit {
                    path: path(5, slot),
                    schema: self.extra_schema(5, slot),
                    value: Some(bytes(&Entry {
                        owner: Sha256::digest(writer).into(),
                        stroke: stroke.clone(),
                        order,
                    })?),
                });
            }
            _ => return Ok(false), // A late pre-Clear packet cannot resurrect old strokes.
        }
        edits.push(Edit {
            path: path(5, 0),
            schema: self.extra_schema(5, 0),
            value: Some(bytes(&head)?),
        });
        self.change(&[], edits)
    }
    fn drawing_edits(
        &self,
        before: &Drawing,
        after: &Drawing,
        writer: [u8; 16],
    ) -> Result<Vec<Edit>> {
        let mut head: Head = decode(&payload(&self.tree, &path(5, 0))?)?;
        let mut entries = BTreeMap::<usize, Entry>::new();
        for slot in 1..=MAX_SEGMENTS {
            if let Ok(raw) = payload(&self.tree, &path(5, slot)) {
                entries.insert(slot, decode(&raw)?);
            }
        }
        let mut changed = std::collections::BTreeSet::new();
        if head.sequence.is_none() {
            // Idempotent metadata conversion. Point bytes and object IDs remain exact.
            let mut sequence = 0;
            for index in 0..MAX_SEGMENTS {
                let slot = (usize::from(head.cursor) + index) % MAX_SEGMENTS + 1;
                if let Some(e) = entries.get_mut(&slot) {
                    if e.stroke.epoch == head.epoch {
                        sequence += 1;
                        e.order = Some(sequence);
                        changed.insert(slot);
                    }
                }
            }
            head.sequence = Some(sequence);
        }
        let old_epoch = head.epoch;
        head.epoch = after.epoch;
        for stroke in &after.strokes {
            if before.strokes.iter().any(|s| s == stroke) {
                continue;
            }
            let found = entries
                .iter()
                .find(|(_, e)| e.stroke.id == stroke.id && e.stroke.epoch == old_epoch)
                .map(|(slot, _)| *slot);
            let (slot, order) = if let Some(slot) = found {
                (slot, entries[&slot].order)
            } else {
                let slot = (0..MAX_SEGMENTS)
                    .map(|i| (usize::from(head.cursor) + i) % MAX_SEGMENTS + 1)
                    .find(|slot| {
                        entries.get(slot).is_none_or(|e| {
                            e.stroke.epoch != old_epoch
                                || !after.strokes.iter().any(|s| s.id == e.stroke.id)
                        })
                    })
                    .ok_or("Drawing storage is full")?;
                head.cursor = (slot % MAX_SEGMENTS) as u16;
                let sequence = head
                    .sequence
                    .unwrap_or(0)
                    .checked_add(1)
                    .ok_or("Drawing order exhausted")?;
                head.sequence = Some(sequence);
                (slot, Some(sequence))
            };
            entries.insert(
                slot,
                Entry {
                    owner: Sha256::digest(writer).into(),
                    stroke: stroke.clone(),
                    order,
                },
            );
            changed.insert(slot);
        }
        let mut edits = vec![];
        for slot in changed {
            edits.push(Edit {
                path: path(5, slot),
                schema: self.extra_schema(5, slot),
                value: Some(bytes(&entries[&slot])?),
            });
        }
        edits.push(Edit {
            path: path(5, 0),
            schema: self.extra_schema(5, 0),
            value: Some(bytes(&head)?),
        });
        Ok(edits)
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
            let board = self.drawing()?;
            let outcome = if *epoch == board.epoch {
                board.edited(changes)
            } else {
                Err("Drawing epoch changed".into())
            };
            let result = match outcome {
                Ok((next, inverse)) => match self.drawing_edits(&board, &next, writer) {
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
            let result_bytes = bytes(&result)?.len();
            let mut total = result_bytes;
            for i in 0..RECEIPTS {
                if i != slot {
                    if let Ok(raw) = payload(&self.tree, &path(2, i)) {
                        let r: Receipt = decode(&raw)?;
                        total += r
                            .drawing
                            .as_ref()
                            .map_or(0, |v| bytes(v).map_or(super::super::MAX_BYTES, |b| b.len()));
                    }
                }
            }
            if result_bytes > 256 * 1024 || total > 4 * 1024 * 1024 {
                edits.clear();
                receipt.drawing = Some(EditResult {
                    nonce: *nonce,
                    inverse: vec![],
                    error: Some("Drawing undo receipt capacity exceeded".into()),
                });
            } else {
                receipt.drawing = Some(result);
            }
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
        if self.drawing_pending.len() >= MAX_SEGMENTS + 1 {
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
        let recovered = Document::load(ui.state_schema, "editor", &saved).unwrap();
        assert_eq!(recovered.drawing().unwrap().strokes, before);
        let creates = (9..=71)
            .map(|id| {
                Change::Create(Stroke {
                    epoch: [0; 16],
                    id: [id; 16],
                    points: vec![[0, 0], [4, 4]],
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
        let mut clear = ordered
            .iter()
            .map(|id| Change::Delete {
                id: *id,
                expected: None,
            })
            .collect::<Vec<_>>();
        clear.push(Change::Epoch { next: [99; 16] });
        let cleared = run(&mut a, &mut sa, &mut doc, 13, clear);
        assert!(cleared.error.is_none());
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
        assert!(a.drawing_result().unwrap().error.is_none());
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
