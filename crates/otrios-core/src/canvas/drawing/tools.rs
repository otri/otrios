// SPDX-License-Identifier: LGPL-3.0-only
use super::editor::{Gesture, Tool};
use super::*;
use otrios_interfaces::drawing::{Change, Value};
impl View {
    pub(super) fn tool_pointer(
        &mut self,
        id: u32,
        phase: PointerPhase,
        p: [f32; 2],
        extent: [f32; 2],
        epoch: [u8; 16],
        editable: bool,
    ) -> Result<Vec<Command>> {
        if phase == PointerPhase::Down && self.contacts.is_empty() && self.editor.draft.is_some() {
            return self.editor.commit_text();
        }
        let before = self.pinch();
        let previous = self.contacts.get(&id).copied();
        let mut commands = vec![];
        if phase == PointerPhase::Down {
            if self.contacts.len() >= 10 {
                return Ok(vec![]);
            }
            self.contacts.insert(id, p);
            if self.contacts.len() >= 2 {
                self.active = None;
                self.editor.gesture = None;
                self.multi = true;
            }
        } else if self.contacts.contains_key(&id) {
            self.contacts.insert(id, p);
        } else {
            return Ok(vec![]);
        }
        if self.contacts.len() >= 2 {
            if phase == PointerPhase::Move {
                if let (Some((old, dist)), Some((new, next))) = (before, self.pinch()) {
                    let anchor = self.world(old, extent);
                    self.zoom = (self.zoom * next / dist).clamp(1. / 1024., 32.);
                    let scale = self.scale(extent);
                    for i in 0..2 {
                        self.center[i] =
                            (anchor[i] - (new[i] - extent[i] / 2.) / scale).clamp(-65536., 65536.);
                    }
                }
            }
        } else if !self.multi {
            let world = self.world(p, extent);
            let tolerance = 6. / self.scale(extent);
            if phase == PointerPhase::Down {
                if self.editor.pending.is_some() && self.editor.tool != Tool::Hand {
                    self.editor.message = "Waiting for confirmation".into();
                } else {
                    match self.editor.tool {
                        Tool::Hand => {}
                        Tool::Pen if editable => {
                            let live = self
                                .editor
                                .board
                                .strokes
                                .iter()
                                .filter(|s| !s.deleted)
                                .collect::<Vec<_>>();
                            let points: usize = live.iter().map(|s| s.points.len()).sum();
                            let chunks: usize = live
                                .iter()
                                .filter(|s| s.text.is_none())
                                .map(|s| s.points.len().saturating_sub(1).max(1).div_ceil(63))
                                .sum();
                            self.editor.ink_limit = if live.len() < 64 && chunks < 256 {
                                (12_288usize.saturating_sub(points)).min((256 - chunks) * 63 + 1)
                            } else {
                                0
                            };
                            if self.editor.ink_limit == 0 {
                                self.editor.message =
                                    "Drawing is full; erase objects before drawing".into();
                                return Ok(vec![]);
                            }
                            self.active = Some((
                                id,
                                Stroke {
                                    epoch,
                                    id: state::writer_nonce()?,
                                    points: vec![self.point(p, extent)],
                                    style: Some(self.editor.style.clone()),
                                    widths: vec![128],
                                    ..Stroke::default()
                                },
                            ));
                            self.editor.last_sample = Some((p, self.editor.at));
                        }
                        Tool::Text if editable => {
                            let hit = self.editor.hit(world, tolerance).filter(|id| {
                                self.editor
                                    .board
                                    .strokes
                                    .iter()
                                    .any(|s| s.id == *id && s.text.is_some())
                            });
                            self.editor.start_text(hit, self.point(p, extent));
                        }
                        Tool::Select => {
                            if let Some(hit) = self.editor.hit(world, tolerance) {
                                if !self.editor.selected.contains(&hit) {
                                    self.editor.selected.clear();
                                    self.editor.selected.insert(hit);
                                }
                                let positions = self
                                    .editor
                                    .board
                                    .strokes
                                    .iter()
                                    .filter(|s| !s.deleted && self.editor.selected.contains(&s.id))
                                    .map(|s| (s.id, s.position))
                                    .collect();
                                self.editor.selection_style();
                                self.editor.gesture = Some(Gesture::Move {
                                    start: world,
                                    delta: [0; 2],
                                    positions,
                                });
                            } else {
                                self.editor.selected.clear();
                                self.editor.gesture = Some(Gesture::Box {
                                    start: world,
                                    end: world,
                                });
                            }
                        }
                        Tool::Erase if editable => {
                            let mut ids = std::collections::BTreeSet::new();
                            if let Some(hit) = self.editor.hit(world, tolerance) {
                                ids.insert(hit);
                            }
                            self.editor.gesture = Some(Gesture::Erase { last: world, ids });
                        }
                        _ => {}
                    }
                }
            }
            if phase == PointerPhase::Move {
                if self.editor.tool == Tool::Hand {
                    if let Some(old) = previous {
                        self.pan([p[0] - old[0], p[1] - old[1]], extent);
                    }
                }
                let point = self.point(p, extent);
                if let Some((_, stroke)) = &mut self.active {
                    if stroke.points.len() < self.editor.ink_limit
                        && stroke.points.last() != Some(&point)
                    {
                        let (old, time) = self.editor.last_sample.unwrap_or((p, self.editor.at));
                        let dt = self.editor.at.saturating_sub(time).max(1) as f32;
                        let velocity = (p[0] - old[0]).hypot(p[1] - old[1]) / dt;
                        let target = self
                            .editor
                            .pressure
                            .map(|p| 0.5 + p.clamp(0., 1.))
                            .unwrap_or_else(|| (1.5 - velocity * 0.4).clamp(0.5, 1.5));
                        let prior = stroke.widths.last().copied().unwrap_or(128) as f32;
                        stroke.points.push(point);
                        stroke.widths.push(
                            (prior * 0.7 + target * 128. * 0.3).round().clamp(64., 192.) as u8,
                        );
                        self.editor.last_sample = Some((p, self.editor.at));
                    }
                }
                let hits = if let Some(Gesture::Erase { last, .. }) = &self.editor.gesture {
                    let length = (world[0] - last[0]).hypot(world[1] - last[1]);
                    let steps = (length / tolerance.max(0.1)).ceil().clamp(1., 4096.) as usize;
                    (0..=steps)
                        .filter_map(|i| {
                            self.editor.hit(
                                std::array::from_fn(|j| {
                                    last[j] + (world[j] - last[j]) * i as f32 / steps as f32
                                }),
                                tolerance,
                            )
                        })
                        .collect::<Vec<_>>()
                } else {
                    vec![]
                };
                if let Some(gesture) = &mut self.editor.gesture {
                    match gesture {
                        Gesture::Box { end, .. } => *end = world,
                        Gesture::Move { start, delta, .. } => {
                            *delta =
                                std::array::from_fn(|i| ((world[i] - start[i]) * 4.).round() as i32)
                        }
                        Gesture::Erase { last, ids } => {
                            *last = world;
                            ids.extend(hits);
                        }
                    }
                }
            }
            if phase == PointerPhase::Up {
                if let Some((_, mut stroke)) = self.active.take() {
                    let point = self.point(p, extent);
                    if stroke.points.last() != Some(&point)
                        && stroke.points.len() < self.editor.ink_limit
                    {
                        stroke.points.push(point);
                        stroke.widths.push(*stroke.widths.last().unwrap_or(&128));
                    }
                    commands.extend(self.editor.command(vec![Change::Create(stroke)], 0)?);
                }
                if let Some(gesture) = self.editor.gesture.take() {
                    match gesture {
                        Gesture::Box { start, end } => {
                            for s in self.editor.board.strokes.iter().filter(|s| !s.deleted) {
                                let b = self.editor.bounds(s);
                                if b[0] <= start[0].max(end[0])
                                    && b[2] >= start[0].min(end[0])
                                    && b[1] <= start[1].max(end[1])
                                    && b[3] >= start[1].min(end[1])
                                {
                                    self.editor.selected.insert(s.id);
                                }
                            }
                            self.editor.selection_style();
                        }
                        Gesture::Move {
                            delta, positions, ..
                        } if editable && delta != [0; 2] => {
                            commands.extend(
                                self.editor.command(
                                    positions
                                        .into_iter()
                                        .map(|(id, old)| Change::Set {
                                            id,
                                            expected: Some(Value::Position(old)),
                                            value: Value::Position(std::array::from_fn(|i| {
                                                old[i].saturating_add(delta[i])
                                            })),
                                        })
                                        .collect(),
                                    0,
                                )?,
                            );
                        }
                        Gesture::Erase { ids, .. } if editable => {
                            commands.extend(self.editor.delete(ids)?)
                        }
                        _ => {}
                    }
                }
            }
        }
        if matches!(phase, PointerPhase::Up | PointerPhase::Cancel) {
            self.contacts.remove(&id);
            if phase == PointerPhase::Cancel {
                self.active = None;
                self.editor.gesture = None;
            }
            if self.contacts.is_empty() {
                self.multi = false;
            }
        }
        Ok(commands)
    }
    pub fn preview_board(&self, board: &state::Drawing) -> state::Drawing {
        let mut b = board.clone();
        if let Some((_, active)) = &self.active {
            b.strokes.push(active.clone());
        }
        if let Some(d) = &self.editor.draft
            && b.strokes
                .iter()
                .filter(|s| !s.deleted && Some(s.id) != d.id)
                .filter_map(|s| s.text.as_ref())
                .map(|t| state::drawing::text_fragments(&t.value))
                .sum::<usize>()
                + state::drawing::text_fragments(d.buffer.text())
                <= otrios_interfaces::drawing::MAX_TEXT_FRAGMENTS
            && (d.id.is_some() || b.strokes.iter().filter(|s| !s.deleted).count() < 64)
        {
            if let Some(id) = d.id {
                if let Some(s) = b.strokes.iter_mut().find(|s| s.id == id) {
                    if let Some(t) = &mut s.text {
                        t.value = d.buffer.text().into();
                    }
                }
            } else {
                b.strokes.push(Stroke {
                    epoch: b.epoch,
                    id: [255; 16],
                    points: vec![d.point],
                    text: Some(otrios_interfaces::drawing::Text {
                        value: d.buffer.text().into(),
                        size: self.editor.size,
                        align: self.editor.align,
                    }),
                    style: Some(self.editor.style.clone()),
                    ..Stroke::default()
                });
            }
        }
        if let Some(opacity) = self.editor.opacity_preview {
            for s in &mut b.strokes {
                if self.editor.selected.contains(&s.id) {
                    s.style.get_or_insert_with(Default::default).opacity = opacity;
                }
            }
        }
        if let Some(g) = &self.editor.gesture {
            for s in &mut b.strokes {
                match g {
                    Gesture::Move {
                        delta, positions, ..
                    } => {
                        if let Some((_, old)) = positions.iter().find(|(id, _)| *id == s.id) {
                            s.position = std::array::from_fn(|i| old[i].saturating_add(delta[i]));
                        }
                    }
                    Gesture::Erase { ids, .. } if ids.contains(&s.id) => {
                        let style = s.style.get_or_insert_with(Default::default);
                        style.opacity /= 2;
                    }
                    _ => {}
                }
            }
        }
        b
    }
    pub fn action(
        &mut self,
        code: u16,
        extent: [f32; 2],
        editable: bool,
        inline: bool,
    ) -> Result<Vec<Command>> {
        if code < 5 {
            self.cancel();
            self.editor.tool =
                [Tool::Hand, Tool::Select, Tool::Pen, Tool::Text, Tool::Erase][code as usize];
            if code != 1 {
                self.editor.selected.clear();
                self.editor.style = self.editor.defaults.clone();
                self.editor.size = self.editor.default_size;
                self.editor.align = self.editor.default_align;
            }
            return Ok(vec![]);
        }
        if code == 5 {
            self.editor.properties = !self.editor.properties;
            self.editor.help = false;
            self.editor.zoom_menu = false;
            self.editor.panel.offset = 0.;
            return Ok(vec![]);
        }
        if code == 6 {
            self.editor.help = !self.editor.help;
            self.editor.properties = false;
            self.editor.panel.offset = 0.;
            self.editor.zoom_menu = false;
            return Ok(vec![]);
        }
        if code == 7 {
            self.editor.zoom_menu = !self.editor.zoom_menu;
            self.editor.properties = false;
            self.editor.panel.offset = 0.;
            self.editor.help = false;
            return Ok(vec![]);
        }
        if code == 8 {
            self.editor.properties = false;
            self.editor.help = false;
            self.editor.zoom_menu = false;
            return Ok(vec![]);
        }
        if (10..15).contains(&code) {
            let board = self.editor.board.clone();
            match code {
                10 => {
                    self.zoom(1.25, extent.map(|n| n / 2.), extent);
                }
                11 => {
                    self.zoom(0.8, extent.map(|n| n / 2.), extent);
                }
                12 => self.fit_toolbar(&board, extent, inline),
                13 => {
                    let mut selected = board;
                    selected
                        .strokes
                        .retain(|s| self.editor.selected.contains(&s.id));
                    if !selected.strokes.is_empty() {
                        self.fit_toolbar(&selected, extent, inline);
                    }
                }
                14 => self.zoom = 1.,
                _ => {}
            }
            self.editor.zoom_menu = false;
            return Ok(vec![]);
        }
        if code == 18 {
            self.editor.selected = self
                .editor
                .board
                .strokes
                .iter()
                .filter(|s| !s.deleted)
                .map(|s| s.id)
                .collect();
            self.editor.selection_style();
            return Ok(vec![]);
        }
        if code == 19 {
            self.editor.selected.clear();
            return Ok(vec![]);
        }
        if code == 81 {
            self.editor.draft = None;
            self.editor.gesture = None;
            return Ok(vec![]);
        }
        if !editable {
            return Ok(vec![]);
        }
        match code {
            15 => self.editor.history(false),
            16 => self.editor.history(true),
            17 => {
                let mut changes = self
                    .editor
                    .board
                    .strokes
                    .iter()
                    .filter(|s| !s.deleted)
                    .map(|s| Change::Delete {
                        id: s.id,
                        expected: Some(state::drawing::object_hash(s)),
                    })
                    .collect::<Vec<_>>();
                if changes.is_empty() {
                    return Ok(vec![]);
                }
                changes.push(Change::Epoch {
                    next: state::writer_nonce()?,
                });
                self.editor.command(changes, 0)
            }
            22 => {
                self.editor.undo.pop_back();
                self.editor.message.clear();
                Ok(vec![])
            }
            20 => self.editor.delete(self.editor.selected.clone()),
            21 => {
                if let Some(s) = self
                    .editor
                    .board
                    .strokes
                    .iter()
                    .find(|s| self.editor.selected.contains(&s.id) && s.text.is_some())
                {
                    self.editor.start_text(Some(s.id), s.points[0]);
                }
                Ok(vec![])
            }
            30..=34 => self.editor.set(Value::Color(
                [
                    [30, 30, 30],
                    [224, 49, 49],
                    [47, 158, 68],
                    [25, 113, 194],
                    [240, 140, 0],
                ][(code - 30) as usize],
            )),
            40..=42 => self
                .editor
                .set(Value::Width([4, 8, 16][(code - 40) as usize])),
            43..=44 => self.editor.set(Value::Variable(code == 44)),
            50..=54 => self
                .editor
                .set(Value::Opacity([0, 64, 128, 191, 255][(code - 50) as usize])),
            60..=63 => self
                .editor
                .set(Value::Size([20, 28, 36, 48][(code - 60) as usize])),
            64..=66 => self.editor.set(Value::Align((code - 64) as u8)),
            80 => self.editor.commit_text(),
            _ => Ok(vec![]),
        }
    }
}
