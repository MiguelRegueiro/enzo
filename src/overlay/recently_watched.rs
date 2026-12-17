use super::{
    OptionsAction, OptionsMenuState, OverlayHitPoint, OverlayRenderContext,
    geometry::text_size,
    options_overlay::{draw_options_menu, options_action},
    raster::{RoundedRect, blend_pixel, fill_rounded_rect, fill_solid_rect, rounded_rect_coverage},
    style::{OverlayPalette, PANEL_COLOR, TEXT_COLOR, TRACK_COLOR},
    text::{draw_overlay_text, fit_overlay_text, overlay_text_width},
    time_progress::format_timestamp,
};
use crate::{
    font::FontRenderer,
    resume::history::{Entry, HEIGHT, WIDTH},
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// Sample at pixel centers with 8 fractional bits for bilinear interpolation.
fn sample_axis(index: u32, length: u32, source: usize) -> (usize, u32) {
    // History thumbnails are always smaller than the cached 256x144 image.
    let pos = (2 * index + 1) * source as u32 * 128 / length - 128;
    ((pos / 256) as usize, pos % 256)
}

fn thumbnail_pixel(image: &[u8], (x, fx): (usize, u32), (y, fy): (usize, u32)) -> [u8; 3] {
    std::array::from_fn(|channel| {
        let row = |offset: usize| {
            let i = ((y + offset) * WIDTH + x) * 3 + channel;
            u32::from(image[i]) * (256 - fx) + u32::from(image[i + 3]) * fx
        };
        ((row(0) * (256 - fy) + row(1) * fy + 32768) >> 16) as u8
    })
}

pub(crate) enum Hit {
    Open,
    Row(usize),
    Menu(OptionsAction),
}
pub(crate) struct ListFrame {
    pub pixels: Vec<u8>,
    layout: (u32, u32, u32, u8, [u8; 3]),
    first: usize,
    selected: usize,
    count: usize,
}

pub(crate) struct RecentlyWatched {
    pub context: OverlayRenderContext,
    pub first: usize,
    pub visible: usize,
    panel_alpha: u8,
    left: u32,
    right: u32,
    unit: u32,
    top: u32,
    pitch: u32,
}
impl RecentlyWatched {
    pub fn new(
        c: OverlayRenderContext,
        first: usize,
        selected: usize,
        len: usize,
        opacity: u8,
    ) -> Self {
        let unit =
            text_size(c.width, c.height, c.scale_percent).clamp(10, (c.height / 12).clamp(10, 36));
        let left = (c.width.saturating_sub(46 * unit) / 2).max(unit.min(c.width / 12));
        let top = unit * 3;
        let pitch = unit * 5;
        let visible = (c.height.saturating_sub(top + 2 * unit) / pitch).max(1) as usize;
        Self {
            panel_alpha: (u16::from(opacity) * 255 / 100) as u8,
            context: c,
            first: first
                .min(selected)
                .min(len.saturating_sub(visible))
                .max((selected + 1).saturating_sub(visible)),
            visible,
            left,
            right: c.width - left,
            unit,
            top,
            pitch,
        }
    }
    pub fn hit(
        &self,
        p: OverlayHitPoint,
        menu: Option<&OptionsMenuState>,
        font: Option<&mut FontRenderer>,
        len: usize,
    ) -> Option<Hit> {
        if let Some(state) = menu {
            return options_action(self.context, state, p, font).map(Hit::Menu);
        }
        if p.x < self.left || p.x >= self.right {
            return None;
        }
        if len == 0 && p.y.abs_diff(self.context.height / 2) < self.unit * 2 {
            return Some(Hit::Open);
        }
        if p.y >= self.top {
            let row = ((p.y - self.top) / self.pitch) as usize;
            if row < self.visible && row + self.first < len {
                return Some(Hit::Row(self.first + row));
            }
        }
        None
    }
    // The card sits on a uniform matte. Blend once for the straight spans
    // and only calculate subpixel coverage in the four corners.
    fn fill_card(&self, frame: &mut [u8], y: u32, matte: [u8; 3], color: [u8; 3]) {
        let width = self.right - self.left;
        let height = self.pitch - self.unit / 3;
        let radius = (self.unit / 2).min(width / 2);
        let rect = RoundedRect {
            x: 0.,
            y: 0.,
            width: width.into(),
            height: height.into(),
            radius: radius.into(),
        };
        let mut solid = matte;
        blend_pixel(&mut solid, 0, color, self.panel_alpha);
        let span = solid.repeat(width as usize);
        for dy in 0..height.min(self.context.height.saturating_sub(y)) {
            let pos = (((y + dy) * self.context.width + self.left) * 3) as usize;
            let row = &mut frame[pos..pos + span.len()];
            row.copy_from_slice(&span);
            let edge = dy.min(height - 1 - dy);
            if edge < radius {
                for dx in 0..radius {
                    let coverage = rounded_rect_coverage(dx as f64 + 0.5, edge as f64 + 0.5, rect);
                    let mut pixel = matte;
                    blend_pixel(
                        &mut pixel,
                        0,
                        color,
                        (coverage * f64::from(self.panel_alpha)).round() as u8,
                    );
                    for x in [dx, width - 1 - dx] {
                        let offset = x as usize * 3;
                        row[offset..offset + 3].copy_from_slice(&pixel);
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        mut font: Option<&mut FontRenderer>,
        entries: &[Entry],
        selected: usize,
        accent: [u8; 3],
        menu: Option<&OptionsMenuState>,
        status: Option<&str>,
        mut help: Option<(&mut usize, u8)>,
        previous: Option<&ListFrame>,
    ) -> ListFrame {
        let c = self.context;
        let (w, h, u, l, r) = (c.width, c.height, self.unit, self.left, self.right);
        let layout = (w, h, u, self.panel_alpha, accent);
        let count = entries.len().saturating_sub(self.first).min(self.visible);
        // Only plain list navigation can reuse pixels. The scrollbar is outside
        // the card bounds and is always rendered at its new position.
        let plain =
            menu.is_none() && help.is_none() && status.is_none() && !entries.is_empty() && l >= u;
        let previous = previous.filter(|old| plain && old.layout == layout);
        let cached_row = |i: usize| {
            let old = previous?;
            let row = i.checked_sub(old.first)?;
            (row < old.count && (i == selected) == (i == old.selected)).then_some(row)
        };
        let mut render = |matte: [u8; 3]| {
            let mut frame = vec![matte[0]; (w * h * 3) as usize];
            let muted = [166, 167, 179];
            let mut title_end = r;
            if entries.len() > self.visible {
                let total = entries.len();
                let count = format!("{}/{}", selected + 1, total);
                let size = u * 4 / 5;
                let scale = (size / 8).max(1);
                if let Some(f) = font.as_mut() {
                    f.set_pixel_size(size);
                }
                let x = r.saturating_sub(overlay_text_width(&mut font, &count, scale));
                if x >= l {
                    title_end = x.saturating_sub(u / 2);
                    draw_overlay_text(
                        font.as_deref_mut(),
                        &mut frame,
                        w,
                        h,
                        x,
                        u + (u - size) / 2,
                        scale,
                        &count,
                        muted,
                        255,
                    );
                }
                let height = self.pitch * self.visible as u32 - u / 3;
                let track = RoundedRect {
                    x: f64::from(r + (w - r).min(u) / 2) - 1.5,
                    y: self.top as f64,
                    width: 3.0,
                    height: height as f64,
                    radius: 1.5,
                };
                let thumb = (height * self.visible as u32 / total as u32).max(u);
                let offset = (height - thumb) * self.first as u32 / (total - self.visible) as u32;
                fill_rounded_rect(&mut frame, w, h, track, muted, 42);
                fill_rounded_rect(
                    &mut frame,
                    w,
                    h,
                    RoundedRect {
                        y: track.y + offset as f64,
                        height: thumb as f64,
                        ..track
                    },
                    accent,
                    220,
                );
            }
            let mut label =
                |buf: &mut [u8], x: u32, y: u32, end: u32, size: u32, text: &str, color| {
                    if x >= end {
                        return;
                    }
                    if let Some(f) = font.as_mut() {
                        f.set_pixel_size(size);
                    }
                    let scale = (size / 8).max(1);
                    let fitted = fit_overlay_text(&mut font, text, scale, end - x);
                    let x = if entries.is_empty() {
                        x + (end - x).saturating_sub(overlay_text_width(&mut font, &fitted, scale))
                            / 2
                    } else {
                        x
                    };
                    draw_overlay_text(
                        font.as_deref_mut(),
                        buf,
                        w,
                        h,
                        x,
                        y,
                        scale,
                        &fitted,
                        color,
                        255,
                    );
                };
            if entries.is_empty() {
                label(
                    &mut frame,
                    l,
                    (h / 2).saturating_sub(3 * u / 2),
                    r,
                    u * 5 / 4,
                    "Drop files or URLs to play",
                    TEXT_COLOR,
                );
                label(
                    &mut frame,
                    l,
                    h / 2 + u / 2,
                    r,
                    u,
                    "Enter to choose a file · q to quit",
                    muted,
                );
            } else {
                label(
                    &mut frame,
                    l,
                    u,
                    title_end,
                    u,
                    "Recently watched",
                    TEXT_COLOR,
                );
                for (i, e) in entries
                    .iter()
                    .enumerate()
                    .skip(self.first)
                    .take(self.visible)
                {
                    if cached_row(i).is_some() {
                        continue;
                    }
                    let y = self.top + (i - self.first) as u32 * self.pitch;
                    let active = i == selected;
                    self.fill_card(
                        &mut frame,
                        y,
                        matte,
                        if active {
                            std::array::from_fn(|i| {
                                ((u16::from(PANEL_COLOR[i]) * 4 + u16::from(accent[i])) / 5) as u8
                            })
                        } else {
                            PANEL_COLOR
                        },
                    );
                    let x = l + u;
                    let tw = if r - l > 19 * u { u * 6 } else { 0 };
                    let th = tw * 9 / 16;
                    let ty = y + u / 2;
                    if tw > 0 && x + tw <= w && ty + th <= h {
                        fill_solid_rect(&mut frame, w, h, x, ty, tw, th, TRACK_COLOR, 100);
                        if e.image.len() == WIDTH * HEIGHT * 3 {
                            let columns: Vec<_> =
                                (0..tw).map(|dx| sample_axis(dx, tw, WIDTH)).collect();
                            for dy in 0..th {
                                let row = sample_axis(dy, th, HEIGHT);
                                let start = (((ty + dy) * w + x) * 3) as usize;
                                for (dst, &col) in frame[start..].chunks_exact_mut(3).zip(&columns)
                                {
                                    dst.copy_from_slice(&thumbnail_pixel(&e.image, col, row));
                                }
                            }
                        }
                        if let Some(d) = e.duration.filter(|d| *d > 0) {
                            fill_solid_rect(&mut frame, w, h, x, ty + th, tw, 3, TRACK_COLOR, 255);
                            fill_solid_rect(
                                &mut frame,
                                w,
                                h,
                                x,
                                ty + th,
                                if e.watched {
                                    tw
                                } else {
                                    (e.position.min(d).saturating_mul(tw as u64) / d) as u32
                                },
                                3,
                                accent,
                                255,
                            );
                        }
                    }
                    let tx = x + tw + u / 2;
                    let title = e.path.file_name().unwrap_or_default().to_string_lossy();
                    label(
                        &mut frame,
                        tx,
                        y + u,
                        r.saturating_sub(u / 2),
                        u,
                        &title,
                        TEXT_COLOR,
                    );
                    let age = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs()
                        .saturating_sub(e.timestamp);
                    let ago = match age {
                        0..60 => "Just now".into(),
                        60..3600 => format!("{}m ago", age / 60),
                        3600..86400 => format!("{}h ago", age / 3600),
                        _ => format!("{}d ago", age / 86400),
                    };
                    let time = |s| format_timestamp(Duration::from_secs(s));
                    let progress = if e.watched {
                        "Watched".into()
                    } else if let Some(d) = e.duration {
                        format!("{} / {}", time(e.position), time(d))
                    } else {
                        time(e.position)
                    };
                    label(
                        &mut frame,
                        tx,
                        y + 5 * u / 2,
                        r.saturating_sub(u / 2),
                        u * 4 / 5,
                        &format!("{progress}    ·    {ago}"),
                        muted,
                    );
                }
            }
            if let Some(message) = status {
                label(
                    &mut frame,
                    l,
                    h.saturating_sub(3 * u / 2),
                    r,
                    u * 4 / 5,
                    message,
                    accent,
                );
            }
            if let Some((offset, blur)) = help.as_mut() {
                super::help_overlay::draw_recently_watched_help(
                    font.as_deref_mut(),
                    &mut frame,
                    c,
                    offset,
                    OverlayPalette {
                        accent,
                        panel_alpha: self.panel_alpha,
                        blur_radius: u32::from(*blur),
                    },
                );
            }
            if let Some(state) = menu {
                let palette =
                    OverlayPalette::new(accent, state.panel_opacity, state.background_blur);
                draw_options_menu(
                    font.as_deref_mut(),
                    &mut frame,
                    c,
                    state,
                    palette.panel_alpha,
                    palette.blur_radius,
                    &mut Default::default(),
                );
            }
            frame
        };
        // The shared text and acrylic renderers composite into RGB. Rendering over
        // black and white gives the exact remaining background contribution,
        // including antialiased glyphs, rounded edges and the blurred Settings panel.
        let black = render([0; 3]);
        let white = render([255; 3]);
        let mut pixels = vec![0; (w * h * 4) as usize];
        for y in 0..h {
            let start = (y * w) as usize;
            let convert = |dst: &mut [u8], x: u32| {
                let from = start + x as usize;
                let range = from * 3..from * 3 + dst.len() / 4 * 3;
                unmatte(dst, &black[range.clone()], &white[range]);
            };
            let line = &mut pixels[start * 4..(start + w as usize) * 4];
            if !plain {
                convert(line, 0);
                continue;
            }
            if y >= self.top + self.pitch * count as u32 {
                break;
            }
            // Outside the cards only the thin scrollbar can change.
            if y >= self.top && entries.len() > self.visible {
                convert(&mut line[(r * 4) as usize..((r + u) * 4) as usize], r);
            }
            let card = &mut line[(l * 4) as usize..(r * 4) as usize];
            if y >= self.top
                && let Some(old) = previous
            {
                let relative = y - self.top;
                if let Some(row) = cached_row(self.first + (relative / self.pitch) as usize) {
                    let source_y = self.top + row as u32 * self.pitch + relative % self.pitch;
                    let begin = ((source_y * w + l) * 4) as usize;
                    card.copy_from_slice(&old.pixels[begin..begin + card.len()]);
                    continue;
                }
            }
            convert(card, l);
        }
        ListFrame {
            pixels,
            layout,
            first: self.first,
            selected,
            count,
        }
    }
}

fn unmatte(dst: &mut [u8], black: &[u8], white: &[u8]) {
    for ((pixel, dark), light) in dst
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(black.as_chunks::<3>().0)
        .zip(white.as_chunks::<3>().0)
    {
        let alpha = 255 - light[0].saturating_sub(dark[0]);
        let rgb = match alpha {
            0 => [0; 3],
            255 => *dark,
            _ => dark.map(|v| ((u16::from(v) * 255) / u16::from(alpha)).min(255) as u8),
        };
        *pixel = [rgb[0], rgb[1], rgb[2], alpha];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn thumbnail_downsampling_blends_neighboring_pixels() {
        let mut image = vec![0; WIDTH * HEIGHT * 3];
        image[..3].copy_from_slice(&[255, 128, 64]);
        let col = sample_axis(0, 128, WIDTH);
        let row = sample_axis(0, 72, HEIGHT);
        assert_eq!(thumbnail_pixel(&image, col, row), [64, 32, 16]);
    }

    #[test]
    fn selected_card_keeps_left_margin_transparent() {
        let screen = RecentlyWatched::new(
            OverlayRenderContext {
                width: 640,
                height: 380,
                terminal_cols: 80,
                terminal_rows: 24,
                scale_percent: 100,
            },
            0,
            0,
            1,
            70,
        );
        let entry = Entry {
            path: "test.mp4".into(),
            position: 0,
            duration: None,
            watched: false,
            timestamp: 0,
            image: vec![],
        };
        let pixels = screen
            .draw(None, &[entry], 0, [255, 0, 0], None, None, None, None)
            .pixels;
        let bottom = screen.top + screen.pitch - screen.unit / 3;
        for y in screen.top..bottom {
            assert!((0..screen.left).all(|x| pixels[((y * 640 + x) * 4 + 3) as usize] == 0));
        }
    }
    #[test]
    fn scrolling_matches_fresh_render_in_both_directions() {
        let context = OverlayRenderContext {
            width: 480,
            height: 380,
            terminal_cols: 60,
            terminal_rows: 24,
            scale_percent: 100,
        };
        let entries: Vec<_> = (0..12)
            .map(|i| Entry {
                path: format!("Video {i}").into(),
                position: i,
                duration: Some(20),
                watched: false,
                timestamp: 0,
                image: vec![i as u8; WIDTH * HEIGHT * 3],
            })
            .collect();
        let mut previous = None;
        let mut first = 0;
        for selected in [0, 1, 3, 4, 8, 7, 5, 0] {
            let screen = RecentlyWatched::new(context, first, selected, entries.len(), 70);
            first = screen.first;
            let draw = |cached| {
                screen.draw(
                    None,
                    &entries,
                    selected,
                    [90, 20, 180],
                    None,
                    None,
                    None,
                    cached,
                )
            };
            let result = draw(previous.as_ref());
            assert!(result.pixels == draw(None).pixels, "selection {selected}");
            previous = Some(result);
        }
    }

    #[test]
    fn viewport_fills_after_deletion_or_resize() {
        let context = OverlayRenderContext {
            width: 800,
            height: 480,
            terminal_cols: 80,
            terminal_rows: 24,
            scale_percent: 100,
        };
        let screen = RecentlyWatched::new(context, 41, 42, 43, 70);
        assert_eq!(screen.first + screen.visible, 43);
        assert_eq!(
            RecentlyWatched::new(context, screen.first, 1, 2, 70).first,
            0
        );
    }
    #[test]
    fn selection_remains_visible_after_resize() {
        for (width, height) in [(1, 1), (190, 110), (640, 380), (1920, 1080)] {
            let context = OverlayRenderContext {
                width,
                height,
                terminal_cols: 80,
                terminal_rows: 24,
                scale_percent: 100,
            };
            let screen = RecentlyWatched::new(context, 0, 49, 50, 70);
            assert!((screen.first..screen.first + screen.visible).contains(&49));
            assert_eq!(
                RecentlyWatched::new(context, screen.first, 0, 50, 70).first,
                0
            );
            assert_eq!(
                screen
                    .draw(None, &[], 0, [255, 0, 0], None, None, None, None)
                    .pixels
                    .len(),
                (width * height * 4) as usize
            );
        }
    }
}
