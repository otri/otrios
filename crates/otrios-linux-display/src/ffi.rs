// SPDX-License-Identifier: Apache-2.0
//! The only unsafe Rust module in the project. Invariants: the opaque C owner
//! stays on its creating thread; calls borrow slices synchronously; Drop runs
//! once after the final borrow. C includes the platform ABI headers. No raw
//! pointer or ownership transfer is exposed to callers. The safe emoji provider
//! is retained in a stable Box and called synchronously on this thread; C never
//! owns it, invokes it during destruction, or lets a panic cross FFI (RFC 0001).
use crate::validate_mesh;
use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    marker::PhantomData,
    ptr::NonNull,
    rc::Rc,
};
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Flip {
    pub usec: u64,
    pub sequence: u32,
    pub crtc: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Info {
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub stride: u32,
    pub red: i32,
    pub green: i32,
    pub blue: i32,
    pub alpha: i32,
}
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Touch {
    pub phase: i32,
    /// Stable evdev slot identity for the lifetime of a contact.
    pub id: u32,
    pub x: f32,
    pub y: f32,
    /// Sample age when read, preserving evdev timing through batched delivery.
    pub age_us: u64,
}
unsafe extern "C" {
    fn ot_open(
        card: *const c_char,
        input: *const c_char,
        width: u32,
        height: u32,
        rgb565: c_int,
        headless: c_int,
        error: *mut c_char,
        capacity: usize,
    ) -> *mut c_void;
    fn ot_close(d: *mut c_void);
    fn ot_error(d: *mut c_void) -> *const c_char;
    fn ot_get_info(d: *mut c_void, info: *mut Info);
    fn ot_world_upload(d: *mut c_void, slot: u32, vertices: *const f32, floats: usize) -> c_int;
    fn ot_world_frame(
        d: *mut c_void,
        slots: *const u32,
        origins: *const f32,
        styles: *const f32,
        count: usize,
        camera: *const f32,
    ) -> c_int;
    fn ot_upload(d: *mut c_void, slot: u32, vertices: *const f32, floats: usize) -> c_int;
    fn ot_model_texture(
        d: *mut c_void,
        slot: u32,
        width: u32,
        height: u32,
        repeat_s: c_int,
        repeat_t: c_int,
        rgba: *const u8,
        bytes: usize,
    ) -> c_int;
    fn ot_model_upload(
        d: *mut c_void,
        vertices: *const f32,
        floats: usize,
        draws: *const u32,
        words: usize,
        depth: *const f32,
    ) -> c_int;
    fn ot_draw(d: *mut c_void, projection: *const f32, animated: c_int) -> c_int;
    fn ot_draw_slots(
        d: *mut c_void,
        projection: *const f32,
        slots: *const u32,
        count: usize,
    ) -> c_int;
    fn ot_retire_slot(d: *mut c_void, slot: u32) -> c_int;
    fn ot_set_font(
        d: *mut c_void,
        cw: u32,
        ch: u32,
        curves: *const f32,
        cf: usize,
        bw: u32,
        bh: u32,
        bands: *const u8,
        bb: usize,
    ) -> c_int;
    fn ot_set_emoji_rasterizer(
        d: *mut c_void,
        rasterize: unsafe extern "C" fn(*mut c_void, u32, *mut u8, usize) -> c_int,
        context: *mut c_void,
    );
    fn ot_upload_text(
        d: *mut c_void,
        slot: u32,
        vertices: *const f32,
        floats: usize,
        draws: *const u32,
        draw_words: usize,
    ) -> c_int;
    fn ot_linear_scene(d: *mut c_void) -> c_int;
    fn ot_text_stats(d: *mut c_void, stats: *mut u64);
    fn ot_text_paints(d: *mut c_void, slot: u32, paints: *const f32, floats: usize) -> c_int;
    fn ot_text_styles(d: *mut c_void, slot: u32, styles: *const f32, floats: usize) -> c_int;
    fn ot_text_views(d: *mut c_void, slot: u32, views: *const f32, floats: usize) -> c_int;
    fn ot_present(d: *mut c_void, flip: *mut Flip) -> c_int;
    fn ot_input(d: *mut c_void, events: *mut Touch, capacity: usize) -> c_int;
    fn ot_touch_open(path: *const c_char, error: *mut c_char, capacity: usize) -> *mut c_void;
    fn ot_touch_error(input: *mut c_void) -> *const c_char;
    fn ot_touch_read(input: *mut c_void, events: *mut Touch, capacity: usize) -> c_int;
    fn ot_touch_close(input: *mut c_void);
    fn ot_pixels(d: *mut c_void, rgba: *mut u8, length: usize) -> c_int;
}
struct EmojiRasterizer {
    callback: Box<dyn Fn(u32) -> Result<Vec<u8>, String>>,
}
// C calls only synchronously on Display's owner thread. The boxed context stays
// stable until it is replaced, or until ot_close completes before field Drop.
unsafe extern "C" fn rasterize_emoji(
    context: *mut c_void,
    id: u32,
    alpha: *mut u8,
    bytes: usize,
) -> c_int {
    if context.is_null() || alpha.is_null() || bytes != 64 * 64 {
        return -1;
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: C retains exactly the stable EmojiRasterizer allocation owned
        // by Display and borrows it only during a synchronous graphics call.
        let source = unsafe { &*context.cast::<EmojiRasterizer>() };
        let tile = (source.callback)(id)?;
        if tile.len() != bytes {
            return Err("Invalid emoji tile size".to_string());
        }
        // SAFETY: C supplies a writable 64x64 alpha staging array for this call;
        // the source Vec owns a separate allocation and both lengths agree.
        unsafe { std::ptr::copy_nonoverlapping(tile.as_ptr(), alpha, bytes) };
        Ok::<(), String>(())
    }));
    if matches!(result, Ok(Ok(()))) { 0 } else { -1 }
}
pub struct Display {
    owner: NonNull<c_void>,
    emoji_rasterizer: Option<Box<EmojiRasterizer>>,
    model_texture_ids: [Option<[u8; 32]>; 4],
    _thread: PhantomData<Rc<()>>,
}
impl Display {
    pub fn open(card: &str, input: &str, size: [u32; 2], rgb565: bool) -> Result<Self, String> {
        Self::create(card, input, size, rgb565, false)
    }
    /// Graphics only; a separately owned TouchInput can run on the input thread.
    pub fn open_graphics(card: &str, size: [u32; 2], rgb565: bool) -> Result<Self, String> {
        Self::create(card, "", size, rgb565, false)
    }
    /// Mesa-only pbuffer for shader/pixel acceptance without DRM ownership.
    pub fn headless(size: [u32; 2], rgb565: bool) -> Result<Self, String> {
        Self::create("", "", size, rgb565, true)
    }
    fn create(
        card: &str,
        input: &str,
        [w, h]: [u32; 2],
        rgb565: bool,
        headless: bool,
    ) -> Result<Self, String> {
        if w == 0 || h == 0 || w > 4096 || h > 4096 {
            return Err("Invalid surface dimensions".into());
        }
        let card = CString::new(card).map_err(|e| e.to_string())?;
        let input = CString::new(input).map_err(|e| e.to_string())?;
        let mut error = [0 as c_char; 512];
        // SAFETY: C borrows valid strings/error buffer synchronously and returns
        // either NULL or sole ownership of a fully initialized opaque object.
        let pointer = unsafe {
            ot_open(
                card.as_ptr(),
                input.as_ptr(),
                w,
                h,
                rgb565.into(),
                headless.into(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        let owner = NonNull::new(pointer).ok_or_else(|| {
            unsafe { CStr::from_ptr(error.as_ptr()) }
                .to_string_lossy()
                .into_owned()
        })?;
        Ok(Self {
            owner,
            emoji_rasterizer: None,
            model_texture_ids: [None; 4],
            _thread: PhantomData,
        })
    }
    fn result(&self, status: i32) -> Result<(), String> {
        if status < 0 {
            // SAFETY: owner is live; adapter returns a NUL-terminated internal buffer.
            Err(unsafe { CStr::from_ptr(ot_error(self.owner.as_ptr())) }
                .to_string_lossy()
                .into_owned())
        } else {
            Ok(())
        }
    }
    pub fn info(&self) -> Info {
        let mut info = Info::default();
        // SAFETY: live owner, correctly sized initialized output, no retention.
        unsafe { ot_get_info(self.owner.as_ptr(), &mut info) };
        info
    }
    /// Immutable texture resources are uploaded only when the content changes.
    pub fn model_texture(
        &mut self,
        slot: u32,
        id: [u8; 32],
        size: [u32; 2],
        repeat: [bool; 2],
        rgba: &[u8],
    ) -> Result<(), String> {
        let [w, h] = size;
        if slot >= 4
            || w == 0
            || h == 0
            || w > 1024
            || h > 1024
            || rgba.len() != w as usize * h as usize * 4
        {
            return Err("Invalid model texture dimensions".into());
        }
        if self.model_texture_ids[slot as usize] == Some(id) {
            return Ok(());
        }
        // SAFETY: checked dimensions and live owner; C copies pixels to GL during this call.
        self.result(unsafe {
            ot_model_texture(
                self.owner.as_ptr(),
                slot,
                w,
                h,
                repeat[0].into(),
                repeat[1].into(),
                rgba.as_ptr(),
                rgba.len(),
            )
        })?;
        self.model_texture_ids[slot as usize] = Some(id);
        Ok(())
    }
    /// Geometry and draw ranges are validated before crossing the graphics ABI.
    pub fn upload_model(
        &mut self,
        vertices: &[f32],
        draws: &[u32],
        depth: [f32; 2],
    ) -> Result<(), String> {
        crate::validate_model(vertices, draws, depth)?;
        // SAFETY: bounded finite slices; C checks draw ranges and borrows/copies synchronously.
        self.result(unsafe {
            ot_model_upload(
                self.owner.as_ptr(),
                vertices.as_ptr(),
                vertices.len(),
                draws.as_ptr(),
                draws.len(),
                depth.as_ptr(),
            )
        })
    }
    pub fn upload(&mut self, slot: u32, vertices: &[f32]) -> Result<(), String> {
        self.upload_geometry(slot, vertices)?;
        // SAFETY: a live same-thread owner and zero-length slices; C does not
        // dereference either pointer. Geometry-only uploads retire prior text.
        self.result(unsafe {
            ot_upload_text(
                self.owner.as_ptr(),
                slot,
                std::ptr::null(),
                0,
                std::ptr::null(),
                0,
            )
        })
    }
    fn upload_geometry(&mut self, slot: u32, vertices: &[f32]) -> Result<(), String> {
        if slot >= crate::MAX_SCENE_SLOTS {
            return Err("Invalid VBO slot".into());
        }
        validate_mesh(vertices)?;
        // SAFETY: bounded, finite, complete mesh; C copies before returning.
        self.result(unsafe {
            ot_upload(self.owner.as_ptr(), slot, vertices.as_ptr(), vertices.len())
        })
    }
    /// Upload the immutable quadratic/band resource once; no font ownership crosses FFI.
    pub fn set_font(
        &mut self,
        cw: u32,
        ch: u32,
        curves: &[f32],
        bw: u32,
        bh: u32,
        bands: &[u8],
    ) -> Result<(), String> {
        for (w, h, len) in [(cw, ch, curves.len()), (bw, bh, bands.len())] {
            if w == 0
                || h == 0
                || w > 4096
                || h > 4096
                || u64::from(w) * u64::from(h) > 65536
                || len as u64 != u64::from(w) * u64::from(h) * 4
            {
                return Err("Invalid font texture dimensions".into());
            }
        }
        if curves.iter().any(|v| !v.is_finite() || v.abs() > 4.) {
            return Err("Invalid font curve coordinate".into());
        }
        // SAFETY: validated dimensions exactly bound both borrowed arrays. C
        // converts/copies before return and retains only owned GL textures.
        self.result(unsafe {
            ot_set_font(
                self.owner.as_ptr(),
                cw,
                ch,
                curves.as_ptr(),
                curves.len(),
                bw,
                bh,
                bands.as_ptr(),
                bands.len(),
            )
        })
    }
    /// Supply bounded single-channel alpha tiles on the first visible use of an emoji.
    /// The graphics owner retains the callback and owns all cached GPU pages.
    pub fn set_emoji_rasterizer(
        &mut self,
        rasterizer: impl Fn(u32) -> Result<Vec<u8>, String> + 'static,
    ) {
        let mut source = Box::new(EmojiRasterizer {
            callback: Box::new(rasterizer),
        });
        // SAFETY: Box keeps the context address stable; the C owner borrows it
        // synchronously on this thread. It is replaced before the old box drops.
        unsafe {
            ot_set_emoji_rasterizer(
                self.owner.as_ptr(),
                rasterize_emoji,
                (&mut *source as *mut EmojiRasterizer).cast(),
            )
        };
        self.emoji_rasterizer = Some(source);
    }
    /// Retained colored triangles and indexed glyph quads share one ordered plan.
    pub fn upload_scene(
        &mut self,
        slot: u32,
        vertices: &[f32],
        glyphs: &[f32],
        draws: &[u32],
    ) -> Result<(), String> {
        crate::validate_text_mesh(glyphs, draws, vertices.len() / 6)?;
        self.upload_geometry(slot, vertices)?;
        // SAFETY: complete bounded quads and validated ranges; C copies the
        // arrays synchronously and creates its own vertex/index buffers.
        self.result(unsafe {
            ot_upload_text(
                self.owner.as_ptr(),
                slot,
                glyphs.as_ptr(),
                glyphs.len(),
                draws.as_ptr(),
                draws.len(),
            )
        })
    }
    /// Exact linear-light composition is an explicit diagnostic mode. The
    /// default directly blends authored sRGB colors using coverage alpha.
    pub fn linear_scene_enabled(&self) -> bool {
        // SAFETY: live, same-thread owner; reads a construction-time flag.
        unsafe { ot_linear_scene(self.owner.as_ptr()) != 0 }
    }
    pub fn glyph_cache_stats(&self) -> [u64; 3] {
        let mut stats = [0; 3];
        // SAFETY: fixed ABI writes exactly three u64 counters, no retention.
        unsafe { ot_text_stats(self.owner.as_ptr(), stats.as_mut_ptr()) };
        stats
    }
    /// Update only culled draw ranges, translations and clipping rectangles.
    pub fn text_views(&mut self, slot: u32, views: &[f32]) -> Result<(), String> {
        if slot >= crate::MAX_SCENE_SLOTS
            || views.len() > 4096 * 8
            || !views.len().is_multiple_of(8)
            || views.iter().any(|v| !v.is_finite() || v.abs() > 100_000.)
        {
            return Err("Invalid text viewports".into());
        }
        // SAFETY: bounded finite borrowed scalars, copied synchronously; C checks
        // integral ranges against the admitted draw plan before retaining them.
        self.result(unsafe {
            ot_text_views(self.owner.as_ptr(), slot, views.as_ptr(), views.len())
        })
    }
    /// Straight RGBA per ordered draw; empty uses legacy vertex colors.
    pub fn text_paints(&mut self, slot: u32, paints: &[f32]) -> Result<(), String> {
        if slot >= crate::MAX_SCENE_SLOTS
            || paints.len() > 4096 * 4
            || !paints.len().is_multiple_of(4)
            || paints
                .iter()
                .any(|v| !v.is_finite() || !(0. ..=1.).contains(v))
        {
            return Err("Invalid scene paints".into());
        }
        // SAFETY: bounded finite borrowed RGBA copied synchronously; C verifies
        // dimensions against the admitted ordered draw plan before replacing it.
        self.result(unsafe {
            ot_text_paints(self.owner.as_ptr(), slot, paints.as_ptr(), paints.len())
        })
    }
    /// Immutable logical font em per draw. Zero retains legacy inference.
    pub fn text_styles(&mut self, slot: u32, styles: &[f32]) -> Result<(), String> {
        if slot >= crate::MAX_SCENE_SLOTS
            || styles.len() > 4096
            || styles
                .iter()
                .any(|v| !v.is_finite() || *v < 0. || *v > 1000000.)
        {
            return Err("Invalid text styles".into());
        }
        // SAFETY: finite bounded borrowed values, synchronously copied. C checks
        // draw-plan dimensions and conflicting ranges before replacing metadata.
        self.result(unsafe {
            ot_text_styles(self.owner.as_ptr(), slot, styles.as_ptr(), styles.len())
        })
    }
    pub fn draw(&mut self, projection: [f32; 9], animated: bool) -> Result<(), String> {
        if projection
            .iter()
            .any(|v| !v.is_finite() || v.abs() > 100_000.)
        {
            return Err("Invalid projection".into());
        }
        // SAFETY: live same-thread context; C consumes exactly nine floats.
        self.result(unsafe { ot_draw(self.owner.as_ptr(), projection.as_ptr(), animated.into()) })
    }
    pub fn present(&mut self) -> Result<Flip, String> {
        let mut flip = Flip::default();
        // SAFETY: output ABI matches C and remains borrowed until flip completes.
        self.result(unsafe { ot_present(self.owner.as_ptr(), &mut flip) })?;
        Ok(flip)
    }
    /// Ordered resident resources. The caller retains their buffers and updates
    /// only views until an independently versioned resource changes.
    pub fn world_upload(&mut self, slot: u32, vertices: &[f32]) -> Result<(), String> {
        if slot >= 256
            || vertices.len() % 36 != 0
            || vertices.len() > 63 * 36
            || vertices.iter().any(|n| !n.is_finite() || n.abs() > 262144.)
        {
            return Err("World vertex bounds".into());
        }
        // SAFETY: synchronous bounded slice; C copies into its owned GL buffer.
        let result = unsafe {
            ot_world_upload(self.owner.as_ptr(), slot, vertices.as_ptr(), vertices.len())
        };
        self.result(result)
    }
    pub fn world_frame(
        &mut self,
        slots: &[u32],
        origins: &[f32],
        camera: [f32; 6],
    ) -> Result<(), String> {
        if slots.len() > 256 {
            return Err("World draw count".into());
        }
        let styles = (0..slots.len())
            .flat_map(|_| [3., 0., 94. / 255., 218. / 255., 231. / 255., 1.])
            .collect::<Vec<_>>();
        self.world_frame_styled(slots, origins, &styles, camera)
    }
    pub fn world_frame_styled(
        &mut self,
        slots: &[u32],
        origins: &[f32],
        styles: &[f32],
        camera: [f32; 6],
    ) -> Result<(), String> {
        if slots.len() > 256
            || origins.len() != slots.len() * 2
            || styles.len() != slots.len() * 6
            || styles.chunks_exact(6).any(|v| {
                !v[0].is_finite()
                    || !(0.25..=16.).contains(&v[0])
                    || ![0., 1.].contains(&v[1])
                    || v[2..]
                        .iter()
                        .any(|n| !n.is_finite() || !(0. ..=1.).contains(n))
            })
            || slots.iter().any(|n| *n >= 256)
            || origins
                .iter()
                .chain(camera.iter())
                .any(|n| !n.is_finite() || n.abs() > 2e9)
            || camera[0] <= 0.
            || camera[0] > 8192.
            || camera[1..3].iter().any(|n| !(1. ..=8192.).contains(n))
            || !(1. ..=160.).contains(&camera[3])
        {
            return Err("World camera bounds".into());
        }
        // SAFETY: bounded matching slices copied synchronously; no retained Rust pointers.
        let result = unsafe {
            ot_world_frame(
                self.owner.as_ptr(),
                slots.as_ptr(),
                origins.as_ptr(),
                styles.as_ptr(),
                slots.len(),
                camera.as_ptr(),
            )
        };
        self.result(result)
    }
    pub fn draw_slots(&mut self, projection: [f32; 9], slots: &[u32]) -> Result<(), String> {
        if projection
            .iter()
            .any(|v| !v.is_finite() || v.abs() > 100_000.)
            || slots.len() > crate::MAX_SCENE_SLOTS as usize
            || slots.iter().any(|s| *s >= crate::MAX_SCENE_SLOTS)
        {
            return Err("Invalid ordered scene resources".into());
        }
        // SAFETY: bounded finite projection, validated slot IDs, synchronous
        // borrowed arrays. C keeps no pointers and rechecks dimensions.
        self.result(unsafe {
            ot_draw_slots(
                self.owner.as_ptr(),
                projection.as_ptr(),
                slots.as_ptr(),
                slots.len(),
            )
        })
    }
    pub fn retire_slot(&mut self, slot: u32) -> Result<(), String> {
        if slot >= crate::MAX_SCENE_SLOTS {
            return Err("Invalid retirement slot".into());
        }
        // SAFETY: same-thread live GL owner and bounded slot; C releases owned
        // allocations synchronously. No external pointer/handle is invalidated.
        self.result(unsafe { ot_retire_slot(self.owner.as_ptr(), slot) })
    }
    pub fn input(&mut self) -> Result<Vec<Touch>, String> {
        let mut events = [Touch::default(); 64];
        // SAFETY: exactly capacity writable events, not retained. C returns at most capacity.
        let count = unsafe { ot_input(self.owner.as_ptr(), events.as_mut_ptr(), events.len()) };
        self.result(count)?;
        let count = usize::try_from(count).map_err(|e| e.to_string())?;
        if count > events.len() {
            return Err("Invalid input event count".into());
        }
        Ok(events[..count].to_vec())
    }
    pub fn pixels(&mut self) -> Result<Vec<u8>, String> {
        let info = self.info();
        let mut pixels = vec![0; info.width as usize * info.height as usize * 4];
        // SAFETY: dimensions bounded at construction; buffer holds full RGBA readback.
        self.result(unsafe { ot_pixels(self.owner.as_ptr(), pixels.as_mut_ptr(), pixels.len()) })?;
        Ok(pixels)
    }
}
impl Drop for Display {
    fn drop(&mut self) {
        // SAFETY: sole owner, !Send/!Sync, no outstanding borrows. C destroys all
        // resources without invoking callbacks; the boxed emoji provider remains
        // live until after this method returns and the C owner is destroyed.
        unsafe { ot_close(self.owner.as_ptr()) };
    }
}
/// Independent same-thread evdev owner. Construct inside the input thread;
/// moving a Display or sharing a foreign owner across threads remains forbidden.
pub struct TouchInput {
    owner: NonNull<c_void>,
    _thread: PhantomData<Rc<()>>,
}
impl TouchInput {
    pub fn open(path: &str) -> Result<Self, String> {
        let path = CString::new(path).map_err(|e| e.to_string())?;
        let mut error = [0 as c_char; 512];
        // SAFETY: strings/output are borrowed synchronously. C returns either
        // NULL after complete cleanup or sole ownership of an evdev context.
        let pointer = unsafe { ot_touch_open(path.as_ptr(), error.as_mut_ptr(), error.len()) };
        let owner = NonNull::new(pointer).ok_or_else(|| {
            // SAFETY: C always terminates this bounded initialization error.
            unsafe { CStr::from_ptr(error.as_ptr()) }
                .to_string_lossy()
                .into_owned()
        })?;
        Ok(Self {
            owner,
            _thread: PhantomData,
        })
    }
    pub fn read(&mut self) -> Result<Vec<Touch>, String> {
        let mut events = [Touch::default(); 64];
        // SAFETY: live same-thread input owner and exactly capacity writable
        // events. C retains no slice, does no GL work and bounds the count.
        let count =
            unsafe { ot_touch_read(self.owner.as_ptr(), events.as_mut_ptr(), events.len()) };
        if count < 0 {
            // SAFETY: the live owner keeps its NUL-terminated error until Drop.
            return Err(
                unsafe { CStr::from_ptr(ot_touch_error(self.owner.as_ptr())) }
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        let count = usize::try_from(count).map_err(|e| e.to_string())?;
        if count > events.len() {
            return Err("Invalid input event count".into());
        }
        Ok(events[..count].to_vec())
    }
}
impl Drop for TouchInput {
    fn drop(&mut self) {
        // SAFETY: sole !Send/!Sync owner; no outstanding retained foreign borrows.
        unsafe { ot_touch_close(self.owner.as_ptr()) };
    }
}
#[cfg(test)]
mod tests {
    fn expected_coverage_bytes() -> u64 {
        if std::env::var("OTRIOS_TEXT_ALPHA_ATLAS").as_deref() == Ok("0")
            || std::env::var("OTRIOS_TEXT_ATLAS_SCALE").as_deref() == Ok("0")
        {
            4 * 1024 * 1024
        } else {
            2 * 1024 * 1024 // ALPHA atlas plus bounded RGBA8 scratch
        }
    }

    use super::*;
    fn mesa_display_owner() -> std::sync::MutexGuard<'static, ()> {
        // Mesa returns the same surfaceless EGLDisplay for these tests. Each
        // Display owns initialize/terminate, so its full lifetime must be isolated
        // from the other tests, including teardown. The production host has one
        // display owner; keep this synchronization confined to the test harness.
        static OWNER: std::sync::Mutex<()> = std::sync::Mutex::new(());
        OWNER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    #[test]
    fn partial_initialization_rejects_missing_device() {
        for _ in 0..32 {
            assert!(Display::open("/no/otrios-card", "/no/touch", [64, 64], false).is_err());
        }
        assert!(Display::headless([0, 64], false).is_err());
    }
    #[test]
    #[ignore = "Requires Mesa EGL; includes real font only in the test binary"]
    fn mesa_independent_resource_order_retirement_and_shared_coverage() {
        let _display_owner = mesa_display_owner();
        use otrios_core::dashboard::{
            components::{BG, background, canvas, text},
            font::Font,
            font_reference,
            retained_text::TextPresentation,
            scene::Scene,
        };
        let font = Font::from_zstd(
            include_bytes!("../../../web/shared/fonts/Roboto-Regular.otq.zst"),
            font_reference::RESOURCE_SHA256,
        )
        .unwrap();
        let atlas = font.atlas();
        let mut display = Display::headless([128, 64], false).unwrap();
        display
            .set_font(
                atlas.curve_width,
                atlas.curve_height,
                &atlas.curves,
                atlas.band_width,
                atlas.band_height,
                &atlas.bands,
            )
            .unwrap();
        let bounds = background(0, 128., 64., BG, 0.).frame;
        let mut glyph_frame = background(0, 100., 32., BG, 0.).frame;
        glyph_frame.x = 20.;
        glyph_frame.y = 10.;
        let make = |colors: &[[u8; 4]]| {
            let scene = Scene::new(canvas(
                0,
                bounds,
                colors
                    .iter()
                    .enumerate()
                    .map(|(i, c)| text(i as u32 + 1, glyph_frame, "M", 2, *c))
                    .collect(),
            ))
            .unwrap();
            TextPresentation::default().compose(&scene, &font)
        };
        let red = [255, 0, 0, 180];
        let blue = [0, 0, 255, 210];
        let a = make(&[red]);
        let b = make(&[blue]);
        let reference = make(&[red, blue]);
        let projection = [2. / 128., 0., 0., 0., -2. / 64., 0., -1., 1., 1.];
        for (slot, frame) in [(0, &reference), (3, &a), (4, &b)] {
            display
                .upload_scene(
                    slot,
                    &frame.mesh.vertices,
                    &frame.mesh.glyph_vertices,
                    &frame.mesh.draws,
                )
                .unwrap();
            display.text_styles(slot, &frame.styles).unwrap();
            display.text_paints(slot, &frame.paints).unwrap();
            display.text_views(slot, &frame.views).unwrap();
        }
        display.draw(projection, false).unwrap();
        let expected = display.pixels().unwrap();
        display.draw_slots(projection, &[3, 4]).unwrap();
        assert_eq!(expected, display.pixels().unwrap());
        display.draw_slots(projection, &[4, 3]).unwrap();
        assert_ne!(expected, display.pixels().unwrap());
        display.retire_slot(3).unwrap();
        display.draw_slots(projection, &[4]).unwrap();
        let retained = display.pixels().unwrap();
        display
            .upload_scene(0, &b.mesh.vertices, &b.mesh.glyph_vertices, &b.mesh.draws)
            .unwrap();
        display.text_styles(0, &b.styles).unwrap();
        display.text_paints(0, &b.paints).unwrap();
        display.text_views(0, &b.views).unwrap();
        display.draw(projection, false).unwrap();
        assert_eq!(retained, display.pixels().unwrap());
        assert!(
            display
                .draw_slots(projection, &[crate::MAX_SCENE_SLOTS])
                .is_err()
        );
        assert!(display.retire_slot(crate::MAX_SCENE_SLOTS).is_err());
    }
    #[test]
    #[ignore = "Requires Mesa EGL; includes real font only in the test binary"]
    fn mesa_real_roboto_coverage_survives_fp16_addresses_lines_and_rotation() {
        let _display_owner = mesa_display_owner();
        use otrios_core::dashboard::{
            display::Surface, font::Font, font_reference::RESOURCE_SHA256,
        };
        let bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../web/shared/fonts/Roboto-Regular.otq.zst"
        ));
        let font = Font::from_zstd(bytes, RESOURCE_SHA256).unwrap();
        let atlas = font.atlas();
        assert!(atlas.curve_height > 32 && atlas.band_height > 32);
        let factor = font.metrics().scale(6.);
        let baseline = 80. + font.metrics().baseline_from_top(6.);
        let mut vertices = Vec::new();
        let mut references = Vec::new();
        for (index, ch) in ['H', 'O', 'g', 'R', '7', 'y'].into_iter().enumerate() {
            let glyph = font.glyph(ch);
            let pen = 80. + index as f32 * 180.;
            let b = glyph.ink_bounds;
            let left = pen + b[0] * factor - 1.;
            let right = pen + b[2] * factor + 1.;
            let top = baseline - b[3] * factor - 1.;
            let bottom = baseline - b[1] * factor + 1.;
            for [x, y] in [[left, top], [right, top], [left, bottom], [right, bottom]] {
                vertices.extend([
                    x,
                    y,
                    (x - pen) / (factor * f32::from(font.metrics().units_per_em)),
                    (baseline - y) / (factor * f32::from(font.metrics().units_per_em)),
                    1.,
                    1.,
                    1.,
                    1.,
                ]);
                vertices.extend(glyph.band_transform);
                vertices.extend(glyph.band_data());
            }
            // A test-only independent winding reference. Conservative samples
            // exclude pixels near flattened edges; no reference rasterizer ships.
            let mut segments = Vec::new();
            for curve in &font.curves()
                [glyph.curve_start as usize..(glyph.curve_start + glyph.curve_count) as usize]
            {
                let at = |t: f32| {
                    let u = 1. - t;
                    let point = std::array::from_fn::<_, 2, _>(|axis| {
                        u * u * curve.points[0][axis]
                            + 2. * u * t * curve.points[1][axis]
                            + t * t * curve.points[2][axis]
                    });
                    [pen + point[0] * factor, baseline - point[1] * factor]
                };
                for step in 0..16 {
                    segments.push((at(step as f32 / 16.), at((step + 1) as f32 / 16.)));
                }
            }
            references.push((ch, [left, top, right, bottom], segments));
        }
        assert!(
            vertices.chunks_exact(16).any(|v| v[13] > 0.),
            "Exercise metadata beyond the first texture row"
        );
        for angle in [0, 90] {
            let surface = Surface::new(angle).unwrap();
            let [w, h] = surface.extent();
            let mut display = Display::headless([w, h], false).unwrap();
            display
                .set_font(
                    atlas.curve_width,
                    atlas.curve_height,
                    &atlas.curves,
                    atlas.band_width,
                    atlas.band_height,
                    &atlas.bands,
                )
                .unwrap();
            display
                .upload_scene(0, &[], &vertices, &[1, 0, (vertices.len() / 16) as u32])
                .unwrap();
            display.draw(surface.projection(), false).unwrap();
            let pixels = display.pixels().unwrap();
            let mut inside = 0usize;
            let mut inside_good = 0usize;
            let mut outside = 0usize;
            let mut outside_good = 0usize;
            for (ch, bounds, segments) in &references {
                let previous_inside = inside;
                let previous_good = inside_good;
                for y in ((bounds[1].floor() as i32)..=(bounds[3].ceil() as i32)).step_by(3) {
                    for x in ((bounds[0].floor() as i32)..=(bounds[2].ceil() as i32)).step_by(3) {
                        let p = [x as f32 + 0.5, y as f32 + 0.5];
                        let mut winding = 0i32;
                        let mut distance2 = f32::INFINITY;
                        for &(a, b) in segments {
                            let dx = b[0] - a[0];
                            let dy = b[1] - a[1];
                            let length2 = dx * dx + dy * dy;
                            let t = if length2 == 0. {
                                0.
                            } else {
                                ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / length2
                            }
                            .clamp(0., 1.);
                            distance2 = distance2.min(
                                (p[0] - a[0] - t * dx).powi(2) + (p[1] - a[1] - t * dy).powi(2),
                            );
                            let cross = dx * (p[1] - a[1]) - dy * (p[0] - a[0]);
                            if a[1] <= p[1] && b[1] > p[1] && cross > 0. {
                                winding += 1;
                            }
                            if a[1] > p[1] && b[1] <= p[1] && cross < 0. {
                                winding -= 1;
                            }
                        }
                        if distance2 < 2.25 {
                            continue;
                        }
                        let at = surface.project(p);
                        let px = at[0].floor() as usize;
                        let py = at[1].floor() as usize;
                        let red = pixels[((h as usize - 1 - py) * w as usize + px) * 4];
                        if winding != 0 {
                            inside += 1;
                            inside_good += usize::from(red > 220);
                        } else {
                            outside += 1;
                            outside_good += usize::from(red < 45);
                        }
                    }
                }
                let glyph_inside = inside - previous_inside;
                let glyph_good = inside_good - previous_good;
                assert!(
                    glyph_inside > 0 && glyph_good * 100 >= glyph_inside * 98,
                    "Glyph {ch} interior shredded at {angle}deg: {glyph_good}/{glyph_inside}"
                );
            }
            eprintln!(
                "Real Roboto {angle}deg: interior {inside_good}/{inside}; exterior {outside_good}/{outside}"
            );
            assert!(inside > 100 && outside > 100);
            assert!(
                inside_good * 100 >= inside * 98,
                "Real glyph interiors were shredded at {angle}deg"
            );
            assert!(
                outside_good * 100 >= outside * 98,
                "Real glyph holes/background were filled at {angle}deg"
            );
            let before = display.glyph_cache_stats();
            display.draw(surface.projection(), false).unwrap();
            assert_eq!(display.pixels().unwrap(), pixels);
            assert_eq!(display.glyph_cache_stats()[1], before[1]);
        }
    }

    #[test]
    #[ignore = "Requires Mesa EGL surfaceless platform; exercised by Linux CI"]
    fn mesa_retained_text_viewports_match_clipped_meshes_and_reuse_coverage() {
        // This compares placement/clipping within the selected prefiltered pipeline.
        // Exact-phase caching and direct analytic rendering have a different FP16
        // interpolation path on Utgard; the other tests exercise that diagnostic.
        if std::env::var("OTRIOS_TEXT_ATLAS_SCALE").as_deref() == Ok("0") {
            return;
        }
        let _display_owner = mesa_display_owner();
        use otrios_core::dashboard::{
            components::{WHITE, canvas, text},
            display::Surface,
            font::Font,
            font_reference::RESOURCE_SHA256,
            render_scene_with_font,
            retained_text::TextPresentation,
            scene::Scene,
        };
        let font = Font::from_zstd(
            include_bytes!("../../../web/shared/fonts/Roboto-Regular.otq.zst"),
            RESOURCE_SHA256,
        )
        .unwrap();
        let atlas = font.atlas();
        let mut presentation = TextPresentation::default();
        for angle in [0, 90] {
            let surface = Surface::new(angle).unwrap();
            let [w, h] = surface.extent();
            let mut d = Display::headless([w, h], false).unwrap();
            d.set_font(
                atlas.curve_width,
                atlas.curve_height,
                &atlas.curves,
                atlas.band_width,
                atlas.band_height,
                &atlas.bands,
            )
            .unwrap();
            for offset in [0., 0.25, 20.5, 110.] {
                let bounds =
                    otrios_core::dashboard::components::background(0, 1280., 800., WHITE, 0.).frame;
                let mut field = canvas(
                    1,
                    bounds,
                    vec![text(
                        2,
                        bounds,
                        "The quick brown fox jumps over the lazy dog.",
                        2,
                        WHITE,
                    )],
                );
                field.frame.x = 20.;
                field.frame.y = 20.;
                field.frame.width = 200.;
                field.frame.height = 26.;
                field.children[0].frame.x = -offset;
                field.children[0].frame.width = 1000.;
                field.children[0].frame.height = 26.;
                let mut root = canvas(0, bounds, vec![field]);
                root.frame.width = 1280.;
                root.frame.height = 800.;
                let scene = Scene::new(root).unwrap();
                let flat = render_scene_with_font(&scene, &font);
                d.upload_scene(0, &flat.vertices, &flat.glyph_vertices, &flat.draws)
                    .unwrap();
                d.draw(surface.projection(), false).unwrap();
                let expected = d.pixels().unwrap();
                let retained = presentation.compose(&scene, &font);
                d.upload_scene(
                    0,
                    &retained.mesh.vertices,
                    &retained.mesh.glyph_vertices,
                    &retained.mesh.draws,
                )
                .unwrap();
                d.text_views(0, &retained.views).unwrap();
                d.draw(surface.projection(), false).unwrap();
                let actual = d.pixels().unwrap();
                let max = expected
                    .iter()
                    .zip(&actual)
                    .map(|(a, b)| a.abs_diff(*b))
                    .max()
                    .unwrap();
                eprintln!("Retained clip {angle}deg offset {offset}: maximum byte error {max}");
                assert!(max <= 8, "Retained text changed clipping or placement");
                assert!(d.text_views(0, &[0.; 8]).is_ok());
                let mut invalid = retained.views.clone();
                invalid[1] = 100_000.;
                assert!(d.text_views(0, &invalid).is_err());
            }
        }
    }
    #[test]
    #[ignore = "Requires Mesa EGL surfaceless platform; exercised by Linux CI"]
    fn mesa_coverage_storage_switches_for_large_entries_and_recovers_small_text() {
        let scale = std::env::var("OTRIOS_TEXT_ATLAS_SCALE")
            .unwrap_or("2".into())
            .parse::<f32>()
            .unwrap();
        if scale == 0. {
            return;
        }
        let _display_owner = mesa_display_owner();
        use otrios_core::dashboard::{
            components::{WHITE, background, canvas, text},
            font::Font,
            font_reference::RESOURCE_SHA256,
            render_scene_with_font,
            scene::Scene,
        };
        let font = Font::from_zstd(
            include_bytes!("../../../web/shared/fonts/Roboto-Regular.otq.zst"),
            RESOURCE_SHA256,
        )
        .unwrap();
        let bounds = background(0, 256., 256., WHITE, 0.).frame;
        let base = render_scene_with_font(
            &Scene::new(canvas(0, bounds, vec![text(1, bounds, "H", 2, WHITE)])).unwrap(),
            &font,
        )
        .glyph_vertices;
        let atlas = font.atlas();
        let mut display = Display::headless([256, 256], false).unwrap();
        display
            .set_font(
                atlas.curve_width,
                atlas.curve_height,
                &atlas.curves,
                atlas.band_width,
                atlas.band_height,
                &atlas.bands,
            )
            .unwrap();
        let projection = [2. / 256., 0., 0., 0., -2. / 256., 0., -1., 1., 1.];
        let mut initial = None;
        for (index, factor) in [1., 16. / scale, 1., 32. / scale, 1.]
            .into_iter()
            .enumerate()
        {
            let mut glyph = base.clone();
            for vertex in glyph.chunks_exact_mut(16) {
                vertex[0] *= factor;
                vertex[1] *= factor;
            }
            display.upload_scene(0, &[], &glyph, &[1, 0, 4]).unwrap();
            display
                .text_styles(0, &[font.metrics().cache_em(2.) * factor])
                .unwrap();
            display
                .text_views(0, &[0., 4., 0., 0., 0., 0., 256., 256.])
                .unwrap();
            display.draw(projection, false).unwrap();
            let pixels = display.pixels().unwrap();
            assert_eq!(
                display.glyph_cache_stats()[2],
                if index % 2 == 1 {
                    4 * 1024 * 1024
                } else {
                    expected_coverage_bytes()
                }
            );
            if index == 0 {
                initial = Some(pixels);
            } else if index % 2 == 0 {
                assert_eq!(
                    pixels.as_slice(),
                    initial.as_ref().unwrap().as_slice(),
                    "Storage changes retain small glyph pixels"
                );
            }
        }
    }
    #[test]
    #[ignore = "Requires Mesa EGL surfaceless platform; exercised by Linux CI"]
    fn mesa_partial_text_cache_preserves_fallback_order_and_viewport_clips() {
        if std::env::var("OTRIOS_TEXT_ATLAS_SCALE").as_deref() == Ok("0") {
            return;
        }
        let _display_owner = mesa_display_owner();
        use otrios_core::dashboard::{
            components::{WHITE, background, canvas, text},
            font::Font,
            font_reference::RESOURCE_SHA256,
            render_scene_with_font,
            scene::Scene,
        };
        let font = Font::from_zstd(
            include_bytes!("../../../web/shared/fonts/Roboto-Regular.otq.zst"),
            RESOURCE_SHA256,
        )
        .unwrap();
        let atlas = font.atlas();
        let bounds = background(0, 256., 256., WHITE, 0.).frame;
        let mut text_bounds = bounds;
        text_bounds.x = 8.;
        text_bounds.y = 8.;
        text_bounds.width = 200.;
        text_bounds.height = 50.;
        let scene =
            Scene::new(canvas(0, bounds, vec![text(1, text_bounds, "H", 2, WHITE)])).unwrap();
        let base = render_scene_with_font(&scene, &font).glyph_vertices;
        assert_eq!(base.len(), 64);
        let mut parts = [base.clone(), base.clone(), base.clone()];
        // The middle quad exceeds the atlas while its ink intersects the second
        // clip. The two small quads can reuse coverage around that raw draw.
        for q in parts[1].chunks_exact_mut(16) {
            q[0] = 28. + (q[0] - base[0]) * 100.;
            q[1] = -100. + (q[1] - base[1]) * 100.;
            q[4..8].copy_from_slice(&[1., 0.2, 0.1, 0.7]);
        }
        for q in parts[2].chunks_exact_mut(16) {
            q[1] += 128.;
            q[4..8].copy_from_slice(&[0.1, 0.4, 1., 0.6]);
        }
        let clips = [
            [0., 0., 128., 128.],
            [128., 0., 256., 128.],
            [0., 128., 128., 256.],
        ];
        let projection = [2. / 256., 0., 0., 0., -2. / 256., 0., -1., 1., 1.];
        let mut display = Display::headless([256, 256], false).unwrap();
        display
            .set_font(
                atlas.curve_width,
                atlas.curve_height,
                &atlas.curves,
                atlas.band_width,
                atlas.band_height,
                &atlas.bands,
            )
            .unwrap();
        let mut expected = Vec::new();
        for (i, part) in parts.iter().enumerate() {
            display.upload_scene(0, &[], part, &[1, 0, 4]).unwrap();
            display
                .text_styles(
                    0,
                    &[font.metrics().cache_em(2.) * if i == 1 { 100. } else { 1. }],
                )
                .unwrap();
            let [l, t, r, b] = clips[i];
            display
                .text_views(0, &[0., 4., 0., 0., l, t, r, b])
                .unwrap();
            display.draw(projection, false).unwrap();
            let image = display.pixels().unwrap();
            if i == 0 {
                expected = image;
            } else {
                for y in t as usize..b as usize {
                    for x in l as usize..r as usize {
                        let offset = ((255 - y) * 256 + x) * 4;
                        expected[offset..offset + 4].copy_from_slice(&image[offset..offset + 4]);
                    }
                }
            }
        }
        let background = [16, 28, 41];
        for [l, t, r, b] in clips {
            assert!(
                (t as usize..b as usize)
                    .flat_map(|y| (l as usize..r as usize).map(move |x| ((255 - y) * 256 + x) * 4))
                    .any(|p| expected[p..p + 3] != background),
                "each cached/raw reference region must contain ink"
            );
        }
        let glyphs: Vec<_> = parts.into_iter().flatten().collect();
        display
            .upload_scene(0, &[], &glyphs, &[1, 0, 4, 1, 4, 4, 1, 8, 4])
            .unwrap();
        let views: Vec<_> = clips
            .into_iter()
            .enumerate()
            .flat_map(|(i, [l, t, r, b])| [i as f32 * 4., 4., 0., 0., l, t, r, b])
            .collect();
        display
            .text_styles(
                0,
                &[
                    font.metrics().cache_em(2.),
                    font.metrics().cache_em(2.) * 100.,
                    font.metrics().cache_em(2.),
                ],
            )
            .unwrap();
        display.text_views(0, &views).unwrap();
        display.draw(projection, false).unwrap();
        assert_eq!(
            display.pixels().unwrap(),
            expected,
            "mixed cache/raw draws preserve program state and clips"
        );
        assert!(display.text_styles(0, &[1.]).is_err());
        assert!(display.text_styles(0, &[f32::NAN; 3]).is_err());
        assert!(display.text_styles(0, &[-1.; 3]).is_err());
        display.draw(projection, false).unwrap();
        assert_eq!(
            display.pixels().unwrap(),
            expected,
            "rejected style metadata does not change the frame"
        );
        assert!(display.glyph_cache_stats()[1] > 0);
        assert_eq!(display.glyph_cache_stats()[2], expected_coverage_bytes());
    }
    #[test]
    #[ignore = "Requires Mesa EGL surfaceless platform; focused emoji pixel acceptance"]
    fn mesa_monochrome_emoji_uses_authored_tint_alpha_and_lazy_tile_reuse() {
        let _display_owner = mesa_display_owner();
        let mut d = Display::headless([64, 64], false).unwrap();
        d.set_font(1, 1, &[0.; 4], 1, 1, &[0; 4]).unwrap();
        let calls = Rc::new(std::cell::Cell::new(0));
        let observed = calls.clone();
        d.set_emoji_rasterizer(move |id| {
            observed.set(observed.get() + 1);
            assert!((1..=2).contains(&id));
            let mut alpha = vec![0; 64 * 64];
            for y in 8..56 {
                for x in 8..56 {
                    alpha[y * 64 + x] = if x < 32 { 255 } else { 128 };
                }
            }
            Ok(alpha)
        });
        let quad = |id: f32, alpha: f32| {
            let mut vertices = Vec::new();
            for [x, y, u, v] in [
                [-1., 1., 0., 0.],
                [1., 1., 1., 0.],
                [-1., -1., 0., 1.],
                [1., -1., 1., 1.],
            ] {
                // Monochrome emoji use the same authored green as ordinary text.
                vertices.extend([
                    x, y, u, v, 0., 1., 0., alpha, 0., 0., 0., 0., id, 0., -1., 0.,
                ]);
            }
            vertices
        };
        let projection = [1., 0., 0., 0., 1., 0., 0., 0., 1.];
        let linear = d.linear_scene_enabled();
        let blend = |color: u8, background: u8, alpha: f32| {
            let decode = |v: u8| {
                let x = f32::from(v) / 255.;
                if x <= 0.04045 {
                    x / 12.92
                } else {
                    ((x + 0.055) / 1.055).powf(2.4)
                }
            };
            if linear {
                let x = decode(color) * alpha + decode(background) * (1. - alpha);
                let encoded = if x <= 0.0031308 {
                    12.92 * x
                } else {
                    1.055 * x.powf(1. / 2.4) - 0.055
                };
                (encoded * 255.).round() as u8
            } else {
                (f32::from(color) * alpha + f32::from(background) * (1. - alpha)).round() as u8
            }
        };
        let expected = |alpha: f32| {
            [
                blend(0, 16, alpha),
                blend(255, 28, alpha),
                blend(0, 41, alpha),
            ]
        };
        let full = expected(128. / 255.);
        let half = expected(64. / 255.);
        d.upload_scene(0, &[], &quad(1., 1.), &[1, 0, 4]).unwrap();
        for _ in 0..2 {
            d.draw(projection, false).unwrap();
            let pixels = d.pixels().unwrap();
            let pixel = |x, y| &pixels[(y * 64 + x) * 4..(y * 64 + x) * 4 + 3];
            assert!(
                pixel(20, 32)
                    .iter()
                    .zip([0_u8, 255, 0])
                    .all(|(a, b)| a.abs_diff(b) <= 2)
            );
            assert!(
                pixel(44, 32)
                    .iter()
                    .zip(full)
                    .all(|(a, b)| a.abs_diff(b) <= 2)
            );
            assert!(
                pixel(1, 1)
                    .iter()
                    .zip([16_u8, 28, 41])
                    .all(|(a, b)| a.abs_diff(b) <= 2)
            );
        }
        assert_eq!(calls.get(), 1, "repeat visible draws reuse the GPU tile");
        d.upload_scene(0, &[], &quad(1., 0.5), &[1, 0, 4]).unwrap();
        d.draw(projection, false).unwrap();
        let pixels = d.pixels().unwrap();
        let offset = (32 * 64 + 44) * 4;
        assert!(
            pixels[offset..offset + 3]
                .iter()
                .zip(half)
                .all(|(a, b)| a.abs_diff(b) <= 2)
        );
        assert_eq!(calls.get(), 1, "opacity changes do not decode another tile");
        d.upload_scene(0, &[], &quad(2., 1.), &[1, 0, 4]).unwrap();
        d.draw(projection, false).unwrap();
        assert_eq!(calls.get(), 2, "a new visible emoji decodes exactly once");
    }
    #[test]
    #[ignore = "Requires Mesa EGL surfaceless platform; exercised by Linux CI"]
    fn mesa_slug_quadratic_holes_cache_and_selected_color_pipeline() {
        let _display_owner = mesa_display_owner();
        let mut d = Display::headless([128, 128], false).unwrap();
        // Two oppositely wound quadratic contours. A hole must survive analytic
        // coverage and cached composition; this is not a bitmap/SDF fixture.
        let curves = [
            0.5, 0.1, 0.9, 0.1, 0.9, 0.5, 0., 0., 0.9, 0.5, 0.9, 0.9, 0.5, 0.9, 0., 0., 0.5, 0.9,
            0.1, 0.9, 0.1, 0.5, 0., 0., 0.1, 0.5, 0.1, 0.1, 0.5, 0.1, 0., 0., 0.5, 0.3, 0.3, 0.3,
            0.3, 0.5, 0., 0., 0.3, 0.5, 0.3, 0.7, 0.5, 0.7, 0., 0., 0.5, 0.7, 0.7, 0.7, 0.7, 0.5,
            0., 0., 0.7, 0.5, 0.7, 0.3, 0.5, 0.3, 0., 0.,
        ];
        let mut bands = vec![0; 128];
        let mut band = |index: usize, a: u16, b: u16| {
            bands[index * 4..index * 4 + 2].copy_from_slice(&a.to_le_bytes());
            bands[index * 4 + 2..index * 4 + 4].copy_from_slice(&b.to_le_bytes());
        };
        for i in 0..8 {
            band(i, 8 | (16 << 8), 0);
            band(8 + i, 8 | (24 << 8), 0);
            band(16 + i, [0, 1, 6, 7, 2, 3, 4, 5][i] * 2, 0);
            band(24 + i, [1, 2, 5, 6, 0, 3, 4, 7][i] * 2, 0);
        }
        d.set_font(16, 1, &curves, 32, 1, &bands).unwrap();
        let mut glyphs = Vec::new();
        for (position, em) in [
            ([-1., -1.], [0., 0.]),
            ([1., -1.], [1., 0.]),
            ([-1., 1.], [0., 1.]),
            ([1., 1.], [1., 1.]),
        ] {
            glyphs.extend([
                position[0],
                position[1],
                em[0],
                em[1],
                1.,
                1.,
                1.,
                1.,
                8.,
                8.,
                0.,
                0.,
                0.,
                0.,
                7.,
                7.,
            ]);
        }
        let projection = [1., 0., 0., 0., 1., 0., 0., 0., 1.];
        d.upload_scene(0, &[], &glyphs, &[1, 0, 4]).unwrap();
        d.draw(projection, false).unwrap();
        let first = d.pixels().unwrap();
        let stats = d.glyph_cache_stats();
        // This 128-pixel synthetic glyph exceeds the conservative alpha
        // entry limit at both sampled scales; keep its original RGBA raster.
        assert_eq!(stats[1..], [1, 4 * 1024 * 1024]);
        assert!(first[(64 * 128 + 64) * 4] < 25); // central hole
        assert!(first[(24 * 128 + 64) * 4] > 240); // opaque ring
        let fractional = first
            .chunks_exact(4)
            .filter(|p| p[0] > 25 && p[0] < 250)
            .count();
        assert!(
            fractional > 100,
            "Analytic edges must have fractional coverage"
        );
        d.draw(projection, false).unwrap();
        assert_eq!(d.pixels().unwrap(), first);
        assert_eq!(d.glyph_cache_stats()[1], 1); // no rerasterization on a cache hit
        assert!(d.glyph_cache_stats()[0] > stats[0]);
        // Fractional placement samples existing prefiltered coverage; font replacement invalidates it.
        for v in glyphs.chunks_exact_mut(16) {
            v[0] += 0.25 / 64.;
        }
        d.upload_scene(0, &[], &glyphs, &[1, 0, 4]).unwrap();
        d.draw(projection, false).unwrap();
        assert_eq!(
            d.glyph_cache_stats()[1],
            if std::env::var("OTRIOS_TEXT_ATLAS_SCALE").as_deref() == Ok("0") {
                2
            } else {
                1
            }
        );
        assert_ne!(d.pixels().unwrap(), first);
        d.set_font(16, 1, &curves, 32, 1, &bands).unwrap();
        d.draw(projection, false).unwrap();
        assert_eq!(
            d.glyph_cache_stats()[1],
            if std::env::var("OTRIOS_TEXT_ATLAS_SCALE").as_deref() == Ok("0") {
                3
            } else {
                2
            }
        );
        // Recoloring reuses coverage. Premultiplied RGB/alpha must each receive
        // coverage once, including fractional edge pixels and non-unit tint alpha.
        let opaque = d.pixels().unwrap();
        for vertex in glyphs.chunks_exact_mut(16) {
            vertex[7] = 0.5;
        }
        d.upload_scene(0, &[], &glyphs, &[1, 0, 4]).unwrap();
        d.draw(projection, false).unwrap();
        let tinted = d.pixels().unwrap();
        assert_eq!(
            d.glyph_cache_stats()[1],
            if std::env::var("OTRIOS_TEXT_ATLAS_SCALE").as_deref() == Ok("0") {
                3
            } else {
                2
            }
        );
        if !d.linear_scene_enabled() {
            for (full, half) in opaque.chunks_exact(4).zip(tinted.chunks_exact(4)) {
                for channel in 0..3 {
                    let expected =
                        (u16::from(full[channel]) + [16_u16, 28, 41][channel]).div_ceil(2) as u8;
                    assert!(
                        half[channel].abs_diff(expected) <= 2,
                        "Premultiplied coverage was applied more than once"
                    );
                }
            }
        }
        // The default uses conventional sRGB alpha. The explicit diagnostic
        // mode must instead encode linear-light50% near188.
        let mut base = Vec::new();
        for [x, y] in [
            [-1., -1.],
            [1., -1.],
            [-1., 1.],
            [-1., 1.],
            [1., -1.],
            [1., 1.],
        ] {
            base.extend([x, y, 0., 0., 0., 1.]);
        }
        d.upload(0, &base).unwrap();
        for v in base.chunks_exact_mut(6) {
            v[2] = 1.;
            v[3] = 1.;
            v[4] = 1.;
            v[5] = 0.5;
        }
        d.upload(1, &base).unwrap();
        d.draw(projection, true).unwrap();
        let pixels = d.pixels().unwrap();
        let range = if d.linear_scene_enabled() {
            180..=196
        } else {
            120..=136
        };
        assert!(
            pixels
                .chunks_exact(4)
                .all(|v| range.contains(&v[0]) && range.contains(&v[1]) && range.contains(&v[2]))
        );
    }
    #[test]
    #[ignore = "Requires Mesa EGL surfaceless platform; exercised by Linux CI"]
    fn mesa_color_transfer_matches_selected_pipeline_all_256_bytes() {
        let _display_owner = mesa_display_owner();
        let mut display = Display::headless([256, 8], false).unwrap();
        let corners = [
            [-1., -1.],
            [1., -1.],
            [-1., 1.],
            [-1., 1.],
            [1., -1.],
            [1., 1.],
        ];
        let mut background = Vec::new();
        for [x, y] in corners {
            background.extend([x, y, 0., 0., 0., 1.]);
        }
        display.upload(0, &background).unwrap();
        let mut ramp = Vec::new();
        for byte in 0..256 {
            for [x, y] in corners {
                let position = (byte as f32 + (x + 1.) * 0.5) * 2. / 256. - 1.;
                ramp.extend([position, y, 1., 1., 1., byte as f32 / 255.]);
            }
        }
        display.upload(1, &ramp).unwrap();
        display
            .draw([1., 0., 0., 0., 1., 0., 0., 0., 1.], true)
            .unwrap();
        let pixels = display.pixels().unwrap();
        for byte in 0..256 {
            let linear = byte as f32 / 255.;
            let encoded = if !display.linear_scene_enabled() {
                linear
            } else if linear <= 0.0031308 {
                linear * 12.92
            } else {
                1.055 * linear.powf(1. / 2.4) - 0.055
            };
            let expected = (encoded * 255.).round() as u8;
            for actual in &pixels[(4 * 256 + byte) * 4..(4 * 256 + byte) * 4 + 3] {
                assert!(
                    actual.abs_diff(expected) <= 1,
                    "linear byte {byte}: expected {expected}, got {actual}"
                );
            }
        }
    }
    #[test]
    #[ignore = "Requires Mesa EGL surfaceless platform; exercised by Linux CI"]
    fn mesa_retained_geometry_and_alpha_pixels() {
        let _display_owner = mesa_display_owner();
        for rgb565 in [false, true] {
            let mut d = Display::headless([64, 64], rgb565).unwrap();
            let mut vertices = Vec::new();
            for [x, y] in [
                [-1., -1.],
                [1., -1.],
                [-1., 1.],
                [-1., 1.],
                [1., -1.],
                [1., 1.],
            ] {
                vertices.extend([x, y, 1., 0., 0., 1.]);
            }
            d.upload(0, &vertices).unwrap();
            d.draw([1., 0., 0., 0., 1., 0., 0., 0., 1.], false).unwrap();
            let p = d.pixels().unwrap();
            assert!(
                p.chunks_exact(4)
                    .all(|v| v[0] > 245 && v[1] < 5 && v[2] < 5)
            );
            for v in vertices.chunks_exact_mut(6) {
                v[2] = 0.;
                v[4] = 1.;
                v[5] = 0.5;
            }
            d.upload(1, &vertices).unwrap();
            d.draw([1., 0., 0., 0., 1., 0., 0., 0., 1.], true).unwrap();
            let p = d.pixels().unwrap();
            let range = if d.linear_scene_enabled() {
                175..=200
            } else {
                115..=140
            };
            assert!(
                p.chunks_exact(4)
                    .all(|v| range.contains(&v[0]) && v[1] < 5 && range.contains(&v[2]))
            );
            d.present().unwrap();
        }
    }
}
