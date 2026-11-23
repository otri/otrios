// SPDX-License-Identifier: Apache-2.0
//! Browser adapter; Canvas state/guest memory live only in the worker's RAM.
use otrios_core::canvas::{
    Client,
    presentation::{Composer, Demand, Frame},
};
use otrios_core::dashboard::{Mesh, font::Font};
use otrios_interfaces::scene::{PointerEvent, PointerPhase};
use otrios_interfaces::{canvas::Presentation, keyboard::Edit};
use std::sync::Arc;
use wasm_bindgen::prelude::*;
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn report_panic(message: &str);
}

#[cfg(target_arch = "wasm32")]
fn install_panic_reporter() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| std::panic::set_hook(Box::new(|info| report_panic(&info.to_string()))));
}
#[wasm_bindgen]
#[derive(Default)]
pub struct CanvasApp {
    font: Option<Arc<Font>>,
    composer: Composer,
    demand: Demand,
    inner: Client,
}
#[wasm_bindgen]
impl CanvasApp {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        #[cfg(target_arch = "wasm32")]
        install_panic_reporter();
        let mut app = Self::default();
        app.inner.set_software_keyboard(false);
        app
    }
    pub fn appearance_preference(&self) -> String {
        self.inner.appearance_preference().into()
    }
    pub fn monitoring_generated(&self) -> Option<f64> {
        self.inner.monitoring_generated().map(|v| v as f64)
    }
    pub fn set_monitoring_as_of(&mut self, generated: f64, label: &str) -> Result<bool, String> {
        if !generated.is_finite()
            || generated.fract() != 0.
            || !(0. ..=8.64e12).contains(&generated)
        {
            return Err("Invalid Monitoring date".into());
        }
        self.inner.set_monitoring_as_of(generated as i64, label)
    }
    pub fn appearance_is_dark(&self) -> bool {
        self.inner.appearance_is_dark()
    }
    pub fn set_appearance(&mut self, preference: &str, system_dark: bool) -> Result<bool, String> {
        self.inner.set_appearance(preference, system_dark)
    }
    pub fn set_viewport(&mut self, width: f32, height: f32) -> Result<bool, String> {
        self.inner.set_viewport([width, height])
    }
    pub fn set_layout_viewport(&mut self, width: f32, height: f32) -> Result<(), String> {
        self.inner.set_layout_viewport([width, height])
    }
    /// Read-only sizing declaration from the currently presented signed layout.
    pub fn viewport_policy(&self) -> Result<String, String> {
        serde_json::to_string(&self.inner.viewport_policy()).map_err(|error| error.to_string())
    }
    pub fn viewport_size(&self) -> Vec<f32> {
        self.inner
            .scene()
            .map(|s| vec![s.root().frame.width, s.root().frame.height])
            .unwrap_or_else(|_| vec![1280., 800.])
    }
    pub fn open(&mut self, ui: &str, state: &str) {
        self.inner.open(ui, state)
    }
    pub fn admit_catalog(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.inner.admit_catalog(bytes)
    }
    pub fn configure_spaces(&mut self, selected: Option<String>) -> Result<(), String> {
        self.inner.configure_spaces(selected.as_deref())
    }
    pub fn spaces_ui(&self) -> bool {
        self.inner.spaces_ui()
    }
    pub fn take_space_switch(&mut self) -> Option<String> {
        self.inner.take_space_switch()
    }
    pub fn select_space(&mut self, space: &str) -> Result<(), String> {
        self.inner.select_space(space)
    }
    pub fn take_sign_in(&mut self) -> bool {
        self.inner.take_sign_in()
    }
    pub fn spaces_outgoing(&mut self) -> Result<Option<Vec<u8>>, String> {
        self.inner.spaces_outgoing()
    }
    pub fn space_managed(&self) -> bool {
        self.inner.space_managed()
    }
    pub fn receive_spaces(&mut self, bytes: &[u8]) -> Result<bool, String> {
        self.inner.receive_spaces(bytes)
    }
    pub fn spaces_info(&self) -> Result<String, String> {
        serde_json::to_string(&self.inner.spaces_snapshot()).map_err(|e| e.to_string())
    }
    pub fn set_transfer_host(
        &mut self,
        origin: &str,
        picker: bool,
        export: bool,
        clipboard: bool,
    ) -> Result<(), String> {
        self.inner
            .set_transfer_host(origin, picker, export, clipboard)
    }
    pub fn take_transfer_task(&mut self) -> Result<String, String> {
        serde_json::to_string(&self.inner.take_transfer_task()).map_err(|e| e.to_string())
    }
    pub fn transfer_actor(&self) -> Option<String> {
        self.inner.transfer_actor().map(str::to_owned)
    }
    pub fn transfer_drop_kind(&self) -> Option<String> {
        self.inner.transfer_drop_kind().map(str::to_owned)
    }
    pub fn drop_transfer_file(&mut self) -> Result<bool, String> {
        self.inner.drop_transfer_file()
    }
    pub fn drop_transfer_url(&mut self, url: &str) -> Result<bool, String> {
        self.inner.drop_transfer_url(url)
    }
    pub fn receive_transfer(&mut self, id: u32, reply: &str) -> Result<bool, String> {
        if reply.len() > 16 * 1024 {
            return Err("Transfer reply budget".into());
        }
        self.inner.receive_transfer(
            id,
            serde_json::from_str(reply).map_err(|_| "Invalid transfer reply")?,
        )
    }
    pub fn can_update_catalog(&mut self) -> bool {
        self.inner.can_update_catalog()
    }
    pub fn update_catalog(&mut self, bytes: &[u8]) -> Result<bool, String> {
        self.inner.update_catalog(bytes)
    }
    pub fn catalog_update_pending(&self) -> bool {
        self.inner.catalog_update_pending()
    }
    pub fn catalog_hash(&self) -> String {
        otrios_core::canvas::hex(self.inner.catalog_hash())
    }
    pub fn screen(&self) -> String {
        self.inner.screen()
    }
    pub fn path(&self) -> String {
        self.inner.path()
    }
    pub fn pending_path(&self) -> String {
        self.inner.pending_path()
    }
    pub fn pending_mount_epoch(&self) -> u32 {
        self.inner.pending_mount_epoch()
    }
    pub fn navigate(&mut self, path: &str) -> Result<(), String> {
        self.inner.navigate(path)
    }
    pub fn set_private_access(&mut self, granted: bool) -> bool {
        self.inner.set_private_access(granted)
    }
    pub fn set_session_controls(&mut self, enabled: bool) -> bool {
        self.inner.set_session_controls(enabled)
    }
    pub fn take_sign_out(&mut self) -> bool {
        self.inner.take_sign_out()
    }
    pub fn auth_required(&self) -> bool {
        self.inner.auth_required()
    }
    pub fn rejected_mount_pending(&self) -> bool {
        self.inner.rejected_mount_pending()
    }
    pub fn private(&self) -> bool {
        self.inner.private()
    }
    pub fn pending_ui_ref(&self) -> String {
        self.inner.pending_ui_ref()
    }
    pub fn pending_state_ref(&self) -> String {
        self.inner.pending_state_ref()
    }
    pub fn retry_mount(&mut self) {
        self.inner.retry_mount();
    }
    pub fn reset_connection(&mut self) {
        self.inner.reset_connection();
    }
    pub fn clear_private(&mut self) {
        self.inner.clear_private();
        self.composer.clear();
    }
    pub fn input_busy(&self) -> bool {
        self.inner.input_busy()
    }
    pub fn keyboard_visible(&self) -> bool {
        self.inner.keyboard_visible()
    }
    pub fn drawing_action(&mut self, epoch: u32, code: u16) -> Result<bool, String> {
        self.inner.drawing_action(epoch, code)
    }
    pub fn copy_text(&mut self) -> Result<bool, String> {
        self.inner.copy_text()
    }
    pub fn paste_text(&mut self, epoch: u32, text: Option<String>) -> Result<bool, String> {
        self.inner.paste_text(epoch, text.as_deref())
    }
    pub fn import_text_input_clipboard(
        &mut self,
        epoch: u32,
        id: u32,
        text: &str,
    ) -> Result<bool, String> {
        self.inner.import_text_input_clipboard(epoch, id, text)
    }
    pub fn write_clipboard_text(
        &mut self,
        epoch: u32,
        text: &str,
        export: bool,
    ) -> Result<bool, String> {
        self.inner.write_clipboard_text(epoch, text, export)
    }
    pub fn take_clipboard_write(&mut self) -> Result<String, String> {
        serde_json::to_string(&self.inner.take_clipboard_write()).map_err(|e| e.to_string())
    }
    pub fn clipboard_host_result(&mut self, generation: u64, ok: bool) -> bool {
        self.inner.clipboard_host_result(generation, ok)
    }
    pub fn scroll_drawing_panel(&mut self, epoch: u32, delta: f32) -> Result<bool, String> {
        self.inner.scroll_drawing_panel(epoch, delta)
    }
    pub fn drawing_sample(&mut self, pressure: f32, pen: bool) {
        self.inner.drawing_sample(pressure, pen);
    }
    pub fn editing(&self) -> bool {
        self.inner.editing()
    }
    pub fn focus_state(&self) -> Result<String, String> {
        serde_json::to_string(&self.inner.focus_state()?).map_err(|e| e.to_string())
    }
    pub fn focus_control(&mut self, epoch: u32, id: u32, visible: bool) -> Result<bool, String> {
        self.inner.focus_control(epoch, id, visible)
    }
    pub fn focus_next(&mut self, epoch: u32, backward: bool) -> Result<bool, String> {
        self.inner.focus_next(epoch, backward)
    }
    pub fn focus_key(&mut self, epoch: u32, key: &str) -> Result<bool, String> {
        self.inner.focus_key(epoch, key)
    }
    pub fn text_inputs(&self) -> Result<String, String> {
        serde_json::to_string(&self.inner.text_inputs()?).map_err(|e| e.to_string())
    }
    pub fn replace_text_input(
        &mut self,
        epoch: u32,
        id: u32,
        text: String,
        cursor: u32,
        anchor: u32,
        selection_only: bool,
    ) -> Result<bool, String> {
        self.inner.edit_text_input(
            epoch,
            id,
            &otrios_interfaces::keyboard::Edit::Replace {
                text,
                cursor,
                anchor,
                selection_only,
            },
        )
    }
    pub fn text_input_key(&mut self, epoch: u32, id: u32, key: &str) -> Result<bool, String> {
        use otrios_interfaces::keyboard::Edit;
        if key == "Submit"
            && self
                .inner
                .text_inputs()?
                .iter()
                .any(|i| i.id == id && i.focused)
        {
            return self.inner.drawing_action(epoch, 80);
        }
        let edit = match key {
            "Enter" => Edit::Enter,
            "Tab" => Edit::Tab { backward: false },
            "BackTab" => Edit::Tab { backward: true },
            _ => return Ok(false),
        };
        self.inner.edit_text_input(epoch, id, &edit)
    }
    pub fn cancel_text_input(&mut self, epoch: u32, id: u32) -> Result<bool, String> {
        self.inner.cancel_text_input(epoch, id)
    }
    pub fn blur_text_input(&mut self, epoch: u32, id: u32) -> Result<bool, String> {
        self.inner.blur_text_input(epoch, id)
    }
    pub fn scroll_map(&mut self, epoch: u32, delta: f32) -> Result<bool, String> {
        self.inner.scroll_map(epoch, delta)
    }
    pub fn scroll_at(&mut self, epoch: u32, delta: f32, x: f32, y: f32) -> Result<bool, String> {
        self.inner.scroll_at(epoch, delta, [x, y])
    }
    pub fn oib_instantiate(
        &mut self,
        component: u64,
        name: Option<String>,
    ) -> Result<bool, String> {
        self.inner.instantiate_oib(component, name)
    }
    pub fn oib_duplicate(&mut self, instance: u64, name: Option<String>) -> Result<bool, String> {
        self.inner.duplicate_oib(instance, name)
    }
    pub fn oib_remove(&mut self, instance: u64) -> Result<bool, String> {
        self.inner.remove_oib(instance)
    }
    pub fn oib_restore(&mut self, defaults: bool) -> Result<bool, String> {
        self.inner.restore_oib(defaults)
    }
    pub fn oib_inspect(&mut self, instance: u64) -> Result<bool, String> {
        self.inner.inspect_oib(instance)
    }
    pub fn oib_property(
        &mut self,
        instance: u64,
        property: &str,
        value: &str,
    ) -> Result<bool, String> {
        if property.len() > 64 || value.len() > 1024 {
            return Err("OIB property argument budget".into());
        }
        let value: Option<otrios_interfaces::layout::Value> =
            serde_json::from_str(value).map_err(|e| e.to_string())?;
        self.inner
            .edit_oib_instance_property(instance, property, value)
    }
    /// One bounded atomic property batch, including declared component geometry.
    pub fn oib_edit(&mut self, changes: &str) -> Result<bool, String> {
        if changes.len() > 16384 {
            return Err("OIB property argument budget".into());
        }
        let changes: Vec<(u64, Option<otrios_interfaces::layout::Value>)> =
            serde_json::from_str(changes).map_err(|e| e.to_string())?;
        self.inner.edit_oib(&changes)
    }
    pub fn scroll_text_input(&mut self, epoch: u32, id: u32, offset: f32) -> Result<bool, String> {
        self.inner.scroll_text_input(epoch, id, offset)
    }
    pub fn show_keyboard(&mut self) -> Result<bool, String> {
        self.inner.show_keyboard()
    }
    pub fn back(&mut self) -> Result<bool, String> {
        self.inner.back()
    }
    pub fn cancel_input(&mut self) -> Result<bool, String> {
        self.inner.cancel()
    }
    pub fn tick(&mut self, now: f64, wall: f64) -> Result<bool, String> {
        self.inner.tick(now.max(0.) as u64, wall.max(0.) as i64)
    }
    pub fn ink_outgoing(&mut self, now: f64) -> Vec<u8> {
        self.inner.ink_outgoing(now.max(0.) as u64)
    }
    pub fn take_chat_upload_request(&mut self) -> Option<u32> {
        self.inner.take_chat_upload_request()
    }
    pub fn send_chat_attachment(
        &mut self,
        epoch: u32,
        name: &str,
        bytes: &[u8],
    ) -> Result<bool, String> {
        self.inner.send_chat_attachment(epoch, name, bytes)
    }
    pub fn take_chat_download(&mut self) -> Result<String, String> {
        serde_json::to_string(&self.inner.take_chat_download()).map_err(|e| e.to_string())
    }
    pub fn chat_outgoing(&mut self) -> Result<Option<Vec<u8>>, String> {
        self.inner.chat_outgoing()
    }
    pub fn collection_outgoing(&mut self) -> Result<Option<Vec<u8>>, String> {
        self.inner.collection_outgoing()
    }
    pub fn receive_collection(&mut self, bytes: &[u8]) -> Result<bool, String> {
        self.inner.receive_collection(bytes)
    }
    pub fn take_collection_revoked(&mut self) -> bool {
        let revoked = self.inner.take_collection_revoked();
        if revoked {
            self.composer.clear();
        }
        revoked
    }
    pub fn chat_info(&self) -> Result<String, String> {
        serde_json::to_string(&self.inner.chat_info()).map_err(|e| e.to_string())
    }
    pub fn chat_messages(&self) -> Result<String, String> {
        serde_json::to_string(&self.inner.chat_messages()).map_err(|e| e.to_string())
    }
    pub fn receive_chat(&mut self, bytes: &[u8]) -> Result<bool, String> {
        self.inner.receive_chat(bytes)
    }
    pub fn chat_disconnected(&mut self) {
        self.inner.chat_disconnected();
    }
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.inner.set_reduced_motion(reduced);
    }
    pub fn receive_ink(&mut self, bytes: &[u8], now: f64) -> Result<bool, String> {
        self.inner.receive_ink(bytes, now.max(0.) as u64)
    }
    pub fn type_text(&mut self, text: &str) -> Result<bool, String> {
        self.inner.hardware_edit(&Edit::Commit(text.into()))
    }
    pub fn key(&mut self, name: &str, select: bool) -> Result<bool, String> {
        if name == "Escape" {
            return self.inner.back();
        }
        let edit = match name {
            "Backspace" => Edit::Backspace,
            "ArrowLeft" => Edit::Left { select },
            "ArrowRight" => Edit::Right { select },
            "SelectAll" => Edit::SelectAll,
            "Tab" => Edit::Tab { backward: select },
            "Enter" => Edit::Enter,
            _ => return Ok(false),
        };
        self.inner.hardware_edit(&edit)
    }
    pub fn presentation_kind(&self) -> String {
        if self.inner.spaces_map() {
            return "spaces-map".into();
        }
        match self.inner.presentation() {
            Some(Presentation::Oib(_)) => "oib",
            Some(Presentation::Motion { .. }) => "motion",
            Some(Presentation::TextScroll { .. }) => "text-scroll",
            Some(Presentation::TextDocument { .. }) => "text-document",
            Some(Presentation::Chat) => "chat",
            Some(Presentation::Editor { .. }) => "input",
            Some(Presentation::TouchPad { ink: Some(o), .. }) if o.drawing.is_some() => {
                "shared-ink"
            }
            Some(Presentation::TouchPad { ink: Some(_), .. }) => "local-ink",
            Some(Presentation::TouchPad { .. }) => "touch-pad",
            _ => "none",
        }
        .into()
    }
    pub fn reflow_frame(&self) -> Result<Vec<u8>, String> {
        self.frame()?
            .reflow
            .as_ref()
            .map(|f| f.encode())
            .transpose()
            .map(|f| f.unwrap_or_default())
    }
    pub fn motion_intent(&self) -> Result<Vec<f32>, String> {
        Ok(match self.inner.motion_intent()? {
            Some((three_d, intent)) => vec![
                u8::from(intent.playing) as f32,
                intent.speed,
                intent.count as f32,
                u8::from(three_d) as f32,
            ],
            None => vec![],
        })
    }
    pub fn adjust_control(&mut self, id: u32, dx: i16, dy: i16) -> Result<bool, String> {
        self.inner.adjust_control(id, dx, dy)
    }
    pub fn pan_drawing(
        &mut self,
        epoch: u32,
        dx: f32,
        dy: f32,
        active: bool,
    ) -> Result<bool, String> {
        self.inner.pan_drawing(epoch, dx, dy, active)
    }
    pub fn zoom_drawing(
        &mut self,
        epoch: u32,
        factor: f32,
        x: f32,
        y: f32,
    ) -> Result<bool, String> {
        self.inner.zoom_drawing(epoch, factor, x, y)
    }
    pub fn control_value(&self, id: u32) -> Result<f64, String> {
        Ok(self.inner.control_value(id)?.unwrap_or(f64::NAN))
    }
    pub fn stress_tick(&mut self, now: f64) -> Result<bool, String> {
        self.inner.stress_tick(now)
    }
    pub fn stress_updates(&self) -> f64 {
        self.inner.stress_updates() as f64
    }
    pub fn stress_stall_ms(&self) -> f64 {
        self.inner.stress_stall_ms() as f64
    }
    pub fn control_draggable(&self, id: u32) -> Result<bool, String> {
        Ok(self.inner.order_draggable(id)
            || self.inner.scene()?.controls().iter().any(|c| {
                c.node.id == id
                    && matches!(
                        c.node.responder,
                        Some(otrios_interfaces::scene::TouchResponder::Drag(_))
                    )
            }))
    }
    pub fn control_checked(&self, id: u32) -> Result<bool, String> {
        Ok(self
            .inner
            .scene()?
            .controls()
            .iter()
            .find(|c| c.node.id == id)
            .and_then(|c| c.node.semantics.as_ref())
            .is_some_and(|s| s.checked))
    }
    pub fn control_is_toggle(&self, id: u32) -> Result<bool, String> {
        self.inner.control_is_toggle(id)
    }
    pub fn control_is_checkbox(&self, id: u32) -> Result<bool, String> {
        self.inner.control_is_checkbox(id)
    }
    pub fn outgoing(&mut self) -> Result<Option<Vec<u8>>, String> {
        self.inner.outgoing()
    }
    pub fn receive(&mut self, bytes: &[u8]) -> Result<bool, String> {
        self.inner.receive(bytes)
    }
    pub fn epoch(&self) -> u32 {
        self.inner.epoch()
    }
    pub fn ui_ref(&self) -> String {
        self.inner.ui_ref()
    }
    pub fn state_ref(&self) -> String {
        self.inner.state_ref()
    }
    pub fn title(&self) -> String {
        self.inner.title()
    }
    pub fn confirmed(&mut self) -> bool {
        self.inner.confirmed()
    }
    /// Shared runtime diagnostics, sampled in this worker rather than renderer TLS.
    pub fn resource_stats(&self) -> Result<String, String> {
        serde_json::to_string(&self.inner.resource_usage()).map_err(|e| e.to_string())
    }
    pub fn reload_ready(&self) -> bool {
        self.inner.reload_ready()
    }
    pub fn request_frame(&mut self) {
        self.demand.request();
    }
    pub fn begin_frame(&mut self) -> Option<u64> {
        self.demand.begin()
    }
    pub fn frame_presented(&mut self, serial: u64) -> bool {
        self.demand.presented(serial)
    }
    /// Assemble once per renderer credit. All following getters read this snapshot.
    pub fn prepare_frame(&mut self) -> Result<String, String> {
        let font = self.font.as_ref().ok_or("Font resource not loaded")?;
        let frame = self.composer.compose(&mut self.inner, font)?;
        serde_json::to_string(
            &serde_json::json!({"revisions": frame.revisions, "order": frame.order, "motion":frame.motion}),
        )
        .map_err(|e| e.to_string())
    }
    /// Chunk metadata pins only immutable resources in the prepared frame.
    /// Documents and reflow keep their existing independently budgeted paths.
    pub fn presentation_frame(&self) -> Result<String, String> {
        let frame = self.frame()?;
        if !frame.chunked() {
            return Ok("null".into());
        }
        let metadata = |f: &otrios_core::dashboard::retained_text::TextFrame| {
            f.chunks
                .iter()
                .map(|chunk| {
                    serde_json::json!({
                        "version":chunk.resource.version.to_string(),
                        "vertices":chunk.resource.mesh.vertices.len()/6,
                        "glyphVertices":chunk.resource.mesh.glyph_vertices.len()/16,
                        "draws":chunk.resource.mesh.draws.len()/3,
                        "views":chunk.views,"paints":chunk.paints.as_ref(),
                    })
                })
                .collect::<Vec<_>>()
        };
        serde_json::to_string(&serde_json::json!({
            "epoch":frame.presentation_epoch.to_string(),
            "base":metadata(&frame.base),
            "overlay":frame.overlay.as_ref().map_or_else(Vec::new, metadata),
        }))
        .map_err(|e| e.to_string())
    }
    pub fn presentation_chunk_vertices(
        &self,
        layer: &str,
        version: &str,
    ) -> Result<Vec<f32>, String> {
        Ok(self
            .presentation_chunk(layer, version)?
            .resource
            .mesh
            .vertices
            .clone())
    }
    pub fn presentation_chunk_glyphs(
        &self,
        layer: &str,
        version: &str,
    ) -> Result<Vec<f32>, String> {
        Ok(self
            .presentation_chunk(layer, version)?
            .resource
            .mesh
            .glyph_vertices
            .clone())
    }
    pub fn presentation_chunk_draws(&self, layer: &str, version: &str) -> Result<Vec<u32>, String> {
        Ok(self
            .presentation_chunk(layer, version)?
            .resource
            .mesh
            .draws
            .clone())
    }
    pub fn presentation_chunk_styles(
        &self,
        layer: &str,
        version: &str,
    ) -> Result<Vec<f32>, String> {
        Ok(self
            .presentation_chunk(layer, version)?
            .resource
            .styles
            .as_ref()
            .clone())
    }
    /// Metadata and resource IDs only. The worker transfers each RGBA image once
    /// per graphics generation; changing poses transfer only the vertex buffer.
    pub fn drawing_frame(&self) -> Result<String, String> {
        serde_json::to_string(&self.frame()?.drawing).map_err(|e| e.to_string())
    }
    pub fn drawing_vertices(&self, id: u64) -> Result<Vec<f32>, String> {
        Ok(self
            .frame()?
            .drawing
            .as_ref()
            .and_then(|f| f.resources.iter().find(|r| r.version == id))
            .ok_or("Missing world chunk")?
            .vertices
            .clone())
    }
    pub fn model_frame(&self) -> Result<String, String> {
        let Some(model) = &self.frame()?.model_effects else {
            return Ok("null".into());
        };
        serde_json::to_string(&serde_json::json!({
            "depth":model.depth,
            "batches":model.batches.iter().map(|b|serde_json::json!({
                "first":b.first,"count":b.count,"texture":b.texture.id.iter().map(|n|format!("{n:02x}")).collect::<String>(),
                "doubleSided":b.double_sided,"width":b.texture.width,"height":b.texture.height,"repeat":b.texture.repeat,
            })).collect::<Vec<_>>()
        })).map_err(|e|e.to_string())
    }
    pub fn model_vertices(&self) -> Result<Vec<f32>, String> {
        Ok(self
            .frame()?
            .model_effects
            .as_ref()
            .map_or_else(Vec::new, |m| m.vertices.clone()))
    }
    pub fn model_texture(&self, id: &str) -> Result<Vec<u8>, String> {
        let frame = self.frame()?;
        let texture = frame.model_effects.as_ref().and_then(|m| {
            m.batches.iter().find(|b| {
                b.texture
                    .id
                    .iter()
                    .map(|n| format!("{n:02x}"))
                    .collect::<String>()
                    == id
            })
        });
        texture
            .map(|b| b.texture.rgba.clone())
            .ok_or_else(|| "Unknown model texture resource".into())
    }
    pub fn effect_vertices(&self) -> Result<Vec<f32>, String> {
        Ok(self.frame()?.effects.as_ref().clone())
    }
    pub fn vertices(&self) -> Result<Vec<f32>, String> {
        Ok(self.frame()?.base.mesh.vertices.clone())
    }
    pub fn glyph_vertices(&self) -> Result<Vec<f32>, String> {
        Ok(self.frame()?.base.mesh.glyph_vertices.clone())
    }
    pub fn draws(&self) -> Result<Vec<u32>, String> {
        Ok(self.frame()?.base.mesh.draws.clone())
    }
    pub fn text_generation(&self) -> Result<u32, String> {
        Ok(self.frame()?.revisions.content)
    }
    pub fn text_paints(&self) -> Result<Vec<f32>, String> {
        Ok(self.frame()?.base.paints.as_ref().clone())
    }
    pub fn overlay_paints(&self) -> Result<Vec<f32>, String> {
        Ok(self
            .frame()?
            .overlay
            .as_ref()
            .map_or_else(Vec::new, |f| f.paints.as_ref().clone()))
    }
    pub fn text_styles(&self) -> Result<Vec<f32>, String> {
        Ok(self.frame()?.base.styles.as_ref().clone())
    }
    pub fn text_views(&self) -> Result<Vec<f32>, String> {
        Ok(self.frame()?.base.views.clone())
    }
    /// Metadata only on warm scrolls. This pins exactly the immutable resources
    /// named by the current transfer snapshot until the next metadata request.
    pub fn document_frame(&mut self) -> Result<String, String> {
        let Some(frame) = &self.frame()?.document else {
            return Ok("null".into());
        };
        serde_json::to_string(&serde_json::json!({
            "epoch": frame.epoch.to_string(), "em": frame.em, "loading": frame.loading,
            "draws": frame.draws.iter().map(|d| serde_json::json!({
                "version": d.chunk.version.to_string(), "view": d.view,
                "glyphs": d.chunk.clusters.len(), "geometry": d.chunk.mesh.vertices.len() / 6
            })).collect::<Vec<_>>()
        }))
        .map_err(|e| e.to_string())
    }
    pub fn document_chunk_vertices(&self, version: &str) -> Result<Vec<f32>, String> {
        let version = version
            .parse::<u64>()
            .map_err(|_| "Invalid document version")?;
        self.frame()?
            .document
            .as_ref()
            .and_then(|f| f.draws.iter().find(|d| d.chunk.version == version))
            .map(|d| d.chunk.mesh.glyph_vertices.clone())
            .ok_or_else(|| "Document resource is outside the pinned transfer snapshot".into())
    }
    pub fn document_chunk_geometry(&self, version: &str) -> Result<Vec<f32>, String> {
        let version = version
            .parse::<u64>()
            .map_err(|_| "Invalid document version")?;
        self.frame()?
            .document
            .as_ref()
            .and_then(|f| f.draws.iter().find(|d| d.chunk.version == version))
            .map(|d| d.chunk.mesh.vertices.clone())
            .ok_or_else(|| "Document resource is outside the pinned transfer snapshot".into())
    }
    pub fn overlay_vertices(&self) -> Result<Vec<f32>, String> {
        Ok(self
            .frame()?
            .overlay
            .as_ref()
            .map_or_else(Vec::new, |f| f.mesh.vertices.clone()))
    }
    pub fn overlay_glyph_vertices(&self) -> Result<Vec<f32>, String> {
        Ok(self
            .frame()?
            .overlay
            .as_ref()
            .map_or_else(Vec::new, |f| f.mesh.glyph_vertices.clone()))
    }
    pub fn overlay_draws(&self) -> Result<Vec<u32>, String> {
        Ok(self
            .frame()?
            .overlay
            .as_ref()
            .map_or_else(Vec::new, |f| f.mesh.draws.clone()))
    }
    pub fn overlay_styles(&self) -> Result<Vec<f32>, String> {
        Ok(self
            .frame()?
            .overlay
            .as_ref()
            .map_or_else(Vec::new, |f| f.styles.as_ref().clone()))
    }
    pub fn overlay_views(&self) -> Result<Vec<f32>, String> {
        Ok(self
            .frame()?
            .overlay
            .as_ref()
            .map_or_else(Vec::new, |f| f.views.clone()))
    }
    pub fn set_font(&mut self, bytes: &[u8], hash: &str) -> Result<(), String> {
        let font = Arc::new(Font::from_zstd(bytes, hash)?);
        self.inner.set_font(font.clone());
        self.font = Some(font);
        self.composer.clear();
        Ok(())
    }
    pub fn set_emoji_resource(&self, bytes: Vec<u8>) -> Result<(), String> {
        Font::install_emoji_resource(bytes)
    }
    pub fn font_emoji_raster(&self, id: u32) -> Result<Vec<u8>, String> {
        self.font
            .as_ref()
            .ok_or("Font resource not loaded")?
            .emoji_raster(id)
    }
    pub fn font_dimensions(&self) -> Result<Vec<u32>, String> {
        let a = self
            .font
            .as_ref()
            .ok_or("Font resource not loaded")?
            .atlas();
        Ok(vec![
            a.curve_width,
            a.curve_height,
            a.band_width,
            a.band_height,
        ])
    }
    pub fn font_curves(&self) -> Result<Vec<f32>, String> {
        Ok(self
            .font
            .as_ref()
            .ok_or("Font resource not loaded")?
            .atlas()
            .curves
            .clone())
    }
    pub fn font_bands(&self) -> Result<Vec<u8>, String> {
        Ok(self
            .font
            .as_ref()
            .ok_or("Font resource not loaded")?
            .atlas()
            .bands
            .clone())
    }

    pub fn text(&self) -> Result<String, String> {
        self.inner.accessibility_text()
    }
    pub fn controls(&self) -> Result<Vec<u32>, String> {
        self.inner.control_ids()
    }
    pub fn label(&self, id: u32) -> Result<String, String> {
        self.inner.control_label(id)
    }
    pub fn bounds(&self, id: u32) -> Result<Vec<f32>, String> {
        Ok(self
            .inner
            .control_bounds(id)?
            .map_or_else(Vec::new, |b| b.to_vec()))
    }
    pub fn activate(&mut self, epoch: u32, id: u32) -> Result<bool, String> {
        self.inner.activate(epoch, id)
    }
    pub fn pointer(
        &mut self,
        epoch: u32,
        phase: u8,
        id: u32,
        x: f32,
        y: f32,
        at: f64,
    ) -> Result<bool, String> {
        if !at.is_finite() || at < 0. {
            return Err("Invalid pointer sample time".into());
        }
        let phase = match phase {
            0 => PointerPhase::Down,
            1 => PointerPhase::Move,
            2 => PointerPhase::Up,
            3 => PointerPhase::Cancel,
            _ => return Err("Invalid pointer phase".into()),
        };
        self.inner.pointer_at(
            epoch,
            PointerEvent {
                id,
                phase,
                position: [x, y],
            },
            at as u64,
        )
    }
}

