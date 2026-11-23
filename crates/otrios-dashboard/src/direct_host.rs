// SPDX-License-Identifier: Apache-2.0
use crate::native_input::{self, Sample, Target};
use crate::native_worker::bench_telemetry::{PanRecorder, process_us};
use crate::native_worker::{DisplayInfo, Frame, Input, options, state_worker};
use otrios_core::dashboard::{
    display::Surface,
    motion::{Presenter, render_hud_with_font},
};
use otrios_linux_display::{Display, TouchInput};
#[path = "document_gpu.rs"]
mod document_gpu;
#[path = "ui_gpu.rs"]
mod ui_gpu;
use std::{
    fs,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
// CPU payload submitted through this host; excludes opaque document_gpu uploads,
// glyph-cache texture traffic and driver-internal copies.
fn vertex_bytes(vertices: &[f32], glyphs: &[f32]) -> usize {
    std::mem::size_of_val(vertices) + std::mem::size_of_val(glyphs)
}
fn percentile(v: &[u64], q: f64) -> u64 {
    v.get(((v.len().saturating_sub(1)) as f64 * q).round() as usize)
        .copied()
        .unwrap_or(0)
}
pub(super) fn run() -> Result<(), String> {
    let mut o = options()?;
    let font = crate::font_resource::load()?;
    o.font = Some(font.clone());
    let seconds = o.seconds;
    let frames = o.frames;
    let exit_file = o.exit_file.clone();
    let report = o.report.take();
    let mut capture = o.capture.take();
    let capture_after = o.capture_after;
    let load = o.load;
    let stall = o.stall_ms;
    let surface = Surface::with_size(
        o.rotation,
        if o.portrait { [800, 1280] } else { [1280, 800] },
    )?;
    let calibration = o
        .touch_matrix
        .ok_or("Direct input requires the accepted touch calibration")?;
    let rgb565 = match std::env::var("OTRIOS_SCANOUT_FORMAT")
        .as_deref()
        .unwrap_or("xrgb8888")
    {
        "rgb565" => true,
        "xrgb8888" => false,
        _ => return Err("Choose rgb565 or xrgb8888 scanout".into()),
    };
    let touch = std::env::var("OTRIOS_TOUCH_DEVICE")
        .unwrap_or_else(|_| "/dev/input/by-path/platform-2005a000.i2c-event".into());
    let card = std::env::var("OTRIOS_DRM_DEVICE").unwrap_or_else(|_| "/dev/dri/card0".into());
    let mut display = Display::open_graphics(&card, surface.extent(), rgb565)?;
    let atlas = font.atlas();
    display.set_font(
        atlas.curve_width,
        atlas.curve_height,
        &atlas.curves,
        atlas.band_width,
        atlas.band_height,
        &atlas.bands,
    )?;
    let emoji_font = font.clone();
    display.set_emoji_rasterizer(move |id| emoji_font.emoji_raster(id));
    let initial = display.info();
    println!(
        "Direct DRM/GBM/EGL/GLES2 {}x{} format={} bits={}/{}/{}/{}",
        initial.width,
        initial.height,
        if rgb565 { "RGB565" } else { "XRGB8888" },
        initial.red,
        initial.green,
        initial.blue,
        initial.alpha
    );
    let mut pan = PanRecorder::from_env("renderer")?;
    let mut input_pan = PanRecorder::from_env("input")?;
    let (input_tx, input_rx) = mpsc::sync_channel(128);
    let (frame_tx, frame_rx) = mpsc::sync_channel(1);
    let worker = thread::spawn(move || state_worker(o, input_rx, frame_tx));
    let input_target = Arc::new(Mutex::new(None));
    let input_stop = Arc::new(AtomicBool::new(false));
    let target = input_target.clone();
    let stop = input_stop.clone();
    let dispatch = input_tx.clone();
    let input_worker = thread::spawn(move || {
        let mut input = TouchInput::open(&touch)?;
        native_input::run(
            || {
                input_pan.finish_if_requested();
                input.read().map(|events| {
                    events
                        .into_iter()
                        .map(|e| {
                            let received = Instant::now();
                            let sampled = received
                                .checked_sub(Duration::from_micros(e.age_us))
                                .unwrap_or(received);
                            input_pan.record(|| {
                                serde_json::json!({"event":"receive",
                                "sampled_us":process_us(sampled),"received_us":process_us(received),
                                "device_age_us":e.age_us,"phase":e.phase})
                            });
                            Sample {
                                id: e.id,
                                phase: e.phase,
                                position: [e.x, e.y],
                                sampled,
                            }
                        })
                        .collect()
                })
            },
            target,
            stop,
            dispatch,
            surface,
            calibration,
        )
    });
    let send = |e| {
        input_tx
            .try_send(e)
            .map_err(|e| format!("State input queue unavailable: {e}"))
    };
    let (hud_tx, hud_requests) = mpsc::sync_channel::<(u32, u64, String, Option<[f32; 2]>)>(1);
    let (hud_results, hud_rx) = mpsc::sync_channel(1);
    let hud_font = font.clone();
    let hud_worker = thread::spawn(move || {
        while let Ok((epoch, bucket, label, extent)) = hud_requests.recv() {
            let mesh = if let Some(extent) = extent {
                match otrios_core::canvas::text_scroll::hud(&label, extent, &hud_font) {
                    Ok(mesh) => mesh,
                    Err(_) => continue,
                }
            } else {
                render_hud_with_font(&label, &hud_font)
            };
            let _ = hud_results.try_send((epoch, bucket, extent, mesh));
        }
    });
    let started = Instant::now();
    let mut model: Option<Frame> = None;
    let mut presenter = Presenter::default();
    let mut reflow = otrios_core::canvas::reflow::Presenter::default();
    let mut reflow_serial = None;
    let mut retained = None;
    let mut retained_overlay = None;
    let mut world_epoch = None;
    let mut world_resources = std::collections::BTreeMap::<u64, u32>::new();
    let mut effect_revision = None;
    let mut hud = u64::MAX;
    let mut scroll_meter = otrios_core::canvas::text_scroll::FrameMeter::default();
    let mut scroll_active = false;
    let mut document_gpu = document_gpu::Cache::default();
    let mut ui_gpu = ui_gpu::Cache::default();
    let mut drawn = 0;
    let mut acked = 0;
    let mut capacity_released = 0;
    let mut reload_check: Option<mpsc::Receiver<bool>> = None;
    let mut reload_retry = Instant::now();
    let mut dirty = true;
    let mut compose = Vec::new();
    let mut present = Vec::new();
    let mut flips = Vec::new();
    let result = (|| -> Result<(), String> {
        loop {
            pan.finish_if_requested();
            let mut vertex_upload_bytes = 0_usize;
            let mut upload_calls = 0_usize;
            if input_worker.is_finished() {
                return Err("Touch input worker stopped unexpectedly".into());
            }
            if worker.is_finished() {
                return Err("State worker stopped unexpectedly".into());
            }
            if seconds.is_some_and(|s| started.elapsed() >= Duration::from_secs(s)) {
                break;
            }
            if exit_file
                .as_ref()
                .is_some_and(|p| std::path::Path::new(p).exists())
            {
                if reload_check.is_none() && Instant::now() >= reload_retry {
                    let (reply, check) = mpsc::sync_channel(1);
                    send(Input::PrepareReload(reply))?;
                    reload_check = Some(check);
                }
                if let Some(check) = &reload_check {
                    match check.try_recv() {
                        Ok(true) => break,
                        Ok(false) => {
                            reload_check = None;
                            reload_retry = Instant::now() + Duration::from_millis(100);
                        }
                        Err(mpsc::TryRecvError::Empty) => {}
                        Err(mpsc::TryRecvError::Disconnected) => {
                            return Err("Reload admission worker disconnected".into());
                        }
                    }
                }
            }
            let mut revoked = model.as_mut().is_some_and(Frame::redact_if_revoked);
            while let Ok(mut next) = frame_rx.try_recv() {
                pan.record(|| {
                    serde_json::json!({"event":"renderer_receive","serial":next.serial,
                    "epoch":next.epoch,"received_us":process_us(Instant::now()),
                    "input":next.local_input.map(|i| i.json()),"local_update":next.local_update})
                });
                revoked |= next.redact_if_revoked();
                revoked |= model.as_mut().is_some_and(Frame::redact_if_revoked);
                if model
                    .as_ref()
                    .is_some_and(|old| old.paint.viewport != next.paint.viewport)
                {
                    hud = u64::MAX;
                }
                if model.as_ref().is_some_and(|old| {
                    old.epoch != next.epoch
                        || old.ui_ref != next.ui_ref
                        || old.state_ref != next.state_ref
                }) {
                    display.retire_slot(1)?;
                    retained_overlay = None;
                    effect_revision = None;
                    display.upload_scene(2, &[], &[], &[])?;
                    if pan.enabled() {
                        upload_calls += 1;
                    }
                    presenter = Presenter::default();
                    scroll_meter = Default::default();
                    scroll_active = false;
                    hud = u64::MAX;
                    document_gpu.clear(&mut display)?;
                    ui_gpu.clear(&mut display)?;
                }
                model = Some(next);
                dirty = true;
            }
            revoked |= model.as_mut().is_some_and(Frame::redact_if_revoked);
            if revoked {
                for slot in 0..=2 {
                    display.retire_slot(slot)?;
                }
                document_gpu.clear(&mut display)?;
                ui_gpu.clear(&mut display)?;
                retained = None;
                retained_overlay = None;
                effect_revision = None;
                reflow = Default::default();
                reflow_serial = None;
                presenter = Presenter::default();
                scroll_meter = Default::default();
                scroll_active = false;
                hud = u64::MAX;
                dirty = true;
            }
            if let Some(f) = &model {
                let animated = f.motion_kind.is_some();
                let now = started.elapsed().as_secs_f64() * 1000.;
                if let Some(frame) = &f.paint.reflow
                    && reflow_serial != Some(f.serial)
                {
                    reflow.update(frame.clone(), &font, now)?;
                    reflow_serial = Some(f.serial);
                }
                let flowing = f.paint.reflow.is_some() && reflow.active(now);
                while let Ok((epoch, _bucket, extent, mesh)) = hud_rx.try_recv() {
                    if epoch == f.epoch && extent.is_none_or(|extent| extent == f.paint.viewport) {
                        display.upload_scene(
                            2,
                            &mesh.vertices,
                            &mesh.glyph_vertices,
                            &mesh.draws,
                        )?;
                        if pan.enabled() {
                            vertex_upload_bytes +=
                                vertex_bytes(&mesh.vertices, &mesh.glyph_vertices);
                            upload_calls += 1;
                        }
                        dirty = true;
                    }
                }
                if dirty || animated || flowing {
                    let before = Instant::now();
                    let draw_started = pan.start();
                    let chunked = f.paint.chunked();
                    let mut base_changed = pan.enabled()
                        && retained
                            .as_ref()
                            .is_none_or(|old| !Arc::ptr_eq(old, &f.paint.base.mesh));
                    let mut overlay_changed = pan.enabled()
                        && f.paint.overlay.as_ref().is_some_and(|overlay| {
                            retained_overlay
                                .as_ref()
                                .is_none_or(|old| !Arc::ptr_eq(old, &overlay.mesh))
                        });
                    let chunk_slots = if chunked {
                        document_gpu.clear(&mut display)?;
                        let update = ui_gpu.update(&mut display, &f.paint)?;
                        if pan.enabled() {
                            vertex_upload_bytes += update.bytes;
                            upload_calls += update.uploads.iter().sum::<usize>();
                            base_changed = update.uploads[0] > 0;
                            overlay_changed = update.uploads[1] > 0;
                        }
                        retained = None;
                        retained_overlay = None;
                        Some(update.slots)
                    } else {
                        ui_gpu.clear(&mut display)?;
                        None
                    };
                    if f.paint.reflow.is_some() {
                        let mesh = reflow.mesh(now);
                        display.upload_scene(
                            0,
                            &mesh.vertices,
                            &mesh.glyph_vertices,
                            &mesh.draws,
                        )?;
                        if pan.enabled() {
                            vertex_upload_bytes +=
                                vertex_bytes(&mesh.vertices, &mesh.glyph_vertices);
                            upload_calls += 1;
                        }
                        retained = None;
                    } else if !chunked
                        && retained
                            .as_ref()
                            .is_none_or(|old| !Arc::ptr_eq(old, &f.paint.base.mesh))
                    {
                        display.upload_scene(
                            0,
                            &f.paint.base.mesh.vertices,
                            &f.paint.base.mesh.glyph_vertices,
                            &f.paint.base.mesh.draws,
                        )?;
                        if pan.enabled() {
                            vertex_upload_bytes += vertex_bytes(
                                &f.paint.base.mesh.vertices,
                                &f.paint.base.mesh.glyph_vertices,
                            );
                            upload_calls += 1;
                        }
                        display.text_styles(0, &f.paint.base.styles)?;
                        retained = Some(f.paint.base.mesh.clone());
                    }
                    if !chunked && f.paint.reflow.is_none() {
                        display.text_paints(0, &f.paint.base.paints)?;
                        display.text_views(0, &f.paint.base.views)?;
                    }
                    if animated {
                        let now = started.elapsed().as_secs_f64() * 1000.;
                        let mesh = presenter.geometry_in(
                            f.motion_kind.unwrap_or(false),
                            f.intent,
                            now,
                            f.paint.motion.unwrap_or([80., 280., 1120., 400.]),
                        );
                        display.upload(1, &mesh.vertices)?;
                        if pan.enabled() {
                            vertex_upload_bytes += vertex_bytes(&mesh.vertices, &[]);
                            upload_calls += 1;
                        }
                        let bucket = (now / 1000.) as u64;
                        if hud != bucket
                            && hud_tx
                                .try_send((
                                    f.epoch,
                                    bucket,
                                    presenter.hud_label(f.updates),
                                    Some(f.paint.viewport),
                                ))
                                .is_ok()
                        {
                            hud = bucket;
                        }
                    }
                    let scrolling = if f.resources.chat.is_some() {
                        None
                    } else {
                        f.resources
                            .text_scroll
                            .as_ref()
                            .map(|s| s.active)
                            .or_else(|| f.resources.text_document.as_ref().map(|s| s.active))
                    };
                    let (document_slots, uploading) =
                        document_gpu.update(&mut display, f.paint.document.as_ref())?;
                    if !chunked && let Some(overlay) = &f.paint.overlay {
                        if retained_overlay
                            .as_ref()
                            .is_none_or(|old| !Arc::ptr_eq(old, &overlay.mesh))
                        {
                            display.upload_scene(
                                1,
                                &overlay.mesh.vertices,
                                &overlay.mesh.glyph_vertices,
                                &overlay.mesh.draws,
                            )?;
                            if pan.enabled() {
                                vertex_upload_bytes += vertex_bytes(
                                    &overlay.mesh.vertices,
                                    &overlay.mesh.glyph_vertices,
                                );
                                upload_calls += 1;
                            }
                            display.text_styles(1, &overlay.styles)?;
                            retained_overlay = Some(overlay.mesh.clone());
                        }
                        display.text_paints(1, &overlay.paints)?;
                        display.text_views(1, &overlay.views)?;
                    }
                    if let Some(active) = scrolling {
                        let bucket = (now / 500.) as u64;
                        if (hud != bucket || scroll_active != active)
                            && hud_tx
                                .try_send((
                                    f.epoch,
                                    bucket,
                                    if uploading
                                        || f.paint.document.as_ref().is_some_and(|d| d.loading)
                                    {
                                        "Preparing document...".into()
                                    } else {
                                        scroll_meter.label(active)
                                    },
                                    Some(f.paint.viewport),
                                ))
                                .is_ok()
                        {
                            hud = bucket;
                            scroll_active = active;
                        }
                    }
                    if !animated
                        && scrolling.is_none()
                        && effect_revision != Some(f.paint.revisions.effects)
                    {
                        display.upload(2, &f.paint.effects)?;
                        if let Some(model) = &f.paint.model_effects {
                            let mut textures = Vec::new();
                            let mut draws = Vec::new();
                            for batch in &model.batches {
                                let texture = &batch.texture;
                                let slot = if let Some(index) =
                                    textures.iter().position(|id| id == &texture.id)
                                {
                                    index
                                } else {
                                    textures.push(texture.id);
                                    textures.len() - 1
                                };
                                display.model_texture(
                                    slot as u32,
                                    texture.id,
                                    [texture.width, texture.height],
                                    texture.repeat,
                                    &texture.rgba,
                                )?;
                                draws.extend([
                                    batch.first,
                                    batch.count,
                                    slot as u32,
                                    u32::from(batch.double_sided),
                                ]);
                            }
                            display.upload_model(&model.vertices, &draws, model.depth)?;
                        } else {
                            display.upload_model(&[], &[], [1., 0.])?;
                        }
                        if pan.enabled() {
                            vertex_upload_bytes += vertex_bytes(&f.paint.effects, &[]);
                            upload_calls += 1;
                        }
                        effect_revision = Some(f.paint.revisions.effects);
                    }
                    if let Some(world) = &f.paint.drawing {
                        if world_epoch != Some(f.paint.presentation_epoch) {
                            world_resources.clear();
                            world_epoch = Some(f.paint.presentation_epoch);
                        }
                        world_resources.retain(|id, _| world.keep.contains(id));
                        let mut world_slots = vec![];
                        let mut origins = vec![];
                        let mut world_styles = vec![];
                        for draw in &world.draws {
                            let slot = if let Some(slot) = world_resources.get(&draw.version) {
                                *slot
                            } else {
                                let slot = (0..256)
                                    .find(|slot| !world_resources.values().any(|used| used == slot))
                                    .ok_or("World GPU resource limit")?;
                                display.world_upload(slot, &draw.resource.vertices)?;
                                if pan.enabled() {
                                    vertex_upload_bytes += draw.resource.vertices.len() * 4;
                                    upload_calls += 1;
                                }
                                world_resources.insert(draw.version, slot);
                                slot
                            };
                            world_slots.push(slot);
                            origins.extend(draw.origin);
                            world_styles.extend([
                                draw.width,
                                if draw.variable { 1. } else { 0. },
                                draw.tint[0],
                                draw.tint[1],
                                draw.tint[2],
                                draw.tint[3],
                            ]);
                        }
                        display.world_frame_styled(
                            &world_slots,
                            &origins,
                            &world_styles,
                            [
                                world.scale,
                                world.extent[0],
                                world.extent[1],
                                world.grid[0],
                                world.grid[1],
                                world.grid[2],
                            ],
                        )?;
                    } else {
                        world_resources.clear();
                        world_epoch = None;
                    }
                    let mut slots = vec![];
                    for layer in &f.paint.order {
                        use otrios_core::canvas::presentation::Layer;
                        match layer {
                            Layer::Base => {
                                if let Some(chunks) = &chunk_slots {
                                    slots.extend(chunks[0].iter().copied());
                                } else {
                                    slots.push(0);
                                }
                            }
                            Layer::Drawing => slots.push(131),
                            Layer::Document => slots.extend(document_slots.iter().copied()),
                            Layer::Overlay => {
                                if let Some(chunks) = &chunk_slots {
                                    slots.extend(chunks[1].iter().copied());
                                } else {
                                    slots.push(1);
                                }
                            }
                            Layer::Effects => slots.push(2),
                        }
                    }
                    // An unopened mount still presents a cleared surface.
                    if slots.is_empty() {
                        slots.push(0);
                    }
                    if animated {
                        slots.push(1);
                    }
                    if animated || scrolling.is_some() {
                        slots.push(2);
                    }
                    let draw_call_started = pan.start();
                    display.draw_slots(surface.projection_for(f.paint.viewport), &slots)?;
                    let draw_submitted = pan.start();
                    // Only CPU composition may overlap the blocking present.
                    // The worker shares immutable Arc snapshots; this thread
                    // retains all GPU ownership and the held frame (including
                    // capture/input/display identity) until present completes.
                    // One release per serial admits at most one queued successor
                    // into the single-slot frame channel, even on redraws.
                    if capacity_released != f.serial {
                        send(Input::RenderReady(f.serial))?;
                        capacity_released = f.serial;
                        pan.record(|| {
                            serde_json::json!({"event":"renderer_capacity_release",
                            "serial":f.serial,"released_us":process_us(Instant::now())})
                        });
                    }
                    if drawn >= capture_after
                        && !f.ui_ref.is_empty()
                        && let Some(path) = capture.take()
                    {
                        let info = display.info();
                        let rgba = display.pixels()?;
                        let mut ppm =
                            format!("P6\n{} {}\n255\n", info.width, info.height).into_bytes();
                        for row in rgba.chunks_exact(info.width as usize * 4).rev() {
                            for pixel in row.chunks_exact(4) {
                                ppm.extend_from_slice(&pixel[..3]);
                            }
                        }
                        fs::write(path, ppm).map_err(|e| e.to_string())?;
                    }
                    if compose.len() < 20000 {
                        compose.push(before.elapsed().as_micros() as u64);
                    }
                    let before = Instant::now();
                    let flip = display.present()?;
                    // Capture actual display completion before target locks, HUD or credit work.
                    let returned = pan.start();
                    if let (Some(draw_started), Some(returned)) = (draw_started, returned) {
                        pan.record(|| serde_json::json!({"event":"present","serial":f.serial,
                            "epoch":f.epoch,"input":f.local_input.map(|i| i.json()),
                            "local_update":f.local_update,"unique_serial":acked != f.serial,
                            "prepare_started_us":process_us(draw_started),
                            "draw_started_us":draw_call_started.map(process_us),
                            "draw_submitted_us":draw_submitted.map(process_us),"present_started_us":process_us(before),
                            "returned_us":process_us(returned),"drm_usec":flip.usec,
                            "drm_sequence":flip.sequence,"drm_crtc":flip.crtc,
                            "base_mesh_changed":base_changed,"overlay_mesh_changed":overlay_changed,
                            "host_vertex_upload_bytes":vertex_upload_bytes,"host_upload_calls":upload_calls,
                            "base_views":f.paint.base.views.len(),"document_uploading":uploading,
                            "document_upload_bytes_unmeasured":f.paint.document.is_some()}));
                    }
                    *input_target.lock().map_err(|_| "Touch target poisoned")? =
                        (!f.ui_ref.is_empty()).then(|| Target {
                            epoch: f.epoch,
                            viewport: f.paint.viewport,
                            access: f.access.clone(),
                        });
                    if scrolling == Some(true) {
                        scroll_meter.record(if flip.usec > 0 {
                            flip.usec as f64 / 1000.
                        } else {
                            started.elapsed().as_secs_f64() * 1000.
                        });
                    }
                    if present.len() < 20000 {
                        present.push(before.elapsed().as_micros() as u64);
                    }
                    if flip.usec > 0 && flips.len() < 20000 {
                        flips.push((started.elapsed().as_secs_f64(), flip));
                    }
                    if acked != f.serial {
                        let info = display.info();
                        send(Input::Presented(
                            Box::new(f.clone()),
                            "gles2-direct".into(),
                            DisplayInfo {
                                video: "DRM",
                                rotation: surface.degrees(),
                                output: surface.extent(),
                                touch_calibrated: true,
                                touch_devices: 1,
                                format: if rgb565 { "RGB565" } else { "XRGB8888" },
                                color_bits: [info.red, info.green, info.blue, info.alpha],
                                stride: info.stride,
                            },
                        ))?;
                        acked = f.serial;
                    }
                    drawn += 1;
                    dirty = uploading;
                    if frames.is_some_and(|n| drawn >= n) {
                        break;
                    }
                } else {
                    thread::sleep(Duration::from_millis(4));
                }
            } else {
                thread::sleep(Duration::from_millis(4));
            }
        }
        Ok(())
    })();
    input_stop.store(true, Ordering::Release);
    let input_result = input_worker
        .join()
        .map_err(|_| "Touch input worker panicked");
    drop(hud_tx);
    hud_worker
        .join()
        .map_err(|_| "Presentation telemetry worker panicked")?;
    let _ = input_tx.send(Input::Stop);
    let worker_result = worker.join().map_err(|_| "State worker panicked")?;
    input_result??;
    result?;
    worker_result?;
    if let Some(path) = report {
        compose.sort_unstable();
        present.sort_unstable();
        let sample: Vec<_> = flips
            .iter()
            .filter(|(s, _)| *s >= 2.)
            .map(|(_, f)| *f)
            .collect();
        let mut intervals: Vec<_> = sample
            .windows(2)
            .map(|w| w[1].usec.saturating_sub(w[0].usec))
            .collect();
        intervals.sort_unstable();
        let missed: u64 = sample
            .windows(2)
            .map(|w| u64::from(w[1].sequence.wrapping_sub(w[0].sequence).saturating_sub(1)))
            .sum();
        let duration = sample
            .first()
            .zip(sample.last())
            .map(|(a, b)| (b.usec - a.usec) as f64 / 1e6)
            .unwrap_or(0.);
        let actual_fps = if duration > 0. {
            sample.len().saturating_sub(1) as f64 / duration
        } else {
            0.
        };
        let info = display.info();
        let cadence: serde_json::Value =
            serde_json::from_str(&presenter.stats()).map_err(|e| e.to_string())?;
        let report = serde_json::json!({"renderer":"gles2-direct","font_renderer":"slug-coverage-cache","alpha":"premultiplied","font_resource":otrios_core::dashboard::font_reference::RESOURCE_SHA256,"font_cache":display.glyph_cache_stats(),"gamma":if display.linear_scene_enabled() {"linear-light-srgb"} else {"srgb-framebuffer-blend"},"video":"DRM","drawn":drawn,"seconds":started.elapsed().as_secs_f64(),"scanout_format":if rgb565{"RGB565"}else{"XRGB8888"},"stride":info.stride,"color_bits":[info.red,info.green,info.blue,info.alpha],"output":[info.width,info.height],"rotation":surface.degrees(),"cadence":cadence,"compose_submit_p50_us":percentile(&compose,0.5),"compose_submit_p95_us":percentile(&compose,0.95),"compose_submit_p99_us":percentile(&compose,0.99),"compose_submit_max_us":compose.last(),"present_p50_us":percentile(&present,0.5),"present_p95_us":percentile(&present,0.95),"load_requested_hz":load,"worker_stall_ms":stall,"load_updates":model.as_ref().map(|f|f.updates),"received_app_updates":model.as_ref().map(|f|f.received_updates),"screen":model.as_ref().map(|f|&f.screen),"objects":model.as_ref().map(|f|f.intent.count),"kernel_flips":{"events":sample.len(),"seconds":duration,"fps":actual_fps,"missed_vblanks":missed,"p50_us":percentile(&intervals,0.5),"p95_us":percentile(&intervals,0.95),"p99_us":percentile(&intervals,0.99),"max_us":intervals.last(),"crtc":sample.first().map(|f|f.crtc)},"measurement":"kernel page-flip completions after two-second warmup; no tracing"});
        fs::write(path, report.to_string()).map_err(|e| e.to_string())?;
        println!("{report}");
    }
    Ok(())
}
