use std::{
    io::{self, Write},
    time::{Duration, Instant},
};

use crate::{
    config::DEFAULT_UI_SCALE,
    font::FontSystem,
    overlay::{OverlayRenderContext, OverlayState, PlaybackOverlay},
    subtitle::{SubtitleLayout, SubtitleRenderer, SubtitleTrack},
    terminal::{
        KITTY_IMAGE_IDS, KITTY_PLACEMENT_ID, KittyFramePlacement, KittyFrameWriter, PixelFormat,
        clear_screen_and_images,
    },
};

use super::layout::{CanvasFrame, TargetFrame};

pub(super) struct PlaybackView<W: Write> {
    pub(super) output: W,
    pub(super) target: TargetFrame,
    pub(super) canvas: CanvasFrame,
    writer: KittyFrameWriter,
    pub(super) overlay: PlaybackOverlay,
    pub(super) subtitle_renderer: SubtitleRenderer,
    pub(super) frame: Vec<u8>,
    pub(super) composited_frame: Vec<u8>,
    pub(super) previous_image_id: Option<u32>,
    pub(super) frame_serial: u32,
    pub(super) have_frame: bool,
    pub(super) use_native_size: bool,
    pub(super) dirty: bool,
    pub(super) volume_redraw_at: Option<Instant>,
    pub(super) last_overlay_visible: bool,
    pub(super) last_status_visible: bool,
    pub(super) last_media_info_visible: bool,
    pub(super) last_media_info_fps_visible: bool,
    pub(super) last_help_visible: bool,
}

impl<W: Write> PlaybackView<W> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        mut output: W,
        target: TargetFrame,
        canvas: CanvasFrame,
        fonts: &FontSystem,
        subtitle_language: Option<&str>,
        accent_color: [u8; 3],
        panel_opacity: u8,
        background_blur: u8,
    ) -> io::Result<Self> {
        clear_screen_and_images(&mut output)?;
        Ok(Self {
            output,
            target,
            canvas,
            writer: KittyFrameWriter::default(),
            overlay: PlaybackOverlay::new(fonts, accent_color, panel_opacity, background_blur),
            subtitle_renderer: SubtitleRenderer::new(fonts, subtitle_language),
            frame: vec![0_u8; target.frame_len()],
            composited_frame: vec![0_u8; canvas.frame_len()],
            previous_image_id: None,
            frame_serial: 0,
            have_frame: false,
            use_native_size: false,
            dirty: false,
            volume_redraw_at: None,
            last_overlay_visible: false,
            last_status_visible: false,
            last_media_info_visible: false,
            last_media_info_fps_visible: false,
            last_help_visible: false,
        })
    }

    pub(super) fn reset_presented_frame(&mut self) {
        self.have_frame = false;
        self.use_native_size = false;
        self.dirty = false;
        self.volume_redraw_at = None;
        // Keep the old image ID so the next upload retires it after drawing.
        self.reset_overlay_cache();
    }

    pub(super) fn reset_overlay_cache(&mut self) {
        self.last_overlay_visible = false;
        self.last_status_visible = false;
        self.last_media_info_visible = false;
        self.last_media_info_fps_visible = false;
        self.last_help_visible = false;
    }

    pub(super) fn render(
        &mut self,
        subtitle_track: Option<&SubtitleTrack>,
        subtitles_visible: bool,
        playback_position: Duration,
        overlay_state: &OverlayState,
        ui_scale: u8,
        source: TargetFrame,
    ) -> io::Result<()> {
        if self.frame.len() != self.target.frame_len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "decoded frame length does not match target frame length",
            ));
        }
        if self.composited_frame.len() != self.canvas.frame_len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "composited frame length does not match canvas frame length",
            ));
        }

        let needs_overlay = overlay_state.needs_compositing();
        let track = subtitle_track.filter(|_| subtitles_visible);
        let gap = track.map_or(Duration::MAX, |track| {
            self.subtitle_renderer
                .gap_remaining(track, playback_position)
        });
        // Request display-sized decoding ahead of the next cue. During the
        // resize debounce the terminal can still enlarge the existing frame.
        let can_scale = !gap.is_zero()
            && !overlay_state.needs_full_canvas()
            && (!needs_overlay || self.canvas.can_scale_info(source, ui_scale));
        self.use_native_size = can_scale && gap > Duration::from_secs(1);
        let canvas = if can_scale {
            self.canvas.at_video_size(self.target)
        } else {
            self.canvas
        };
        let full_canvas = canvas.video_x == 0
            && canvas.video_y == 0
            && canvas.video_width == canvas.width
            && canvas.video_height == canvas.height;
        let pixels = if full_canvas
            && self.target.width == canvas.width
            && self.target.height == canvas.height
            && !needs_overlay
            && !gap.is_zero()
        {
            &self.frame
        } else {
            let composed = &mut self.composited_frame[..canvas.frame_len()];
            copy_video_into_canvas(&self.frame, self.target, composed, canvas);
            if gap.is_zero()
                && let Some(subtitle_track) = track
            {
                self.subtitle_renderer.render(
                    composed,
                    SubtitleLayout {
                        canvas_width: canvas.width,
                        canvas_height: canvas.height,
                        video_x: canvas.video_x,
                        video_y: canvas.video_y,
                        video_width: canvas.video_width,
                        video_height: canvas.video_height,
                    },
                    subtitle_track,
                    playback_position,
                    subtitle_bottom_reserve(canvas.height, overlay_state.visible, ui_scale),
                );
            }
            if needs_overlay {
                self.overlay.render(
                    composed,
                    OverlayRenderContext {
                        width: canvas.width,
                        height: canvas.height,
                        terminal_cols: canvas.area.cols,
                        terminal_rows: canvas.area.rows,
                        scale_percent: self.canvas.scale_for_width(ui_scale, canvas.width),
                    },
                    overlay_state.clone(),
                );
            }

            &*composed
        };
        let image_id = KITTY_IMAGE_IDS[(self.frame_serial as usize) % KITTY_IMAGE_IDS.len()];
        self.writer.write_frame(
            PixelFormat::Rgb,
            &mut self.output,
            KittyFramePlacement {
                image_id,
                placement_id: KITTY_PLACEMENT_ID,
                z_index: 0,
                previous_image_id: self.previous_image_id,
                width: canvas.width,
                height: canvas.height,
                area: self.canvas.area,
            },
            pixels,
        )?;
        self.previous_image_id = Some(image_id);
        self.frame_serial = self.frame_serial.wrapping_add(1);
        self.have_frame = true;
        self.last_overlay_visible = overlay_state.visible;
        self.last_status_visible = overlay_state.status_message.is_some();
        self.last_media_info_visible = overlay_state.media_info.is_some();
        self.last_media_info_fps_visible = overlay_state
            .media_info
            .as_ref()
            .is_some_and(|info| info.display_fps.is_some());
        self.last_help_visible = overlay_state.help_visible;
        self.dirty = false;
        self.volume_redraw_at = None;
        Ok(())
    }
}

