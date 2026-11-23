// SPDX-License-Identifier: LGPL-3.0-only
//! Device-local tools, drafts and per-user inverse history over shared objects.
use super::*;
use crate::dashboard::{font::Font, keyboard::TextBuffer};
use otrios_interfaces::drawing::{Change, EditResult, Style, Text, Value};
use std::{
    collections::{BTreeSet, VecDeque},
    sync::Arc,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Hand,
    Select,
    Pen,
    Text,
    Erase,
}
#[derive(Clone)]
pub struct Draft {
    pub id: Option<[u8; 16]>,
    pub point: [i32; 2],
    pub before: String,
    pub buffer: TextBuffer,
}
#[derive(Clone)]
pub enum Gesture {
    Box {
        start: [f32; 2],
        end: [f32; 2],
    },
    Move {
        start: [f32; 2],
        delta: [i32; 2],
        positions: Vec<([u8; 16], [i32; 2])>,
    },
    Erase {
        last: [f32; 2],
        ids: BTreeSet<[u8; 16]>,
    },
}
#[derive(Clone)]
pub struct Editor {
    pub tool: Tool,
    pub selected: BTreeSet<[u8; 16]>,
    pub gesture: Option<Gesture>,
    pub style: Style,
    pub defaults: Style,
    pub default_size: u16,
    pub default_align: u8,
    pub size: u16,
    pub align: u8,
    pub draft: Option<Draft>,
    pub submitted_draft: Option<Draft>,
    pub board: state::Drawing,
    pub font: Option<Arc<Font>>,
    pub undo: VecDeque<Vec<Change>>,
    pub redo: VecDeque<Vec<Change>>,
    pub pending: Option<([u8; 16], u8)>,
    pub message: String,
    pub opacity_drag: Option<(u8, Vec<Change>)>,
    pub opacity_preview: Option<u8>,
    pub(in crate::canvas) panel: super::super::text_viewport::TextViewport,
    pub(crate) panel_start: Option<[f32; 2]>,
    pub(crate) panel_dragged: bool,
    pub properties: bool,
    pub help: bool,
    pub zoom_menu: bool,
    pub at: u64,
    pub last_sample: Option<([f32; 2], u64)>,
    pub pressure: Option<f32>,
    pub ink_limit: usize,
}
impl Default for Editor {
    fn default() -> Self {
        Self {
            tool: Tool::Pen,
            selected: BTreeSet::new(),
            gesture: None,
            style: Style {
                color: [30, 30, 30],
                width: 8,
                ..Style::default()
            },
            defaults: Style {
                color: [30, 30, 30],
                width: 8,
                ..Style::default()
            },
            default_size: 28,
            default_align: 0,
            size: 28,
            align: 0,
            draft: None,
            submitted_draft: None,
            board: Default::default(),
            font: None,
            undo: VecDeque::new(),
            redo: VecDeque::new(),
            pending: None,
            message: String::new(),
            opacity_drag: None,
            opacity_preview: None,
            panel: Default::default(),
            panel_start: None,
            panel_dragged: false,
            properties: false,
            help: false,
            zoom_menu: false,
            at: 0,
            last_sample: None,
            pressure: None,
            ink_limit: 0,
        }
    }
}
impl Editor {
    pub fn sync(&mut self, board: state::Drawing, result: Option<EditResult>) {
        self.selected
            .retain(|id| board.strokes.iter().any(|s| s.id == *id && !s.deleted));
        self.board = board;
        if self.opacity_drag.is_none() && self.draft.is_none() {
            self.selection_style();
        }
        if let (Some((nonce, direction)), Some(result)) = (self.pending, result) {
            if result.nonce == nonce {
                self.pending = None;
                if let Some(error) = result.error {
                    self.message = error;
                    if let Some(draft) = self.submitted_draft.take() {
                        self.draft = Some(draft);
                    }
                    return;
                }
                self.submitted_draft = None;
                match direction {
                    1 => {
                        self.undo.pop_back();
                    }
                    2 => {
                        self.redo.pop_back();
                    }
                    _ => self.redo.clear(),
                }
                if !result.inverse.is_empty() {
                    let stack = if direction == 1 {
                        &mut self.redo
                    } else {
                        &mut self.undo
                    };
                    stack.push_back(result.inverse);
                }
                trim_history(&mut self.undo, &mut self.redo);
                self.message.clear();
            }
        }
    }
    pub fn command(&mut self, changes: Vec<Change>, direction: u8) -> Result<Vec<Command>> {
        if changes.is_empty() {
            return Ok(vec![]);
        }
        if self.pending.is_some() {
            self.message = "Waiting for the previous edit".into();
            return Ok(vec![]);
        }
        // Validate the optimistic candidate before putting an intent on the wire.
        if let Err(error) = self.board.edited(&changes) {
            self.message = error;
            return Ok(vec![]);
        }
        let nonce = state::writer_nonce()?;
        self.pending = Some((nonce, direction));
        Ok(vec![Command::Edit {
            epoch: self.board.epoch,
            nonce,
            changes,
        }])
    }
    pub fn history(&mut self, redo: bool) -> Result<Vec<Command>> {
        if self.draft.is_some() || self.gesture.is_some() {
            self.message = "Finish or cancel the current edit first".into();
            return Ok(vec![]);
        }
        let stack = if redo { &self.redo } else { &self.undo };
        self.command(
            stack.back().cloned().unwrap_or_default(),
            if redo { 2 } else { 1 },
        )
    }
    fn applicable(s: &Stroke, value: &Value) -> bool {
        !matches!(value, Value::Width(_) | Value::Variable(_)) || s.text.is_none()
    }
    pub fn mixed(&self, value: &Value) -> bool {
        let mut first = None;
        for s in
            self.board.strokes.iter().filter(|s| {
                !s.deleted && self.selected.contains(&s.id) && Self::applicable(s, value)
            })
        {
            if let Ok(current) = state::drawing::property(s, value) {
                if first.as_ref().is_some_and(|v| *v != current) {
                    return true;
                }
                first = Some(current);
            }
        }
        false
    }
    pub fn set(&mut self, value: Value) -> Result<Vec<Command>> {
        let mut changes = vec![];
        for s in
            self.board.strokes.iter().filter(|s| {
                !s.deleted && self.selected.contains(&s.id) && Self::applicable(s, &value)
            })
        {
            if let Ok(old) = state::drawing::property(s, &value) {
                if old != value {
                    changes.push(Change::Set {
                        id: s.id,
                        expected: Some(old),
                        value: value.clone(),
                    });
                }
            }
        }
        let defaults = self.selected.is_empty();
        match value {
            Value::Color(v) => self.style.color = v,
            Value::Width(v) => self.style.width = v,
            Value::Opacity(v) => self.style.opacity = v,
            Value::Variable(v) => self.style.variable = v,
            Value::Size(v) => self.size = v,
            Value::Align(v) => self.align = v,
            _ => {}
        }
        if defaults {
            self.defaults = self.style.clone();
            self.default_size = self.size;
            self.default_align = self.align;
        }
        self.command(changes, 0)
    }
    pub fn selection_style(&mut self) {
        if let Some(s) = self
            .board
            .strokes
            .iter()
            .find(|s| !s.deleted && self.selected.contains(&s.id))
        {
            self.style = s.style.clone().unwrap_or_default();
            if let Some(t) = &s.text {
                self.size = t.size;
                self.align = t.align;
            }
        }
    }
    pub fn delete(&mut self, ids: BTreeSet<[u8; 16]>) -> Result<Vec<Command>> {
        let changes = self
            .board
            .strokes
            .iter()
            .filter(|s| !s.deleted && ids.contains(&s.id))
            .map(|s| Change::Delete {
                id: s.id,
                expected: Some(state::drawing::object_hash(s)),
            })
            .collect();
        self.command(changes, 0)
    }
    pub fn start_text(&mut self, id: Option<[u8; 16]>, point: [i32; 2]) {
        let before = id
            .and_then(|id| self.board.strokes.iter().find(|s| s.id == id))
            .and_then(|s| s.text.as_ref())
            .map_or(String::new(), |t| t.value.clone());
        let mut buffer = TextBuffer::multiline(4096);
        buffer.replace(&before);
        buffer.place_cursor(before.len());
        self.draft = Some(Draft {
            id,
            point,
            before,
            buffer,
        });
        self.gesture = None;
    }
    pub fn commit_text(&mut self) -> Result<Vec<Command>> {
        let Some(draft) = self.draft.clone() else {
            return Ok(vec![]);
        };
        let text = draft.buffer.text().to_owned();
        let changes = if let Some(id) = draft.id {
            if text == draft.before {
                vec![]
            } else if text.is_empty() {
                vec![Change::Delete {
                    id,
                    expected: self
                        .board
                        .strokes
                        .iter()
                        .find(|s| s.id == id)
                        .map(state::drawing::object_hash),
                }]
            } else {
                vec![Change::Set {
                    id,
                    expected: Some(Value::Text(draft.before)),
                    value: Value::Text(text),
                }]
            }
        } else if text.is_empty() {
            vec![]
        } else {
            vec![Change::Create(Stroke {
                epoch: self.board.epoch,
                id: state::writer_nonce()?,
                points: vec![draft.point],
                style: Some(self.style.clone()),
                text: Some(Text {
                    value: text,
                    size: self.size,
                    align: self.align,
                }),
                ..Stroke::default()
            })]
        };
        let created = changes.iter().find_map(|c| {
            if let Change::Create(s) = c {
                Some(s.id)
            } else {
                None
            }
        });
        let commands = self.command(changes, 0)?;
        if !commands.is_empty() {
            if let Some(id) = created {
                self.selected.clear();
                self.selected.insert(id);
            }
        }
        if !commands.is_empty() {
            self.submitted_draft = self.draft.take();
        } else if self.message.is_empty() {
            self.draft = None;
        }
        Ok(commands)
    }
    pub fn copy_text(&self) -> Option<String> {
        if let Some(d) = &self.draft {
            return Some(
                d.buffer
                    .selected_text()
                    .unwrap_or(d.buffer.text())
                    .to_owned(),
            );
        }
        let values = self
            .board
            .strokes
            .iter()
            .filter(|s| !s.deleted && self.selected.contains(&s.id))
            .filter_map(|s| s.text.as_ref().map(|t| t.value.as_str()))
            .collect::<Vec<_>>();
        (!values.is_empty()).then(|| values.join("\n"))
    }
    pub fn bounds(&self, s: &Stroke) -> [f32; 4] {
        let origin = s.position.map(|n| n as f32 / 4.);
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for point in &s.points {
            for i in 0..2 {
                let v = point[i] as f32 / 4. + origin[i];
                b[i] = b[i].min(v);
                b[i + 2] = b[i + 2].max(v);
            }
        }
        if let Some(text) = &s.text {
            let factor = self
                .font
                .as_ref()
                .map_or(1., |f| text.size as f32 / f.metrics().cache_em(1.));
            let width = text
                .value
                .split('\n')
                .map(|line| {
                    self.font
                        .as_ref()
                        .map_or(line.chars().count() as f32 * text.size as f32 * 0.6, |f| {
                            f.text_width(line, 1.) * factor
                        })
                })
                .fold(1., f32::max);
            b[2] = b[0] + width;
            b[3] = b[1] + text.value.split('\n').count() as f32 * text.size as f32 * 1.25;
        }
        b
    }
    pub fn hit(&self, p: [f32; 2], tolerance: f32) -> Option<[u8; 16]> {
        self.board
            .strokes
            .iter()
            .rev()
            .filter(|s| !s.deleted && s.text.is_some())
            // Text currently paints as an annotation layer above ink. Hit order
            // must match that presentation, including ink created afterward.
            .chain(
                self.board
                    .strokes
                    .iter()
                    .rev()
                    .filter(|s| !s.deleted && s.text.is_none()),
            )
            .find(|s| {
                if s.text.is_some() || s.style.as_ref().is_some_and(|v| v.opacity == 0) {
                    let b = self.bounds(s);
                    return p[0] >= b[0] - tolerance
                        && p[0] <= b[2] + tolerance
                        && p[1] >= b[1] - tolerance
                        && p[1] <= b[3] + tolerance;
                }
                let points = s
                    .points
                    .iter()
                    .map(|q| std::array::from_fn(|i| (q[i] + s.position[i]) as f32 / 4.))
                    .collect::<Vec<[f32; 2]>>();
                let width = s.style.clone().unwrap_or_default().width as f32 / 8. + tolerance;
                points
                    .first()
                    .is_some_and(|q| (p[0] - q[0]).hypot(p[1] - q[1]) <= width)
                    || points
                        .windows(2)
                        .any(|pair| distance(p, pair[0], pair[1]) <= width)
            })
            .map(|s| s.id)
    }
}
fn trim_history(undo: &mut VecDeque<Vec<Change>>, redo: &mut VecDeque<Vec<Change>>) {
    while undo.len() + redo.len() > 32
        || undo
            .iter()
            .chain(redo.iter())
            .map(|c| flexbuffers::to_vec(c).map_or(usize::MAX / 64, |b| b.len()))
            .sum::<usize>()
            > 4 * 1024 * 1024
    {
        if !undo.is_empty() {
            undo.pop_front();
        } else if !redo.is_empty() {
            redo.pop_front();
        } else {
            break;
        }
    }
}
pub fn distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1])
        / (d[0] * d[0] + d[1] * d[1]).max(0.000001))
    .clamp(0., 1.);
    (p[0] - a[0] - t * d[0]).hypot(p[1] - a[1] - t * d[1])
}
