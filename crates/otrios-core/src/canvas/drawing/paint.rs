// SPDX-License-Identifier: LGPL-3.0-only
//! Shared scene chrome. Hosts mirror controls and text input; they own no tools.
use super::editor::{Gesture, Tool};
use super::*;
use crate::dashboard::{
    components::{canvas, node, text},
    keyboard::Keyboard,
};
use otrios_interfaces::drawing::Value;
use otrios_interfaces::scene::{Action, Primitive, SwitchSemantics, TouchResponder};
pub const BASE: u32 = 3_800_000_000;
pub const TEXT_ID: u32 = BASE + 20_000;
#[derive(Clone, Copy)]
struct Palette {
    bg: [u8; 4],
    text: [u8; 4],
    muted: [u8; 4],
    selected: [u8; 4],
}
fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            bg: [35, 40, 46, 255],
            text: [239, 241, 237, 255],
            muted: [172, 179, 187, 255],
            selected: [102, 82, 143, 255],
        }
    } else {
        Palette {
            bg: [255, 254, 250, 255],
            text: [44, 50, 43, 255],
            muted: [109, 116, 105, 255],
            selected: [225, 220, 255, 255],
        }
    }
}
fn button(
    code: u16,
    r: [f32; 4],
    label: &str,
    caption: &str,
    checked: bool,
    enabled: bool,
    p: Palette,
) -> SceneNode {
    let id = BASE + u32::from(code) * 8;
    let mut n = node(
        id,
        Rect::new(r[0], r[1], r[2], r[3]),
        Primitive::Canvas { clip: true },
    );
    n.children.push(node(
        id + 1,
        Rect::new(0., 0., r[2], r[3]),
        Primitive::Superellipse {
            radius: 10.,
            exponent: 4.,
            color: if checked { p.selected } else { p.bg },
        },
    ));
    n.children.push(text(
        id + 2,
        Rect::new(8., (r[3] - 24.) / 2., (r[2] - 16.).max(1.), 24.),
        caption,
        1,
        if enabled { p.text } else { p.muted },
    ));
    if enabled {
        n.responder = Some(TouchResponder::Activate(if code >= 1000 {
            Action::Clipboard(match code {
                1000 => otrios_interfaces::clipboard::Command::Copy,
                1001 => otrios_interfaces::clipboard::Command::Paste,
                _ => otrios_interfaces::clipboard::Command::CopyLatestMessage,
            })
        } else {
            Action::Drawing(code)
        }));
        n.semantics = Some(SwitchSemantics {
            label: label.into(),
            checked,
        });
    } else {
        n.responder = Some(TouchResponder::Consume);
    }
    n
}
fn label(id: u32, r: [f32; 4], value: &str, p: Palette) -> SceneNode {
    let mut n = text(
        id,
        Rect::new(r[0], r[1], r[2].max(1.), r[3].max(1.)),
        value,
        1,
        p.muted,
    );
    n.responder = Some(TouchResponder::PassThrough);
    n
}
impl View {
    pub fn nodes(&self, board: &state::Drawing, extent: [f32; 2], base: u32) -> Vec<SceneNode> {
        let mut nodes = self.presence_nodes(board, extent, base);
        let board = self.preview_board(board);
        let mut id = base + 10_000;
        for s in board.strokes.iter().filter(|s| !s.deleted) {
            if let Some(t) = &s.text {
                let Some(font) = &self.editor.font else {
                    continue;
                };
                let b = self.editor.bounds(s);
                let size = t.size as f32;
                let world_factor = size / font.metrics().cache_em(1.);
                let factor = world_factor * self.scale(extent);
                let color = s.style.clone().unwrap_or_default();
                let maxwidth = t
                    .value
                    .split('\n')
                    .map(|line| font.text_width(line, 1.) * world_factor)
                    .fold(0., f32::max);
                for (row, line) in t.value.split('\n').enumerate() {
                    let line_width = font.text_width(line, 1.) * world_factor;
                    let align = match t.align {
                        1 => (maxwidth - line_width) / 2.,
                        2 => maxwidth - line_width,
                        _ => 0.,
                    };
                    let mut at = 0.;
                    let mut chunk = String::new();
                    let mut chunks = vec![];
                    for ch in line.chars() {
                        if chunk.len() + ch.len_utf8()
                            > otrios_interfaces::drawing::TEXT_FRAGMENT_BYTES
                        {
                            chunks.push(std::mem::take(&mut chunk));
                        }
                        chunk.push(ch);
                    }
                    if !chunk.is_empty() {
                        chunks.push(chunk);
                    }
                    for chunk in chunks {
                        let width = font.text_width(&chunk, 1.);
                        let pos = self.screen(
                            [
                                b[0] + align + at * world_factor,
                                b[1] + row as f32 * size * 1.25,
                            ],
                            extent,
                        );
                        at += width;
                        let height = font.metrics().line_height(1.);
                        if pos[0] + width * factor < 0.
                            || pos[1] + height * factor < 0.
                            || pos[0] > extent[0]
                            || pos[1] > extent[1]
                            || pos.iter().any(|n| n.abs() > 8192.)
                        {
                            continue;
                        }
                        let mut child = text(
                            id + 1,
                            Rect::new(0., 0., width.max(1.).min(8192.), height.min(8192.)),
                            &chunk,
                            1,
                            [
                                color.color[0],
                                color.color[1],
                                color.color[2],
                                color.opacity,
                            ],
                        );
                        child.responder = Some(TouchResponder::PassThrough);
                        let mut scales = vec![];
                        let mut f = factor;
                        while f > 4. {
                            scales.push(4.);
                            f /= 4.;
                        }
                        while f < 0.1 {
                            scales.push(0.1);
                            f /= 0.1;
                        }
                        scales.push(f);
                        for scale in scales.into_iter().rev() {
                            id += 2;
                            let mut n = node(
                                id,
                                Rect::new(0., 0., 8192., 8192.),
                                Primitive::Viewport { scale },
                            );
                            n.responder = Some(TouchResponder::PassThrough);
                            n.children.push(child);
                            child = n;
                        }
                        child.frame.x = pos[0];
                        child.frame.y = pos[1];
                        nodes.push(child);
                        id += 2;
                    }
                }
            }
        }
        let selected = board
            .strokes
            .iter()
            .filter(|s| !s.deleted && self.editor.selected.contains(&s.id))
            .map(|s| self.editor.bounds(s))
            .collect::<Vec<_>>();
        if !selected.is_empty() {
            let low = self.screen(
                [
                    selected.iter().map(|b| b[0]).fold(f32::MAX, f32::min),
                    selected.iter().map(|b| b[1]).fold(f32::MAX, f32::min),
                ],
                extent,
            );
            let high = self.screen(
                [
                    selected.iter().map(|b| b[2]).fold(f32::MIN, f32::max),
                    selected.iter().map(|b| b[3]).fold(f32::MIN, f32::max),
                ],
                extent,
            );
            for (a, b) in [
                (low, [high[0], low[1]]),
                ([high[0], low[1]], high),
                (high, [low[0], high[1]]),
                ([low[0], high[1]], low),
            ] {
                if let Some(points) = super::clip_segment(a, b, extent) {
                    let mut n = node(
                        id,
                        Rect::new(0., 0., extent[0], extent[1]),
                        Primitive::Path {
                            points: points.to_vec(),
                            width: 1.5,
                            color: [105, 72, 211, 255],
                        },
                    );
                    n.responder = Some(TouchResponder::PassThrough);
                    nodes.push(n);
                    id += 1;
                }
            }
        }
        if let Some(Gesture::Box { start, end }) = &self.editor.gesture {
            let a = self.screen(*start, extent);
            let b = self.screen(*end, extent);
            let x = a[0].min(b[0]).clamp(0., extent[0]);
            let y = a[1].min(b[1]).clamp(0., extent[1]);
            let mut n = node(
                id,
                Rect::new(
                    x,
                    y,
                    (a[0].max(b[0]).min(extent[0]) - x).max(1.),
                    (a[1].max(b[1]).min(extent[1]) - y).max(1.),
                ),
                Primitive::Superellipse {
                    radius: 0.,
                    exponent: 2.,
                    color: [105, 72, 211, 35],
                },
            );
            n.responder = Some(TouchResponder::PassThrough);
            nodes.push(n);
        }
        nodes
    }
    pub fn chrome(
        &self,
        extent: [f32; 2],
        dark: bool,
        editable: bool,
        keyboard: &Keyboard,
        header_slot: Option<[f32; 2]>,
    ) -> Vec<SceneNode> {
        let [w, h] = extent;
        let p = palette(dark);
        let compact = w < 700.;
        let mut nodes = vec![];
        if let Some(d) = &self.editor.draft {
            let y = if compact { 112. } else { 80. };
            let bw = (w - 32.) / 4.;
            for (i, (code, label)) in [
                (1000, "Copy"),
                (1001, "Paste"),
                (80, "Done"),
                (81, "Cancel"),
            ]
            .into_iter()
            .enumerate()
            {
                nodes.push(button(
                    code,
                    [16. + i as f32 * bw, y, bw, 48.],
                    label,
                    if code == 1000 && self.editor.message.starts_with("Copied") {
                        "Copied"
                    } else {
                        label
                    },
                    false,
                    editable || code == 1000 || code == 81,
                    p,
                ));
            }
            let r = self.text_input_bounds(extent, keyboard.visible);
            let mut field = node(
                TEXT_ID,
                Rect::new(r[0], r[1], r[2], r[3]),
                Primitive::Canvas { clip: true },
            );
            field.responder = Some(TouchResponder::Activate(Action::Drawing(82)));
            field.semantics = Some(SwitchSemantics {
                label: "Drawing text editor".into(),
                checked: false,
            });
            field.children.push(node(
                TEXT_ID + 1,
                Rect::new(0., 0., r[2], r[3]),
                Primitive::Superellipse {
                    radius: 8.,
                    exponent: 4.,
                    color: p.bg,
                },
            ));
            for (i, line) in d.buffer.text().split('\n').take(4).enumerate() {
                field.children.push(text(
                    TEXT_ID + 2 + i as u32,
                    Rect::new(12., 12. + i as f32 * 28., (r[2] - 24.).max(1.), 28.),
                    &line
                        .chars()
                        .scan(0, |n, c| {
                            *n += c.len_utf8();
                            (*n <= 240).then_some(c)
                        })
                        .collect::<String>(),
                    1,
                    p.text,
                ));
            }
            if !self.editor.message.is_empty() {
                nodes.push(label(
                    BASE + 10001,
                    [16., r[1] - 28., w - 32., 24.],
                    &self.editor.message.chars().take(96).collect::<String>(),
                    p,
                ));
            }
            nodes.push(field);
            return nodes;
        }
        let (x, y, width) = if let Some([start, end]) = header_slot {
            (start, 30., ((end - start) / 6.).min(76.))
        } else {
            (
                16.,
                if compact { 112. } else { 80. },
                ((w - 32.) / 6.).clamp(48., 76.),
            )
        };
        let helper_y = if header_slot.is_some() { 100. } else { y + 54. };
        let actions_y = if header_slot.is_some() { 132. } else { y + 86. };
        for (i, (caption, label, tool)) in [
            ("Hand", "Move canvas (H)", Tool::Hand),
            ("Select", "Selection (V)", Tool::Select),
            ("Pen", "Pen (P)", Tool::Pen),
            ("Text", "Text (T)", Tool::Text),
            ("Erase", "Erase (E)", Tool::Erase),
        ]
        .into_iter()
        .enumerate()
        {
            let mut control = button(
                i as u16,
                [x + i as f32 * width, y, width, 48.],
                label,
                caption,
                self.editor.tool == tool,
                editable || matches!(tool, Tool::Hand | Tool::Select),
                p,
            );
            let points = match tool {
                Tool::Hand => vec![
                    [7., 18.],
                    [7., 10.],
                    [10., 9.],
                    [12., 17.],
                    [12., 4.],
                    [15., 3.],
                    [17., 16.],
                    [18., 2.],
                    [21., 3.],
                    [22., 17.],
                    [24., 6.],
                    [27., 7.],
                    [27., 24.],
                    [23., 30.],
                    [12., 30.],
                    [4., 22.],
                    [4., 18.],
                    [7., 18.],
                ],
                Tool::Select => vec![
                    [6., 3.],
                    [28., 17.],
                    [18., 20.],
                    [23., 29.],
                    [18., 31.],
                    [14., 22.],
                    [8., 28.],
                    [6., 3.],
                ],
                Tool::Pen => vec![
                    [4., 28.],
                    [7., 19.],
                    [23., 3.],
                    [29., 9.],
                    [13., 25.],
                    [4., 28.],
                    [7., 19.],
                    [13., 25.],
                ],
                Tool::Text => vec![[5., 28.], [16., 3.], [27., 28.], [22., 18.], [10., 18.]],
                Tool::Erase => vec![
                    [3., 20.],
                    [20., 3.],
                    [30., 13.],
                    [14., 29.],
                    [9., 29.],
                    [3., 23.],
                    [3., 20.],
                    [14., 29.],
                ],
            };
            let mut icon = node(
                control.id + 2,
                Rect::new((width - 32.) / 2., 8., 32., 32.),
                Primitive::Path {
                    points,
                    width: 2.,
                    color: p.text,
                },
            );
            icon.responder = Some(TouchResponder::PassThrough);
            control.children[1] = icon;
            nodes.push(control);
        }
        nodes.push(button(
            5,
            [x + 5. * width, y, width, 48.],
            "Tool properties",
            "Style",
            self.editor.properties,
            true,
            p,
        ));
        let helper = match self.editor.tool {
            Tool::Hand => "Drag to move canvas. Two fingers pan and pinch.",
            Tool::Select => "Click an object or drag a box. Drag selection to move.",
            Tool::Pen if compact => "One finger draws. Two fingers pan and pinch.",
            Tool::Pen => "Draw with one finger or pen. Space + drag pans.",
            Tool::Text => "Tap canvas to add text. Select text to edit or copy.",
            Tool::Erase => "Sweep to flag. Release erases. Esc / second touch cancels.",
        };
        nodes.push(label(
            BASE + 10000,
            [20., helper_y, w - 40., 24.],
            helper,
            p,
        ));
        let bottom = if keyboard.visible && self.editor.draft.is_some() {
            h - 296.
        } else {
            h - 60.
        };
        nodes.push(button(
            7,
            [16., bottom, 86., 48.],
            "Canvas scale and zoom options",
            &format!("{}%", (self.zoom * 100.).round() as i32),
            self.editor.zoom_menu,
            true,
            p,
        ));
        nodes.push(button(
            15,
            [110., bottom, 64., 48.],
            "Undo",
            "Undo",
            false,
            editable && !self.editor.undo.is_empty() && self.editor.pending.is_none(),
            p,
        ));
        nodes.push(button(
            16,
            [178., bottom, 64., 48.],
            "Redo",
            "Redo",
            false,
            editable && !self.editor.redo.is_empty() && self.editor.pending.is_none(),
            p,
        ));
        nodes.push(button(
            6,
            [w - 64., bottom, 48., 48.],
            "Drawing help",
            "?",
            self.editor.help,
            true,
            p,
        ));
        if !self.editor.message.is_empty() {
            nodes.push(label(
                BASE + 10001,
                [20., (bottom - 30.).max(helper_y + 26.), w - 40., 28.],
                &self.editor.message.chars().take(96).collect::<String>(),
                p,
            ));
        }
        if self.editor.tool == Tool::Select || self.editor.draft.is_some() {
            let ay = actions_y;
            let aw = ((w - 32.) / 5.).min(110.);
            for (i, (code, label, caption)) in [
                (1000, "Copy text to clipboard", "Copy"),
                (1001, "Paste text from OTriOS", "Paste"),
                (21, "Edit selected text", "Edit text"),
                (18, "Select all objects", "All"),
                (19, "Clear selection", "None"),
            ]
            .into_iter()
            .enumerate()
            {
                nodes.push(button(
                    code,
                    [16. + i as f32 * aw, ay, aw - 4., 48.],
                    label,
                    caption,
                    false,
                    true,
                    p,
                ));
            }
        }
        if self.editor.zoom_menu {
            let height = 5. * 48. + 16.;
            let top = (bottom - height - 8.).max(helper_y + 26.);
            let mut panel = canvas(
                BASE + 11000,
                Rect::new(16., top, (w - 32.).min(310.), height),
                vec![],
            );
            panel.responder = Some(TouchResponder::Consume);
            for (i, caption) in [
                "+ Zoom in",
                "- Zoom out",
                "Zoom to fit",
                "Zoom to selection",
                "Reset zoom",
            ]
            .iter()
            .enumerate()
            {
                panel.children.push(button(
                    10 + i as u16,
                    [8., 8. + i as f32 * 48., panel.frame.width - 16., 46.],
                    caption,
                    caption,
                    false,
                    i != 3 || !self.editor.selected.is_empty(),
                    p,
                ));
            }
            nodes.push(panel);
        }
        if self.editor.properties {
            let top = actions_y;
            let height = (h - top - 76.).max(48.).min(390.);
            let pw = (w - 32.).min(340.);
            let mut panel = node(
                BASE + 12000,
                Rect::new(16., top, pw, height),
                Primitive::Canvas { clip: true },
            );
            panel.responder = Some(TouchResponder::Consume);
            panel.children.push(node(
                BASE + 12001,
                Rect::new(0., 0., pw, height),
                Primitive::Superellipse {
                    radius: 12.,
                    exponent: 4.,
                    color: p.bg,
                },
            ));
            let mixed_color = self.editor.mixed(&Value::Color([0; 3]));
            let mixed_width = self.editor.mixed(&Value::Width(0));
            let mixed_variable = self.editor.mixed(&Value::Variable(false));
            let mixed_size = self.editor.mixed(&Value::Size(0));
            let mixed_align = self.editor.mixed(&Value::Align(0));
            let mixed_opacity = self.editor.mixed(&Value::Opacity(0));
            let mut cy = 8.;
            panel.children.push(label(
                BASE + 12002,
                [12., cy, pw - 24., 24.],
                if mixed_color {
                    "Color (mixed)"
                } else {
                    "Color"
                },
                p,
            ));
            cy += 28.;
            for (i, name) in ["Ink", "Red", "Green", "Blue", "Orange"].iter().enumerate() {
                let mut b = button(
                    30 + i as u16,
                    [
                        8. + i as f32 * (pw - 16.) / 5.,
                        cy,
                        (pw - 16.) / 5. - 4.,
                        48.,
                    ],
                    name,
                    name,
                    !mixed_color
                        && self.editor.style.color
                            == [
                                [30, 30, 30],
                                [224, 49, 49],
                                [47, 158, 68],
                                [25, 113, 194],
                                [240, 140, 0],
                            ][i],
                    editable,
                    p,
                );
                if let Some(child) = b.children.first_mut() {
                    if let Primitive::Superellipse { color, .. } = &mut child.primitive {
                        let c = [
                            [30, 30, 30],
                            [224, 49, 49],
                            [47, 158, 68],
                            [25, 113, 194],
                            [240, 140, 0],
                        ][i];
                        *color = [c[0], c[1], c[2], 255];
                    }
                }
                if let Some(child) = b.children.get_mut(1) {
                    if let Primitive::Text { color, .. } = &mut child.primitive {
                        *color = [255; 4];
                    }
                }
                if b.semantics.as_ref().is_some_and(|s| s.checked) {
                    if let Some(fill) = b.children.first_mut() {
                        fill.frame = Rect::new(3., 3., b.frame.width - 6., b.frame.height - 6.);
                    }
                    b.children.insert(
                        0,
                        node(
                            b.id + 3,
                            Rect::new(0., 0., b.frame.width, b.frame.height),
                            Primitive::Superellipse {
                                radius: 10.,
                                exponent: 4.,
                                color: p.selected,
                            },
                        ),
                    );
                }
                panel.children.push(b);
            }
            cy += 56.;
            if self.editor.tool == Tool::Text
                || self.editor.selected.iter().any(|id| {
                    self.editor
                        .board
                        .strokes
                        .iter()
                        .any(|s| s.id == *id && s.text.is_some())
                })
            {
                panel.children.push(label(
                    BASE + 12003,
                    [12., cy, pw - 24., 24.],
                    if mixed_size {
                        "Font size (mixed)"
                    } else {
                        "Font size"
                    },
                    p,
                ));
                cy += 26.;
                for (i, caption) in ["S", "M", "L", "XL"].iter().enumerate() {
                    panel.children.push(button(
                        60 + i as u16,
                        [
                            8. + i as f32 * (pw - 16.) / 4.,
                            cy,
                            (pw - 16.) / 4. - 4.,
                            48.,
                        ],
                        caption,
                        caption,
                        !mixed_size && self.editor.size == [20, 28, 36, 48][i],
                        editable,
                        p,
                    ));
                }
                cy += 54.;
                panel.children.push(label(
                    BASE + 12005,
                    [12., cy, pw - 24., 24.],
                    if mixed_align {
                        "Alignment (mixed)"
                    } else {
                        "Alignment"
                    },
                    p,
                ));
                cy += 26.;
                for (i, caption) in ["Left", "Center", "Right"].iter().enumerate() {
                    panel.children.push(button(
                        64 + i as u16,
                        [
                            8. + i as f32 * (pw - 16.) / 3.,
                            cy,
                            (pw - 16.) / 3. - 4.,
                            48.,
                        ],
                        caption,
                        caption,
                        !mixed_align && self.editor.align == i as u8,
                        editable,
                        p,
                    ));
                }
                cy += 54.;
            }
            if (self.editor.selected.is_empty() && self.editor.tool != Tool::Text)
                || self
                    .editor
                    .board
                    .strokes
                    .iter()
                    .any(|s| !s.deleted && s.text.is_none() && self.editor.selected.contains(&s.id))
            {
                panel.children.push(label(
                    BASE + 12006,
                    [12., cy, pw - 24., 24.],
                    if mixed_width {
                        "Stroke width (mixed)"
                    } else {
                        "Stroke width"
                    },
                    p,
                ));
                cy += 26.;
                for (i, caption) in ["Thin", "Medium", "Thick"].iter().enumerate() {
                    panel.children.push(button(
                        40 + i as u16,
                        [
                            8. + i as f32 * (pw - 16.) / 3.,
                            cy,
                            (pw - 16.) / 3. - 4.,
                            48.,
                        ],
                        caption,
                        caption,
                        !mixed_width && self.editor.style.width == [4, 8, 16][i],
                        editable,
                        p,
                    ));
                }
                cy += 54.;
                if mixed_variable {
                    panel.children.push(label(
                        BASE + 12007,
                        [12., cy, pw - 24., 24.],
                        "Pressure (mixed)",
                        p,
                    ));
                    cy += 26.;
                }
                for (i, caption) in ["Uniform", "Pressure / speed"].iter().enumerate() {
                    panel.children.push(button(
                        43 + i as u16,
                        [
                            8. + i as f32 * (pw - 16.) / 2.,
                            cy,
                            (pw - 16.) / 2. - 4.,
                            48.,
                        ],
                        caption,
                        caption,
                        !mixed_variable && self.editor.style.variable == (i == 1),
                        editable,
                        p,
                    ));
                }
                cy += 54.;
            }
            panel.children.push(label(
                BASE + 12004,
                [12., cy, pw - 24., 24.],
                if mixed_opacity {
                    "Opacity (mixed)"
                } else {
                    "Opacity"
                },
                p,
            ));
            cy += 26.;
            for (i, caption) in ["0", "25", "50", "75", "100"].iter().enumerate() {
                panel.children.push(button(
                    50 + i as u16,
                    [
                        8. + i as f32 * (pw - 16.) / 5.,
                        cy,
                        (pw - 16.) / 5. - 4.,
                        48.,
                    ],
                    caption,
                    caption,
                    !mixed_opacity && self.editor.style.opacity == [0, 64, 128, 191, 255][i],
                    editable,
                    p,
                ));
            }
            cy += 56.;
            let value = self
                .editor
                .opacity_preview
                .unwrap_or(self.editor.style.opacity);
            let id = BASE + 55 * 8;
            let width = pw - 24.;
            let mut slider = canvas(
                id,
                Rect::new(12., cy, width, 48.),
                vec![
                    node(
                        id + 1,
                        Rect::new(0., 22., width, 4.),
                        Primitive::Superellipse {
                            radius: 2.,
                            exponent: 2.,
                            color: p.selected,
                        },
                    ),
                    node(
                        id + 2,
                        Rect::new((width - 16.) * value as f32 / 255., 16., 16., 16.),
                        Primitive::Circle { color: p.text },
                    ),
                ],
            );
            if editable {
                slider.responder = Some(TouchResponder::Drag(Action::Drawing(55)));
                slider.semantics = Some(SwitchSemantics {
                    label: "Opacity".into(),
                    checked: false,
                });
            } else {
                slider.responder = Some(TouchResponder::Consume);
            }
            panel.children.push(slider);
            nodes.push(panel);
        }
        if self.editor.help {
            let top = helper_y + 26.;
            let ph = (h - top - 72.).max(48.).min(420.);
            let pw = (w - 32.).min(510.);
            let mut panel = node(
                BASE + 13000,
                Rect::new((w - pw) / 2., top, pw, ph),
                Primitive::Canvas { clip: true },
            );
            panel.responder = Some(TouchResponder::Consume);
            panel.children.push(node(
                BASE + 13001,
                Rect::new(0., 0., pw, ph),
                Primitive::Superellipse {
                    radius: 12.,
                    exponent: 4.,
                    color: p.bg,
                },
            ));
            for (i, line) in [
                "Draw tools",
                "H Hand   V Select   P Pen   T Text   E Erase",
                "Space + drag / middle mouse: pan",
                "Two fingers: pan and pinch",
                "Cmd/Ctrl+Z Undo; Shift+Cmd/Ctrl+Z Redo",
                "Shift+1 Fit; Shift+2 Selection; Shift+0 Reset",
                "Copy/Paste: text only, between OTriOS apps",
                "Escape cancels a gesture or text draft",
                "Erase: release commits; second touch cancels",
            ]
            .iter()
            .enumerate()
            {
                panel.children.push(label(
                    BASE + 13010 + i as u32,
                    [12., 12. + i as f32 * 36., pw - 24., 30.],
                    line,
                    p,
                ));
            }
            panel.children.push(button(
                17,
                [12., 348., pw - 24., 48.],
                "Clear drawing",
                "Clear drawing",
                false,
                editable,
                p,
            ));
            if !self.editor.undo.is_empty() && !self.editor.message.is_empty() {
                panel.children.push(button(
                    22,
                    [12., 404., pw - 24., 48.],
                    "Discard blocked undo entry",
                    "Discard blocked undo",
                    false,
                    editable,
                    p,
                ));
            }
            nodes.push(panel);
        }
        if let Some(index) = nodes
            .iter()
            .position(|n| [BASE + 11000, BASE + 12000, BASE + 13000].contains(&n.id))
        {
            let mut panel = nodes.remove(index);
            let title = if self.editor.zoom_menu {
                "Canvas scale"
            } else if self.editor.help {
                "Drawing help"
            } else {
                "Tool properties"
            };
            panel.children.retain(|n| {
                !matches!(n.primitive, Primitive::Superellipse { .. }) || n.responder.is_some()
            });
            let content_height = panel
                .children
                .iter()
                .map(|n| n.frame.y + n.frame.height)
                .fold(1., f32::max)
                + 12.;
            let top = if h < 500. {
                if compact { 112. } else { 80. }
            } else {
                panel.frame.y.min(h - 180.)
            };
            let height = (content_height + 56.)
                .min((h - top - 12.).max(80.))
                .min(440.);
            panel.frame.y = top;
            panel.frame.height = height;
            let children = std::mem::take(&mut panel.children);
            let mut inner = canvas(
                BASE + 15002,
                Rect::new(
                    0.,
                    -self.editor.panel.offset,
                    panel.frame.width,
                    content_height,
                ),
                children,
            );
            inner.responder = None;
            let body = canvas(
                BASE + 15001,
                Rect::new(0., 56., panel.frame.width, height - 56.),
                vec![inner],
            );
            panel.children = vec![
                node(
                    BASE + 15003,
                    Rect::new(0., 0., panel.frame.width, height),
                    Primitive::Superellipse {
                        radius: 12.,
                        exponent: 4.,
                        color: p.bg,
                    },
                ),
                label(
                    BASE + 15004,
                    [12., 16., panel.frame.width - 80., 28.],
                    title,
                    p,
                ),
                button(
                    8,
                    [panel.frame.width - 60., 4., 52., 48.],
                    "Close panel",
                    "Close",
                    false,
                    true,
                    p,
                ),
                body,
            ];
            if content_height > height - 56. {
                let body = height - 56.;
                let thumb = (body * body / content_height).max(16.).min(body);
                let offset = self.editor.panel.offset.clamp(0., content_height - body);
                let mut bar = node(
                    BASE + 15005,
                    Rect::new(
                        panel.frame.width - 5.,
                        56. + (body - thumb) * offset / (content_height - body),
                        3.,
                        thumb,
                    ),
                    Primitive::Superellipse {
                        radius: 1.5,
                        exponent: 2.,
                        color: p.muted,
                    },
                );
                bar.responder = Some(TouchResponder::PassThrough);
                panel.children.push(bar);
            }
            let modal = self.editor.help || self.editor.zoom_menu || compact;
            if modal {
                let mut barrier = canvas(BASE + 14999, Rect::new(0., 0., w, h), vec![panel]);
                barrier.responder = Some(TouchResponder::Activate(Action::Drawing(8)));
                barrier.semantics = Some(SwitchSemantics {
                    label: "Dismiss drawing panel".into(),
                    checked: false,
                });
                nodes.push(barrier);
            } else {
                nodes.push(panel);
            }
        }
        nodes
    }
    pub fn text_input_bounds(&self, extent: [f32; 2], keyboard: bool) -> [f32; 4] {
        let top = if extent[0] < 700. { 168. } else { 136. }
            + if self.editor.message.is_empty() {
                0.
            } else {
                28.
            };
        [
            16.,
            top,
            extent[0] - 32.,
            (extent[1] - top - if keyboard { 252. } else { 12. }).clamp(48., 180.),
        ]
    }
}