pub(super) fn copy_video_into_canvas(
    frame: &[u8],
    target: TargetFrame,
    canvas_frame: &mut [u8],
    canvas: CanvasFrame,
) {
    let dst_width = canvas.width as usize;
    let dst_x = canvas.video_x as usize;
    let dst_y = canvas.video_y as usize;
    let video_width = canvas
        .video_width
        .min(canvas.width.saturating_sub(canvas.video_x)) as usize;
    let video_height = canvas
        .video_height
        .min(canvas.height.saturating_sub(canvas.video_y)) as usize;
    if video_width == 0 || video_height == 0 {
        canvas_frame.fill(0);
        return;
    }

    // Only the bars can retain old overlays after the video is copied.
    let stride = dst_width * 3;
    let start = dst_y * stride;
    let end = start + video_height * stride;
    canvas_frame[..start].fill(0);
    canvas_frame[end..].fill(0);
    if video_width < dst_width {
        for row in canvas_frame[start..end].chunks_exact_mut(stride) {
            row[..dst_x * 3].fill(0);
            row[(dst_x + video_width) * 3..].fill(0);
        }
    }

    let src_width = target.width as usize;
    let src_height = target.height as usize;
    let src_row_bytes = src_width * 3;
    if video_width == src_width && video_height == src_height {
        if video_width == dst_width {
            canvas_frame[start..end].copy_from_slice(frame);
            return;
        }
        for row in 0..src_height {
            let src_start = row * src_row_bytes;
            let dst_start = ((dst_y + row) * dst_width + dst_x) * 3;
            canvas_frame[dst_start..dst_start + src_row_bytes]
                .copy_from_slice(&frame[src_start..src_start + src_row_bytes]);
        }
        return;
    }

    for dst_row in 0..video_height {
        let src_row = (dst_row * src_height / video_height).min(src_height.saturating_sub(1));
        let src_row_start = src_row * src_row_bytes;
        let dst_row_start = ((dst_y + dst_row) * dst_width + dst_x) * 3;
        for dst_col in 0..video_width {
            let src_col = (dst_col * src_width / video_width).min(src_width.saturating_sub(1));
            let src_offset = src_row_start + src_col * 3;
            let dst_offset = dst_row_start + dst_col * 3;
            canvas_frame[dst_offset..dst_offset + 3]
                .copy_from_slice(&frame[src_offset..src_offset + 3]);
        }
    }
}

fn subtitle_bottom_reserve(height: u32, overlay_visible: bool, ui_scale: u8) -> u32 {
    if overlay_visible {
        (height / 7).clamp(28, 64) * u32::from(ui_scale.max(DEFAULT_UI_SCALE))
            / u32::from(DEFAULT_UI_SCALE)
    } else {
        0
    }
}
