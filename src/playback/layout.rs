use std::time::{Duration, Instant};

use crate::{
    config::DEFAULT_UI_SCALE,
    terminal::{ImageArea, terminal_pixel_size},
};

const MAX_DECODE_WIDTH: u32 = 1920;
const MAX_DECODE_HEIGHT: u32 = 1200;
const MAX_CANVAS_WIDTH: u32 = 1920;
const MAX_CANVAS_HEIGHT: u32 = MAX_DECODE_HEIGHT;
const NORMAL_OVERLAY_SCALE_PERCENT: u32 = 100;
const MAX_OVERLAY_SCALE_PERCENT: u32 = 125;
pub(super) const RESIZE_SETTLE_FOR: Duration = Duration::from_millis(140);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct TargetFrame {
    pub(super) width: u32,
    pub(super) height: u32,
}

impl TargetFrame {
    pub(super) fn frame_len(self) -> usize {
        self.width as usize * self.height as usize * 3
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct CanvasFrame {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) terminal_width: u32,
    pub(super) terminal_height: u32,
    pub(super) video_x: u32,
    pub(super) video_y: u32,
    pub(super) video_width: u32,
    pub(super) video_height: u32,
    pub(super) overlay_scale_percent: u32,
    pub(super) area: ImageArea,
}

impl CanvasFrame {
    // History redraws on input, so it can afford more pixels than live video.
    // Keep the displayed UI size stable and bound the two RGB passes plus RGBA output.
    pub(super) fn for_history(self) -> Self {
        let size = cap_pixels(self.terminal_width, self.terminal_height, 2560, 1600);
        Self {
            width: size.width,
            height: size.height,
            video_x: 0,
            video_y: 0,
            video_width: size.width,
            video_height: size.height,
            overlay_scale_percent: self.scale_for_width(DEFAULT_UI_SCALE, size.width),
            ..self
        }
    }

    /// Preserve the terminal's aspect ratio and cell placement while letting it
    /// enlarge the finished image. Only the letterbox bars need extra pixels.
    pub(super) fn at_video_size(self, target: TargetFrame) -> Self {
        if target.width >= self.video_width || target.height >= self.video_height {
            return self;
        }
        let scaled = |extent: u32, video: u32, native: u32| (extent * native + video / 2) / video;
        let width = scaled(self.width, self.video_width, target.width);
        let height = scaled(self.height, self.video_height, target.height);
        Self {
            width,
            height,
            video_width: target.width,
            video_height: target.height,
            video_x: (width - target.width) / 2,
            video_y: (height - target.height) / 2,
            ..self
        }
    }

    pub(super) fn scale_for_width(self, ui_scale: u8, width: u32) -> u32 {
        (self.ui_scale_percent(ui_scale) * width + self.width / 2) / self.width
    }

    pub(super) fn can_scale_info(self, source: TargetFrame, ui_scale: u8) -> bool {
        // Keep the normal 18px font at least 12px before terminal scaling.
        let canvas = self.at_video_size(source);
        canvas.width >= 420
            && canvas.height >= 240
            && self.scale_for_width(ui_scale, canvas.width) >= 66
    }

    pub(super) fn ui_scale_percent(self, ui_scale: u8) -> u32 {
        let normal = u32::from(DEFAULT_UI_SCALE);
        (self.overlay_scale_percent * u32::from(ui_scale) + normal / 2) / normal
    }

