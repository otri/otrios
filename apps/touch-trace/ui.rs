// SPDX-License-Identifier: Apache-2.0
use crate::authoring::*;
use otrios_interfaces::canvas::{InkOptions, Ui};
pub fn description() -> Ui {
    let pad = canvas(vec![])
        .pin_edges(0.)
        .key("drawing-control")
        .on_drag("Drawing surface", Event::ink());
    AppUi::new("touch-trace", "Draw", schema("touch-trace-state-v1", &[]))
        .with_touch_pad("drawing-control")
        .with_ink_options(InkOptions {
            drawing: Some(otrios_interfaces::drawing::Options {
                reference: [1280, 800],
                grid: 80,
            }),
            lifetime_ms: None,
            max_segments: 64,
            fullscreen: false,
        })
        .with_responsive_viewport([320., 300.])
        .build(
            "Draw",
            vec![rectangle([250, 249, 246, 255]).pin_edges(0.), pad],
        )
}