pub(crate) fn clipboard_buttons(
    x: f32,
    y: f32,
    width: f32,
    dark: bool,
    writable: bool,
) -> Vec<SceneNode> {
    let p = palette(dark);
    let bw = (width / 3.).min(160.);
    [
        (1000, "Copy text", "Copy text"),
        (1001, "Paste text from OTriOS", "Paste OTriOS"),
        (1002, "Copy latest message", "Copy latest"),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (code, label, caption))| {
        button(
            code,
            [x + i as f32 * bw, y, bw - 4., 48.],
            label,
            caption,
            false,
            writable || code != 1001,
            p,
        )
    })
    .collect()
}

pub(crate) fn keyboard_nodes(
    extent: [f32; 2],
    keyboard: &Keyboard,
    dark: bool,
) -> Option<SceneNode> {
    if !keyboard.visible {
        return None;
    }
    let p = palette(dark);
    let mut children = vec![];
    let mut root = node(
        BASE + 40000,
        Rect::new(0., (extent[1] - 240.).max(0.), extent[0], 240.),
        Primitive::Canvas { clip: true },
    );
    root.responder = Some(TouchResponder::Consume);
    children.push(node(
        BASE + 40001,
        Rect::new(0., 0., extent[0], 240.),
        Primitive::Superellipse {
            radius: 0.,
            exponent: 2.,
            color: p.bg,
        },
    ));
    for key in 0..crate::dashboard::keyboard::KEY_COUNT {
        let (row, col, cols) = match key {
            0..=11 => (0, key, 12),
            12..=22 => (1, key - 12, 11),
            23..=33 => (2, key - 23, 11),
            _ => (3, key - 34, 4),
        };
        let width = extent[0] / cols as f32;
        let id = BASE + 40100 + u32::from(key) * 4;
        let mut n = node(
            id,
            Rect::new(
                col as f32 * width + 2.,
                row as f32 * 58. + 4.,
                width - 4.,
                54.,
            ),
            Primitive::Canvas { clip: true },
        );
        n.children.push(node(
            id + 1,
            Rect::new(0., 0., width - 4., 54.),
            Primitive::Superellipse {
                radius: 6.,
                exponent: 4.,
                color: if keyboard.pressed(key) {
                    p.selected
                } else {
                    p.bg
                },
            },
        ));
        n.children.push(text(
            id + 2,
            Rect::new(6., 16., (width - 16.).max(1.), 28.),
            &keyboard.label(key),
            1,
            p.text,
        ));
        n.responder = Some(TouchResponder::Activate(Action::KeyboardKey(key)));
        n.semantics = Some(SwitchSemantics {
            label: keyboard.label(key),
            checked: false,
        });
        children.push(n);
    }
    root.children = children;
    Some(root)
}
