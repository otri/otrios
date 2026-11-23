// SPDX-License-Identifier: LGPL-3.0-only
//! Common text commands. The clipboard owner outlives individual app mounts.
use super::*;
use otrios_interfaces::clipboard::Item;
#[derive(serde::Serialize)]
pub struct Write {
    pub generation: String,
    pub text: String,
}
impl Mount {
    pub(super) fn drawing_modal_open(&self) -> bool {
        self.drawing.as_ref().is_some_and(|view| {
            view.editor.help
                || view.editor.zoom_menu
                || (view.editor.properties && self.viewport[0] < 700.)
        })
    }
}
impl Client {
    fn clipboard_feedback(&mut self) {
        if let Some(m) = &mut self.active {
            if let Some(view) = &mut m.drawing {
                view.editor.message = self.clipboard_notice.clone();
            }
            if let Some(chat) = &mut m.chat {
                chat.clipboard_notice(&self.clipboard_notice);
            }
            m.invalidate();
        }
    }

    pub fn clipboard_text(&self) -> Option<String> {
        self.clipboard.text().map(str::to_owned)
    }
    pub fn write_clipboard_text(&mut self, epoch: u32, text: &str, export: bool) -> Result<bool> {
        if epoch != self.epoch() || self.active.is_none() {
            return Ok(false);
        }
        // This delivery only admits bounded plain text from the active app.
        if text.len() > 65536 {
            self.clipboard_notice = "Text exceeds the clipboard limit".into();
            return Ok(false);
        }
        let generation = self.clipboard.write(Item::text(text))?;
        self.clipboard_notice = "Copied in OTriOS".into();
        if export {
            self.clipboard_write = Some(Write {
                generation: generation.to_string(),
                text: text.into(),
            });
        }
        self.clipboard_feedback();
        Ok(true)
    }
    pub fn import_text_input_clipboard(&mut self, epoch: u32, id: u32, text: &str) -> Result<bool> {
        if epoch != self.epoch()
            || self.focus_state()?.id != Some(id)
            || !self
                .text_inputs()?
                .iter()
                .any(|i| i.id == id && i.focused && !i.secret)
        {
            return Ok(false);
        }
        self.write_clipboard_text(epoch, text, false)
    }
    pub fn take_clipboard_write(&mut self) -> Option<Write> {
        self.clipboard_write.take()
    }
    pub fn clipboard_host_result(&mut self, generation: u64, ok: bool) -> bool {
        if generation != self.clipboard.generation() {
            return false;
        }
        self.clipboard_notice = if ok {
            "Copied to device and OTriOS"
        } else {
            "Copied in OTriOS; device clipboard unavailable"
        }
        .into();
        self.clipboard_feedback();
        true
    }
    pub fn copy_text(&mut self) -> Result<bool> {
        if self
            .active
            .as_ref()
            .is_some_and(|m| m.local_modal_open() || m.drawing_modal_open())
        {
            return Ok(false);
        }
        let from_input = self
            .text_inputs()?
            .into_iter()
            .find(|i| i.focused && !i.secret)
            .and_then(|i| {
                let low = i.cursor.min(i.anchor) as usize;
                let high = i.cursor.max(i.anchor) as usize;
                if low == high {
                    return (!i.value.is_empty()).then_some(i.value);
                }
                let mut units = 0;
                let mut begin = None;
                let mut end = None;
                for (byte, ch) in i
                    .value
                    .char_indices()
                    .chain(std::iter::once((i.value.len(), '\0')))
                {
                    if units == low {
                        begin = Some(byte);
                    }
                    if units == high {
                        end = Some(byte);
                        break;
                    }
                    units += ch.len_utf16();
                }
                Some(i.value[begin?..end?].to_owned())
            });
        let text = from_input
            .or_else(|| self.active.as_ref()?.drawing.as_ref()?.editor.copy_text())
            .or_else(|| self.active.as_ref()?.chat.as_ref()?.clipboard_text());
        if let Some(text) = text {
            self.write_clipboard_text(self.epoch(), &text, true)
        } else {
            self.clipboard_notice = "Select text or a text object to copy".into();
            if let Some(m) = &mut self.active {
                m.invalidate();
            }
            Ok(false)
        }
    }
    pub fn paste_text(&mut self, epoch: u32, external: Option<&str>) -> Result<bool> {
        if epoch != self.epoch() || self.active.is_none() {
            return Ok(false);
        }
        let Some(text) = external
            .map(str::to_owned)
            .or_else(|| self.clipboard_text())
        else {
            self.clipboard_notice = "OTriOS clipboard is empty".into();
            if let Some(m) = &mut self.active {
                m.invalidate();
            }
            return Ok(false);
        };
        if text.len() > 4096 {
            self.clipboard_notice = "Paste exceeds this editor's 4 KiB text limit".into();
            if let Some(m) = &mut self.active {
                m.invalidate();
            }
            return Ok(false);
        }
        if self
            .active
            .as_ref()
            .is_some_and(|m| m.local_modal_open() || m.drawing_modal_open())
        {
            return Ok(false);
        }
        let m = self.active.as_mut().ok_or("No Canvas")?;
        if m.binding.as_ref().is_some_and(|b| !b.editable) {
            return Ok(false);
        }
        if let Some(view) = &mut m.drawing {
            if view.editor.pending.is_some() {
                view.editor.message = "Waiting for confirmation".into();
                m.invalidate();
                return Ok(false);
            }
            if view.editor.draft.is_some() {
                return self.hardware_edit(&Edit::Commit(text));
            }
            view.editor.sync(m.doc.drawing()?, m.doc.drawing_result());
            let point = view
                .world(m.viewport.map(|n| n / 2.), m.viewport)
                .map(|n| (n * 4.).round() as i32);
            view.editor.start_text(None, point);
            if let Some(d) = &mut view.editor.draft {
                d.buffer.replace(&text);
            }
            let commands = view.editor.commit_text()?;
            if !commands.is_empty() {
                view.editor.tool = super::super::drawing::editor::Tool::Select;
            }
            for c in commands {
                m.doc.queue_drawing(c)?;
            }
            m.invalidate();
            return Ok(true);
        }
        if let Some(chat) = &mut m.chat {
            if chat.info().modal {
                return Ok(false);
            }
            chat.clipboard_focus_composer()?;
            let changed = chat.edit(&Edit::Commit(text))?;
            m.keyboard.focus();
            m.invalidate();
            return Ok(changed);
        }
        self.hardware_edit(&Edit::Commit(text))
    }
    pub(super) fn drawing_opacity(&mut self, phase: PointerPhase, value: f32) -> Result<bool> {
        if !value.is_finite() {
            return Ok(false);
        }
        let Some(m) = &mut self.active else {
            return Ok(false);
        };
        if m.binding.as_ref().is_some_and(|b| !b.editable) {
            return Ok(false);
        }
        let Some(view) = &mut m.drawing else {
            return Ok(false);
        };
        view.editor.sync(m.doc.drawing()?, m.doc.drawing_result());
        let e = &mut view.editor;
        if e.pending.is_some() {
            return Ok(false);
        }
        let opacity = (value.clamp(0., 1.) * 255.).round() as u8;
        if phase == PointerPhase::Down {
            let changes = e
                .board
                .strokes
                .iter()
                .filter(|s| !s.deleted && e.selected.contains(&s.id))
                .map(|s| otrios_interfaces::drawing::Change::Set {
                    id: s.id,
                    expected: Some(otrios_interfaces::drawing::Value::Opacity(
                        s.style.clone().unwrap_or_default().opacity,
                    )),
                    value: otrios_interfaces::drawing::Value::Opacity(opacity),
                })
                .collect();
            e.opacity_drag = Some((e.style.opacity, changes));
        }
        if e.opacity_drag.is_none() {
            return Ok(false);
        }
        e.opacity_preview = Some(opacity);
        if e.selected.is_empty() {
            e.style.opacity = opacity;
        }
        if phase == PointerPhase::Up {
            if e.selected.is_empty() {
                e.defaults.opacity = opacity;
            }
            let (_, mut changes) = e.opacity_drag.take().unwrap();
            changes.retain_mut(|change| {
                if let otrios_interfaces::drawing::Change::Set {
                    expected, value, ..
                } = change
                {
                    *value = otrios_interfaces::drawing::Value::Opacity(opacity);
                    expected.as_ref() != Some(value)
                } else {
                    false
                }
            });
            e.opacity_preview = None;
            for command in e.command(changes, 0)? {
                m.doc.queue_drawing(command)?;
            }
        } else if phase == PointerPhase::Cancel {
            if let Some((before, _)) = e.opacity_drag.take() {
                e.style.opacity = before;
            }
            e.opacity_preview = None;
        }
        m.invalidate_presentation();
        Ok(true)
    }
    pub(super) fn drawing_panel_pointer(
        &mut self,
        event: PointerEvent,
        at: u64,
        scene: &Scene,
    ) -> Result<Option<bool>> {
        // A second tap on the active eraser aborts immediately, before the
        // primary pointer can release and commit its flagged objects.
        if event.phase == PointerPhase::Down
            && scene
                .hit_path(event.position)
                .iter()
                .any(|n| n.node.responder == Some(TouchResponder::Activate(Action::Drawing(4))))
            && let Some(m) = &mut self.active
            && let Some(view) = &mut m.drawing
            && matches!(
                view.editor.gesture,
                Some(super::super::drawing::editor::Gesture::Erase { .. })
            )
        {
            view.cancel();
            m.input.cancel_all();
            m.invalidate();
            return Ok(Some(true));
        }
        let body = scene
            .path(super::super::drawing::paint::BASE + 15001)
            .and_then(|path| path.last().map(|n| (n.origin, n.node.frame, n.scale)));
        let content = scene
            .path(super::super::drawing::paint::BASE + 15002)
            .and_then(|path| path.last().map(|n| n.node.frame.height))
            .unwrap_or(0.);
        let Some(m) = &mut self.active else {
            return Ok(None);
        };
        let Some(view) = &mut m.drawing else {
            return Ok(None);
        };
        let e = &mut view.editor;
        let Some((origin, r, scale)) = body else {
            e.panel.cancel();
            return Ok(None);
        };
        e.panel.bounds(content, r.height);
        if event.phase == PointerPhase::Down {
            if scene
                .hit_path(event.position)
                .iter()
                .any(|n| n.node.id == super::super::drawing::paint::BASE + 55 * 8)
            {
                return Ok(None);
            }
            let [x, y] = event.position;
            if x >= origin[0]
                && x < origin[0] + r.width * scale
                && y >= origin[1]
                && y < origin[1] + r.height * scale
            {
                e.panel.down(event.id, y / scale, at);
                e.panel_start = Some(event.position);
                e.panel_dragged = false;
            }
            return Ok(None);
        }
        if !e.panel.owns(event.id) {
            return Ok(None);
        }
        let start = e.panel_start.unwrap_or(event.position);
        if event.phase == PointerPhase::Move {
            e.panel.motion(event.position[1] / scale, at);
            e.panel_dragged |=
                (event.position[0] - start[0]).hypot(event.position[1] - start[1]) > 6.;
        }
        if matches!(event.phase, PointerPhase::Up | PointerPhase::Cancel) {
            e.panel.up(event.position[1] / scale, at);
            e.panel.cancel();
            e.panel_start = None;
        }
        if e.panel_dragged || event.phase == PointerPhase::Cancel {
            m.input.cancel_all();
            m.invalidate_presentation();
            return Ok(Some(true));
        }
        Ok(None)
    }
    pub fn scroll_drawing_panel(&mut self, epoch: u32, delta: f32) -> Result<bool> {
        if epoch != self.epoch() || !delta.is_finite() {
            return Ok(false);
        }
        let scene = self.scene()?;
        let height = scene
            .path(super::super::drawing::paint::BASE + 15001)
            .and_then(|p| p.last().map(|n| n.node.frame.height));
        let content = scene
            .path(super::super::drawing::paint::BASE + 15002)
            .and_then(|p| p.last().map(|n| n.node.frame.height));
        let Some((height, content)) = height.zip(content) else {
            return Ok(false);
        };
        let Some(m) = &mut self.active else {
            return Ok(false);
        };
        let Some(view) = &mut m.drawing else {
            return Ok(false);
        };
        view.editor.panel.cancel();
        view.editor.panel.bounds(content, height);
        view.editor.panel.offset =
            (view.editor.panel.offset + delta).clamp(0., view.editor.panel.limit());
        m.invalidate_presentation();
        Ok(true)
    }
    pub fn clipboard_command(
        &mut self,
        command: otrios_interfaces::clipboard::Command,
    ) -> Result<bool> {
        match command {
            otrios_interfaces::clipboard::Command::Copy => self.copy_text(),
            otrios_interfaces::clipboard::Command::Paste => self.paste_text(self.epoch(), None),
            otrios_interfaces::clipboard::Command::CopyLatestMessage => {
                let text = self
                    .active
                    .as_ref()
                    .and_then(|m| m.chat.as_ref())
                    .filter(|c| !c.info().modal)
                    .and_then(|c| c.recent_messages().last().map(|m| m.text.clone()));
                if let Some(text) = text {
                    self.write_clipboard_text(self.epoch(), &text, true)
                } else {
                    Ok(false)
                }
            }
        }
    }
    pub fn drawing_action(&mut self, epoch: u32, code: u16) -> Result<bool> {
        if epoch != self.epoch() || self.active.is_none() {
            return Ok(false);
        }
        if self.active.as_ref().is_some_and(Mount::drawing_modal_open) {
            let scene = self.scene()?;
            let admitted = scene.controls().iter().any(|c| {
                c.node.responder == Some(TouchResponder::Activate(Action::Drawing(code)))
                    && scene.path(c.node.id).is_some_and(|path| {
                        path.iter()
                            .any(|n| n.node.id == super::super::drawing::paint::BASE + 14999)
                    })
            });
            if !admitted {
                return Ok(false);
            }
        }
        let m = self.active.as_mut().ok_or("No Canvas")?;
        if m.breadcrumbs.as_ref().is_some_and(|b| b.account_open) {
            return Ok(false);
        }
        let inline = breadcrumbs::drawing_toolbar_slot(m).is_some();
        let Some(view) = &mut m.drawing else {
            return Ok(false);
        };
        view.editor.sync(m.doc.drawing()?, m.doc.drawing_result());
        view.editor.font = m.font.clone();
        let commands = view.action(
            code,
            m.viewport,
            m.binding.as_ref().is_none_or(|b| b.editable),
            inline,
        )?;
        for c in commands {
            m.doc.queue_drawing(c)?;
        }
        if view.editor.draft.is_some() {
            m.keyboard.focus();
        } else {
            m.keyboard.hide();
        }
        m.invalidate();
        Ok(true)
    }
}