impl CanvasApp {
    fn presentation_chunk(
        &self,
        layer: &str,
        version: &str,
    ) -> Result<&otrios_core::dashboard::retained_text::TextChunk, String> {
        let frame = self.frame()?;
        let text = match layer {
            "base" => Some(&frame.base),
            "overlay" => frame.overlay.as_ref(),
            _ => None,
        }
        .ok_or("Unknown presentation layer")?;
        let version = version
            .parse::<u64>()
            .map_err(|_| "Invalid presentation resource version")?;
        text.chunks
            .iter()
            .find(|chunk| chunk.resource.version == version)
            .ok_or_else(|| "Presentation resource is outside the pinned frame".into())
    }
    fn frame(&self) -> Result<&Frame, String> {
        self.composer
            .frame()
            .ok_or_else(|| "Frame has not been prepared".into())
    }
}

/// Has no CRDT, networking, storage, navigation or app-owned text.
#[wasm_bindgen]
#[derive(Default)]
pub struct CanvasPresentation {
    font: Option<Arc<Font>>,
    rendered_hud: Option<(u64, Mesh)>,
    reflow: Option<otrios_core::canvas::reflow::Presenter>,
    reflow_mesh: Mesh,
    updates: u64,
    inner: otrios_core::dashboard::motion::Presenter,
    scroll_hud_mesh: Mesh,
    motion_viewport: Option<[f32; 4]>,
}
#[wasm_bindgen]
impl CanvasPresentation {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }
    pub fn set_reflow(&mut self, bytes: &[u8], now: f64) -> Result<(), String> {
        if bytes.is_empty() {
            self.reflow = None;
            self.reflow_mesh = Mesh::default();
            return Ok(());
        }
        let frame = otrios_core::canvas::reflow::Frame::decode(bytes)?;
        let presenter = self.reflow.get_or_insert_with(Default::default);
        presenter.update(frame, self.font.as_ref().ok_or("Missing font")?, now)
    }
    pub fn reflow_active(&self, now: f64) -> bool {
        self.reflow.as_ref().is_some_and(|p| p.active(now))
    }
    pub fn reflow_vertices(&mut self, now: f64) -> Vec<f32> {
        self.reflow_mesh = self
            .reflow
            .as_mut()
            .map(|p| p.mesh(now))
            .unwrap_or_default();
        self.reflow_mesh.vertices.clone()
    }
    pub fn reflow_glyphs(&self) -> Vec<f32> {
        self.reflow_mesh.glyph_vertices.clone()
    }
    pub fn reflow_draws(&self) -> Vec<u32> {
        self.reflow_mesh.draws.clone()
    }
    pub fn set_motion_viewport(&mut self, bounds: &[f32]) -> Result<(), String> {
        let next = if bounds.is_empty() {
            None
        } else {
            if bounds.len() != 4
                || bounds.iter().any(|n| !n.is_finite())
                || bounds[2] <= 0.
                || bounds[3] <= 0.
            {
                return Err("Invalid motion viewport".into());
            }
            Some([bounds[0], bounds[1], bounds[2], bounds[3]])
        };
        self.motion_viewport = next;
        Ok(())
    }
    pub fn vertices(
        &mut self,
        three_d: bool,
        playing: bool,
        speed: f32,
        count: u16,
        now: f64,
        updates: f64,
    ) -> Result<Vec<f32>, String> {
        let i = otrios_core::dashboard::motion::Intent {
            playing,
            speed,
            count,
        };
        i.validate()?;
        self.updates = updates.max(0.) as u64;
        Ok(if let Some(bounds) = self.motion_viewport {
            self.inner.geometry_in(three_d, i, now, bounds).vertices
        } else {
            self.inner
                .mesh(three_d, i, now, updates.max(0.) as u64)
                .vertices
        })
    }
    pub fn motion_hud_label(&self) -> String {
        self.inner.hud_label(self.updates)
    }
    pub fn suspend(&mut self) {
        self.inner.suspend();
    }
    pub fn hud_revision(&self) -> f64 {
        self.inner.hud_revision() as f64
    }
    pub fn hud(&mut self) -> Result<Vec<f32>, String> {
        Ok(self.compose_hud()?.vertices.clone())
    }
    pub fn hud_glyph_vertices(&mut self) -> Result<Vec<f32>, String> {
        Ok(self.compose_hud()?.glyph_vertices.clone())
    }
    pub fn hud_draws(&mut self) -> Result<Vec<u32>, String> {
        Ok(self.compose_hud()?.draws.clone())
    }
    pub fn set_font(&mut self, bytes: &[u8], hash: &str) -> Result<(), String> {
        self.font = Some(Arc::new(Font::from_zstd(bytes, hash)?));
        self.rendered_hud = None;
        Ok(())
    }
    pub fn set_emoji_resource(&self, bytes: Vec<u8>) -> Result<(), String> {
        Font::install_emoji_resource(bytes)
    }
    pub fn font_emoji_raster(&self, id: u32) -> Result<Vec<u8>, String> {
        self.font
            .as_ref()
            .ok_or("Font resource not loaded")?
            .emoji_raster(id)
    }
    pub fn font_dimensions(&self) -> Result<Vec<u32>, String> {
        let a = self
            .font
            .as_ref()
            .ok_or("Font resource not loaded")?
            .atlas();
        Ok(vec![
            a.curve_width,
            a.curve_height,
            a.band_width,
            a.band_height,
        ])
    }
    pub fn font_curves(&self) -> Result<Vec<f32>, String> {
        Ok(self
            .font
            .as_ref()
            .ok_or("Font resource not loaded")?
            .atlas()
            .curves
            .clone())
    }
    pub fn font_bands(&self) -> Result<Vec<u8>, String> {
        Ok(self
            .font
            .as_ref()
            .ok_or("Font resource not loaded")?
            .atlas()
            .bands
            .clone())
    }

    pub fn stats(&self) -> String {
        self.inner.stats()
    }
    pub fn scroll_hud(&mut self, label: &str, width: f32, height: f32) -> Result<Vec<f32>, String> {
        let mesh = otrios_core::canvas::text_scroll::hud(
            label,
            [width, height],
            self.font.as_ref().ok_or("Missing font")?,
        )?;
        self.scroll_hud_mesh = mesh;
        Ok(self.scroll_hud_mesh.vertices.clone())
    }
    pub fn scroll_hud_glyphs(&self) -> Vec<f32> {
        self.scroll_hud_mesh.glyph_vertices.clone()
    }
    pub fn scroll_hud_draws(&self) -> Vec<u32> {
        self.scroll_hud_mesh.draws.clone()
    }
}

impl CanvasPresentation {
    fn compose_hud(&mut self) -> Result<&Mesh, String> {
        let revision = self.inner.hud_revision();
        if self
            .rendered_hud
            .as_ref()
            .is_none_or(|(old, _)| *old != revision)
        {
            let font = self.font.as_ref().ok_or("Font resource not loaded")?;
            let mesh = otrios_core::dashboard::motion::render_hud_with_font(
                &self.inner.hud_label(self.updates),
                font,
            );
            self.rendered_hud = Some((revision, mesh));
        }
        Ok(&self.rendered_hud.as_ref().ok_or("No HUD")?.1)
    }
}

#[cfg(feature = "merkle-probe")]
mod merkle_probe;