    pub(super) fn frame_len(self) -> usize {
        self.width as usize * self.height as usize * 3
    }
}

#[derive(Default)]
pub(super) struct ResizeTracker {
    pending: Option<(TargetFrame, Instant)>,
}

impl ResizeTracker {
    pub(super) fn decoder_target(
        &mut self,
        active: TargetFrame,
        observed: TargetFrame,
        now: Instant,
    ) -> TargetFrame {
        if observed == active {
            self.pending = None;
        } else if let Some((target, since)) = self.pending
            && target == observed
        {
            if now.duration_since(since) >= RESIZE_SETTLE_FOR {
                self.pending = None;
                return observed;
            }
        } else {
            self.pending = Some((observed, now));
        }
        active
    }
}

pub(super) fn terminal_target_and_canvas(
    source_width: u32,
    source_height: u32,
) -> (TargetFrame, CanvasFrame) {
    let (cols, rows) = crossterm::terminal::size().unwrap_or((80, 24));
    let cols = cols.max(1);
    let rows = rows.max(1);
    let (pixel_width, pixel_height) = terminal_pixel_size(cols, rows);
    let canvas = canvas_for_terminal(
        source_width,
        source_height,
        cols,
        rows,
        pixel_width,
        pixel_height,
    );
    // Decode directly to the dimensions Kitty will display. This avoids a
    // second nearest-neighbour enlargement in the Rust compositor.
    let target = target_for_bounds(
        source_width,
        source_height,
        canvas.video_width,
        canvas.video_height,
    );
    (target, canvas)
}

fn canvas_for_terminal(
    source_width: u32,
    source_height: u32,
    cols: u16,
    rows: u16,
    pixel_width: u32,
    pixel_height: u32,
) -> CanvasFrame {
    let canvas = cap_pixels(
        pixel_width.max(1),
        pixel_height.max(1),
        MAX_CANVAS_WIDTH,
        MAX_CANVAS_HEIGHT,
    );
    let video = fit_pixels(source_width, source_height, canvas.width, canvas.height);
    let video_x = canvas.width.saturating_sub(video.width) / 2;
    let video_y = canvas.height.saturating_sub(video.height) / 2;
    let overlay_scale_percent =
        overlay_scale_percent(pixel_width, pixel_height, canvas.width, canvas.height);

    CanvasFrame {
        width: canvas.width,
        height: canvas.height,
        terminal_width: pixel_width.max(1),
        terminal_height: pixel_height.max(1),
        video_x,
        video_y,
        video_width: video.width,
        video_height: video.height,
        overlay_scale_percent,
        area: ImageArea {
            x: 0,
            y: 0,
            cols,
            rows,
        },
    }
}

fn target_for_bounds(
    source_width: u32,
    source_height: u32,
    pixel_width: u32,
    pixel_height: u32,
) -> TargetFrame {
    let max_width = pixel_width.clamp(1, MAX_DECODE_WIDTH);
    let max_height = pixel_height.clamp(1, MAX_DECODE_HEIGHT);
    let capped = fit_pixels(source_width, source_height, max_width, max_height);

    TargetFrame {
        width: capped.width.max(1),
        height: capped.height.max(1),
    }
}

#[derive(Clone, Copy)]
struct PixelSize {
    width: u32,
    height: u32,
}

fn fit_pixels(source_width: u32, source_height: u32, max_width: u32, max_height: u32) -> PixelSize {
    let source_aspect = f64::from(source_width.max(1)) / f64::from(source_height.max(1));
    let max_aspect = f64::from(max_width.max(1)) / f64::from(max_height.max(1));

    let (width, height) = if max_aspect > source_aspect {
        (
            (f64::from(max_height) * source_aspect).round() as u32,
            max_height,
        )
    } else {
        (
            max_width,
            (f64::from(max_width) / source_aspect).round() as u32,
        )
    };

    PixelSize {
        width: width.max(1),
        height: height.max(1),
    }
}

fn cap_pixels(width: u32, height: u32, max_width: u32, max_height: u32) -> PixelSize {
    fit_pixels(
        width,
        height,
        width.min(max_width).max(1),
        height.min(max_height).max(1),
    )
}

fn overlay_scale_percent(
    pixel_width: u32,
    pixel_height: u32,
    canvas_width: u32,
    canvas_height: u32,
) -> u32 {
    let width_scale = f64::from(pixel_width.max(1)) / f64::from(canvas_width.max(1));
    let height_scale = f64::from(pixel_height.max(1)) / f64::from(canvas_height.max(1));
    let canvas_scale = width_scale.max(height_scale).max(1.0);
    let boost = ((canvas_scale - 1.0) * 40.0).round() as u32;

    NORMAL_OVERLAY_SCALE_PERCENT
        .saturating_add(boost)
        .clamp(NORMAL_OVERLAY_SCALE_PERCENT, MAX_OVERLAY_SCALE_PERCENT)
}

#[cfg(test)]
#[path = "tests/layout.rs"]
mod tests;
