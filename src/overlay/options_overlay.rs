//! Compact options panel with shared drawing and hit-test geometry.

use crate::{
    config::{MAX_VOLUME_MAX, MIN_VOLUME_MAX},
    font::FontRenderer,
};

use super::{
    acrylic::{AcrylicScratch, fill_acrylic_rounded_rect},
    geometry::{bitmap_scale_for_text_size, text_size},
    raster::{
        Circle, RoundedRect, fill_circle, fill_rounded_rect, fill_solid_rect, stroke_rounded_rect,
    },
    state::{HitboxRect, OverlayHitPoint, OverlayRenderContext},
    style::{PANEL_COLOR, SHADOW_COLOR, TEXT_COLOR, TRACK_COLOR},
    text::{draw_overlay_text, fit_overlay_text, overlay_text_width},
};

#[derive(Clone, Debug)]
pub(crate) struct OptionsMenuState {
    pub(crate) preferences: crate::config::PlaybackPreferences,
    pub(crate) name: &'static str,
    pub(crate) position: usize,
    pub(crate) count: usize,
    pub(crate) color: [u8; 3],
    pub(crate) editor: Option<HexInputState>,
    pub(crate) selected_setting: OptionsSetting,
    pub(crate) ui_scale: u8,
    pub(crate) panel_opacity: u8,
    pub(crate) background_blur: u8,
    pub(crate) hardware_acceleration: crate::config::Acceleration,
    pub(crate) playback_controls_autohide: u16,
    pub(crate) seconds_editor: Option<SecondsInputState>,
    pub(crate) error: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OptionsSetting {
    AccentColor,
    PanelOpacity,
    BackgroundBlur,
    AutoplayNext,
    WhenPlaybackEnds,
    VolumeMax,
    PlaybackControlsAutohide,
    UiScale,
    Acceleration,
}

use OptionsSetting::*;
const SECTIONS: &[(&str, &[OptionsSetting])] = &[
    (
        "Appearance",
        &[AccentColor, PanelOpacity, BackgroundBlur, UiScale],
    ),
    (
        "Playback",
        &[
            AutoplayNext,
            WhenPlaybackEnds,
            VolumeMax,
            PlaybackControlsAutohide,
        ],
    ),
    ("Rendering", &[Acceleration]),
];

impl OptionsMenuState {
    fn overridden(&self, setting: OptionsSetting) -> bool {
        match setting {
            AutoplayNext => self.preferences.autoplay_overridden,
            WhenPlaybackEnds => self.preferences.end_overridden,
            VolumeMax => self.preferences.volume_overridden,
            _ => false,
        }
    }
}

impl OptionsSetting {
    fn section(self) -> usize {
        SECTIONS
            .iter()
            .position(|(_, items)| items.contains(&self))
            .unwrap()
    }
    pub(crate) fn navigate(self, direction: i32) -> Self {
        let items = SECTIONS[self.section()].1;
        let index = items.iter().position(|item| *item == self).unwrap();
        items[(index as i32 + direction).rem_euclid(items.len() as i32) as usize]
    }
    pub(crate) fn change_section(self, direction: i32) -> Self {
        let index = (self.section() as i32 + direction).rem_euclid(SECTIONS.len() as i32) as usize;
        SECTIONS[index].1[0]
    }
}

#[derive(Clone, Debug)]
pub(crate) struct HexInputState {
    pub(crate) text: String,
    pub(crate) cursor: usize,
    pub(crate) focused: bool,
    pub(crate) selected: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct SecondsInputState {
    pub(crate) text: String,
    pub(crate) focused: bool,
    pub(crate) selected: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OptionsAction {
    Section(i32),
    ToggleAutoplay,
    CyclePlaybackEnd(i32),
    AdjustVolumeMax(i32),
    SetVolumeMax(u16),
    CycleAccent(i32),
    AdjustOpacity(i32),
    SetOpacity(u8),
    AdjustBlur(i32),
    SetBlur(u8),
    CycleAutohide(i32),
    AdjustUiScale(i32),
    CycleAcceleration(i32),
    SecondsCursor,
    Cursor(usize),
    Close,
}

struct OptionsGeometry {
    section: usize,
    first: usize,
    visible: usize,
    control_width: u32,
    panel: HitboxRect,
    pad: u32,
    pitch: u32,
    text_height: u32,
    scale: u32,
}

const SELECTED_FIELD_STROKE_WIDTH: f64 = 1.5;

impl OptionsGeometry {
    fn line(&self, index: u32) -> HitboxRect {
        let bottom = self
            .panel
            .bottom
            .saturating_sub(self.pad)
            .max(self.panel.top);
        let top = (self.panel.top + self.pad + index * self.pitch).min(bottom);
        HitboxRect {
            left: self.panel.left + self.pad * 2,
            right: self.panel.right.saturating_sub(self.pad * 2),
            top,
            bottom: (top + self.pitch).min(bottom),
        }
    }

    fn tab(&self, index: usize) -> HitboxRect {
        let line = self.line(1);
        let w = line.right.saturating_sub(line.left);
        let edge = |i: usize| line.left + w * i as u32 / SECTIONS.len() as u32;
        HitboxRect {
            left: edge(index),
            right: edge(index + 1),
            ..line
        }
    }
    fn items(&self) -> &'static [OptionsSetting] {
        &SECTIONS[self.section].1[self.first..self.first + self.visible]
    }
    fn row(&self, setting: OptionsSetting) -> HitboxRect {
        let index = self
            .items()
            .iter()
            .position(|item| *item == setting)
            .unwrap();
        let mut line = self.line(2 + index as u32);
        line.left = line.right.saturating_sub(self.control_width);
        line
    }
    fn arrow(&self, setting: OptionsSetting, direction: i32) -> HitboxRect {
        let row = self.row(setting);
        let size = (self.text_height + self.pad)
            .min(row.right.saturating_sub(row.left) / 3)
            .min(row.bottom.saturating_sub(row.top));
        let top = row.top + row.bottom.saturating_sub(row.top).saturating_sub(size) / 2;
        let bottom = top + size;
        if direction < 0 {
            HitboxRect {
                right: row.left + size,
                top,
                bottom,
                ..row
            }
        } else {
            HitboxRect {
                left: row.right.saturating_sub(size),
                top,
                bottom,
                ..row
            }
        }
    }

    fn editor_rect(&self, name: &str, font: &mut Option<&mut FontRenderer>) -> HitboxRect {
        let row = self.row(AccentColor);
        let right = self.arrow(AccentColor, 1).left.saturating_sub(self.pad / 2);
        let minimum_left = self.arrow(AccentColor, -1).right
            + self.text_height
            + self.pad * 3
            + overlay_text_width(font, name, self.scale);
        HitboxRect {
            left: right
                .saturating_sub(overlay_text_width(font, "#RRGGBB", self.scale) + self.pad * 2)
                .max(minimum_left),
            right,
            ..row
        }
    }

    fn seconds_editor_rect(&self, font: &mut Option<&mut FontRenderer>) -> HitboxRect {
        let right = self
            .arrow(PlaybackControlsAutohide, 1)
            .left
            .saturating_sub(self.pad / 2);
        let left = right
            .saturating_sub(overlay_text_width(font, "9999s", self.scale) + self.pad * 2)
            .max(
                self.arrow(PlaybackControlsAutohide, -1)
                    .right
                    .saturating_add(self.pad * 2)
                    .saturating_add(overlay_text_width(font, "Custom", self.scale))
                    .saturating_add(self.pad),
            );
        HitboxRect {
            left,
            right,
            top: self.arrow(PlaybackControlsAutohide, -1).top,
            bottom: self.arrow(PlaybackControlsAutohide, -1).bottom,
        }
    }

    fn focus_rect(&self, setting: OptionsSetting) -> HitboxRect {
        let row = self.row(setting);
        let inset = self.pad / 2;
        let scrollbar_gap = if self.visible < SECTIONS[self.section].1.len() {
            inset
        } else {
            0
        };
        HitboxRect {
            left: self.panel.left + self.pad,
            right: self.panel.right.saturating_sub(self.pad + scrollbar_gap),
            top: row.top + inset,
            bottom: row.bottom.saturating_sub(inset),
        }
    }
}

fn geometry(
    context: OverlayRenderContext,
    state: &OptionsMenuState,
    font: &mut Option<&mut FontRenderer>,
) -> OptionsGeometry {
    let section = state.selected_setting.section();
    let items = SECTIONS[section].1;
    let selected = items
        .iter()
        .position(|item| *item == state.selected_setting)
        .unwrap();
    let available_height = context.height.saturating_sub(8);
    let available_width = context.width.saturating_sub(8);
    let header = 2 + u32::from(state.error.is_some());
    let mut size = text_size(context.width, context.height, context.scale_percent);
    let (scale, text_height, pad, pitch, width, control_width) = loop {
        let scale = bitmap_scale_for_text_size(size);
        let text_height = font
            .as_deref_mut()
            .and_then(|font| font.set_pixel_size(size).then(|| font.line_height()))
            .unwrap_or(7 * scale);
        let pad = (size / 2).max(2);
        let pitch = text_height + pad * 3;
        let control_width = (size * 15)
            .max(overlay_text_width(font, "Custom#ffffff", scale) + text_height * 3 + pad * 8);
        let label_width = overlay_text_width(font, "Maximum volume  1000%", scale)
            .max(overlay_text_width(font, "Hardware acceleration", scale))
            .max(overlay_text_width(font, "Background blur  24px", scale));
        let width = (size * 29).max(label_width + control_width + pad * 6);
        if size == 1
            || (width <= available_width && pitch * (header + 1) + pad * 2 <= available_height)
        {
            break (
                scale,
                text_height,
                pad,
                pitch,
                width.min(available_width),
                control_width,
            );
        }
        size -= 1;
    };
    let capacity =
        ((available_height.saturating_sub(pad * 2) / pitch).saturating_sub(header) as usize).max(1);
    let visible = capacity.min(items.len());
    let first = selected
        .saturating_sub(visible / 2)
        .min(items.len() - visible);
    let height = ((header + visible as u32) * pitch + pad * 2).min(available_height);
    let left = context.width.saturating_sub(width) / 2;
    // Keep the tabs under the pointer when the new section has fewer rows.
    let longest = SECTIONS
        .iter()
        .map(|(_, items)| items.len())
        .max()
        .unwrap_or(1);
    let full_height = (header + capacity.min(longest) as u32) * pitch + pad * 2;
    let top = context.height.saturating_sub(full_height) / 2;
    OptionsGeometry {
        section,
        first,
        visible,
        control_width,
        panel: HitboxRect {
            left,
            top,
            right: left + width,
            bottom: top + height,
        },
        pad,
        pitch,
        text_height,
        scale,
    }
}

fn contains(rect: HitboxRect, point: OverlayHitPoint) -> bool {
    point.x >= rect.left && point.x < rect.right && point.y >= rect.top && point.y < rect.bottom
}

pub(super) fn options_action(
    context: OverlayRenderContext,
    state: &OptionsMenuState,
    point: OverlayHitPoint,
    mut font: Option<&mut FontRenderer>,
) -> Option<OptionsAction> {
    let geometry = geometry(context, state, &mut font);
    if !contains(geometry.panel, point) {
        return Some(OptionsAction::Close);
    }
    for index in 0..SECTIONS.len() {
        if index != geometry.section && contains(geometry.tab(index), point) {
            return Some(OptionsAction::Section(
                index as i32 - geometry.section as i32,
            ));
        }
    }
    let setting = *geometry
        .items()
        .iter()
        .find(|&&item| contains(geometry.row(item), point))?;
    if state.overridden(setting) {
        return None;
    }
    if setting == AutoplayNext {
        return Some(OptionsAction::ToggleAutoplay);
    }
    for direction in [-1, 1] {
        if contains(geometry.arrow(setting, direction), point) {
            return Some(match setting {
                AutoplayNext => unreachable!(),
                WhenPlaybackEnds => OptionsAction::CyclePlaybackEnd(direction),
                VolumeMax => OptionsAction::AdjustVolumeMax(direction),
                AccentColor => OptionsAction::CycleAccent(direction),
                PanelOpacity => OptionsAction::AdjustOpacity(direction),
                BackgroundBlur => OptionsAction::AdjustBlur(direction),
                PlaybackControlsAutohide => OptionsAction::CycleAutohide(direction),
                UiScale => OptionsAction::AdjustUiScale(direction),
                Acceleration => OptionsAction::CycleAcceleration(direction),
            });
        }
    }
    let track = value_track(&geometry, setting);
    if contains(track, point) {
        let offset = point.x - track.left;
        let value = |max| (offset * max / (track.right - track.left)) as u8;
        match setting {
            VolumeMax => {
                let width = (track.right - track.left).saturating_sub(1).max(1);
                let range = u32::from(MAX_VOLUME_MAX - MIN_VOLUME_MAX);
                let value = (offset * range + width / 2) / width;
                return Some(OptionsAction::SetVolumeMax(MIN_VOLUME_MAX + value as u16));
            }
            PanelOpacity => return Some(OptionsAction::SetOpacity(value(100))),
            BackgroundBlur => return Some(OptionsAction::SetBlur(value(24))),
            PlaybackControlsAutohide if state.seconds_editor.is_some() => {
                return Some(OptionsAction::SecondsCursor);
            }
            _ => {}
        }
    }
    if setting == AccentColor
        && let Some(editor) = &state.editor
    {
        let row = geometry.editor_rect(state.name, &mut font);
        if contains(row, point) {
            let x = point.x.saturating_sub(row.left);
            for index in 1..editor.text.len() {
                let left = overlay_text_width(&mut font, &editor.text[..index], geometry.scale);
                let right =
                    overlay_text_width(&mut font, &editor.text[..index + 1], geometry.scale);
                if x < (left + right) / 2 {
                    return Some(OptionsAction::Cursor(index));
                }
            }
            return Some(OptionsAction::Cursor(editor.text.len()));
        }
    }
    None
}

fn value_track(geometry: &OptionsGeometry, row_index: OptionsSetting) -> HitboxRect {
    let row = geometry.row(row_index);
    HitboxRect {
        left: geometry
            .arrow(row_index, -1)
            .right
            .saturating_add(geometry.pad),
        right: geometry
            .arrow(row_index, 1)
            .left
            .saturating_sub(geometry.pad),
        ..row
    }
}

const SLIDER_HANDLE_RADIUS: f64 = 6.0;
const SLIDER_HANDLE_EDGE_INSET: u32 = 3;
const SLIDER_HANDLE_SHADOW_RADIUS: f64 = 7.0;
const SLIDER_HANDLE_SHADOW_ALPHA: u8 = 72;

fn slider_handle_x(track: HitboxRect, value: u16, maximum: u16) -> u32 {
    let width = track.right.saturating_sub(track.left);
    let inset = SLIDER_HANDLE_EDGE_INSET.min(width / 2);
    let left = track.left.saturating_add(inset);
    let right = track.right.saturating_sub(inset);
    left + right.saturating_sub(left) * u32::from(value) / u32::from(maximum.max(1))
}

fn rounded(rect: HitboxRect) -> RoundedRect {
    RoundedRect {
        x: f64::from(rect.left),
        y: f64::from(rect.top),
        width: f64::from(rect.right.saturating_sub(rect.left)),
        height: f64::from(rect.bottom.saturating_sub(rect.top)),
        radius: 5.0,
    }
}

pub(super) fn draw_options_menu(
    mut font: Option<&mut FontRenderer>,
    frame: &mut [u8],
    context: OverlayRenderContext,
    state: &OptionsMenuState,
    panel_alpha: u8,
    blur_radius: u32,
    acrylic: &mut AcrylicScratch,
) {
    let geometry = geometry(context, state, &mut font);
    let width = context.width;
    let height = context.height;
    fill_acrylic_rounded_rect(
        frame,
        width,
        height,
        RoundedRect {
            radius: f64::from(geometry.pad),
            ..rounded(geometry.panel)
        },
        PANEL_COLOR,
        panel_alpha,
        blur_radius,
        acrylic,
    );
    let autohide_label = "Controls auto-hide";
    let autohide_value = state.seconds_editor.as_ref().map_or_else(
        || {
            if autohide_choice(state.playback_controls_autohide) == 4 {
                format!("Custom {}s", state.playback_controls_autohide)
            } else {
                autohide_name(state.playback_controls_autohide).to_owned()
            }
        },
        |_| "Custom".to_owned(),
    );
    let scale_value = format!("{}%", state.ui_scale);
    let mut label = |frame: &mut [u8], rect: HitboxRect, text: &str, color, alpha, center: bool| {
        let w = rect.right.saturating_sub(rect.left);
        let fitted = fit_overlay_text(&mut font, text, geometry.scale, w);
        let x = if center {
            rect.left + w.saturating_sub(overlay_text_width(&mut font, &fitted, geometry.scale)) / 2
        } else {
            rect.left
        };
        let y = rect.top + (geometry.pitch - geometry.text_height) / 2;
        draw_overlay_text(
            font.as_deref_mut(),
            frame,
            width,
            height,
            x,
            y,
            geometry.scale,
            &fitted,
            color,
            alpha,
        );
    };
    label(frame, geometry.line(0), "Settings", TEXT_COLOR, 255, false);
    if let Some(error) = &state.error {
        label(
            frame,
            geometry.line(2 + geometry.visible as u32),
            error,
            TEXT_COLOR,
            255,
            false,
        );
    }
    for (i, (name, _)) in SECTIONS.iter().enumerate() {
        let tab = geometry.tab(i);
        let active = i == geometry.section;
        label(
            frame,
            tab,
            name,
            if active { state.color } else { TEXT_COLOR },
            if active { 255 } else { 180 },
            true,
        );
        fill_solid_rect(
            frame,
            width,
            height,
            tab.left,
            tab.bottom.saturating_sub(2),
            tab.right.saturating_sub(tab.left),
            2,
            if active { state.color } else { TEXT_COLOR },
            if active { 255 } else { 32 },
        );
    }
    let total = SECTIONS[geometry.section].1.len() as u32;
    let visible = geometry.visible as u32;
    if visible < total {
        let h = visible * geometry.pitch;
        let x = geometry.panel.right.saturating_sub(geometry.pad);
        let y = geometry.line(2).top;
        fill_solid_rect(frame, width, height, x, y, 3, h, TEXT_COLOR, 40);
        fill_solid_rect(
            frame,
            width,
            height,
            x,
            y + h * geometry.first as u32 / total,
            3,
            h * visible / total,
            state.color,
            220,
        );
    }
    let focus = geometry.focus_rect(state.selected_setting);
    fill_rounded_rect(frame, width, height, rounded(focus), TEXT_COLOR, 22);
    for &setting in geometry.items() {
        let row = geometry.row(setting);
        if row.bottom.saturating_sub(row.top) < geometry.text_height {
            continue;
        }
        let (title, detail, text) = match setting {
            AccentColor => (
                "Accent color",
                Some(format!("{}/{}", state.position, state.count)),
                state.name,
            ),
            PanelOpacity => (
                "Panel opacity",
                Some(format!("{}%", state.panel_opacity)),
                "",
            ),
            BackgroundBlur => (
                "Background blur",
                Some(format!("{}px", state.background_blur)),
                "",
            ),
            AutoplayNext => ("Autoplay next video", None, ""),
            WhenPlaybackEnds => (
                "When playback ends",
                None,
                state.preferences.on_playback_end.label(),
            ),
            VolumeMax => (
                "Maximum volume",
                Some(format!("{}%", state.preferences.volume_max)),
                "",
            ),
            PlaybackControlsAutohide => (autohide_label, None, autohide_value.as_str()),
            UiScale => ("UI scale", None, scale_value.as_str()),
            Acceleration => (
                "Hardware acceleration",
                None,
                state.hardware_acceleration.label(),
            ),
        };
        let y = row.top + (geometry.pitch - geometry.text_height) / 2;
        let mut left = geometry.line(0).left;
        for (part, alpha) in [(title, 248), (detail.as_deref().unwrap_or_default(), 170)] {
            if part.is_empty() {
                break;
            }
            let fitted = fit_overlay_text(
                &mut font,
                part,
                geometry.scale,
                row.left.saturating_sub(left + geometry.pad),
            );
            draw_overlay_text(
                font.as_deref_mut(),
                frame,
                width,
                height,
                left,
                y,
                geometry.scale,
                &fitted,
                TEXT_COLOR,
                alpha,
            );
            left += overlay_text_width(&mut font, &fitted, geometry.scale) + geometry.pad;
        }
        let enabled = state.preferences.autoplay_next;
        let status = if enabled { "On" } else { "Off" };
        if state.overridden(setting) {
            let note = if setting == WhenPlaybackEnds {
                format!("{} · CLI override", text)
            } else if setting == AutoplayNext {
                format!("{status}   ·   CLI override")
            } else {
                "CLI override".to_string()
            };
            let note = fit_overlay_text(
                &mut font,
                &note,
                geometry.scale,
                row.right.saturating_sub(row.left),
            );
            let x = row.left
                + row.right.saturating_sub(
                    row.left + overlay_text_width(&mut font, &note, geometry.scale),
                ) / 2;
            draw_overlay_text(
                font.as_deref_mut(),
                frame,
                width,
                height,
                x,
                y,
                geometry.scale,
                &note,
                TEXT_COLOR,
                172,
            );
            continue;
        }
        if setting == AutoplayNext {
            let h = geometry.text_height;
            let mid = row.left + row.right.saturating_sub(row.left) / 2;
            let left = mid.saturating_sub(h * 2);
            let switch = HitboxRect {
                left,
                right: mid,
                top: y,
                bottom: y + h,
            };
            fill_rounded_rect(
                frame,
                width,
                height,
                RoundedRect {
                    radius: f64::from(h) / 2.0,
                    ..rounded(switch)
                },
                if enabled { state.color } else { TRACK_COLOR },
                235,
            );
            let r = f64::from(h) / 2.0;
            fill_circle(
                frame,
                width,
                height,
                Circle {
                    x: f64::from(if enabled { mid.saturating_sub(h) } else { left }) + r,
                    y: f64::from(y) + r,
                    radius: r * 0.76,
                },
                TEXT_COLOR,
                255,
            );
            draw_overlay_text(
                font.as_deref_mut(),
                frame,
                width,
                height,
                mid + geometry.pad,
                y,
                geometry.scale,
                status,
                TEXT_COLOR,
                248,
            );
            continue;
        }
        let mut x = geometry.arrow(setting, -1).right + geometry.pad;
        let right = geometry.arrow(setting, 1).left.saturating_sub(geometry.pad);
        {
            for (direction, symbol) in [(-1, "<"), (1, ">")] {
                let button = geometry.arrow(setting, direction);
                fill_rounded_rect(frame, width, height, rounded(button), TRACK_COLOR, 54);
                let symbol_width = overlay_text_width(&mut font, symbol, geometry.scale);
                let symbol_x = button.left
                    + (button
                        .right
                        .saturating_sub(button.left)
                        .saturating_sub(symbol_width))
                        / 2;
                draw_overlay_text(
                    font.as_deref_mut(),
                    frame,
                    width,
                    height,
                    symbol_x,
                    y,
                    geometry.scale,
                    symbol,
                    TEXT_COLOR,
                    248,
                );
            }
        }
        if setting == AccentColor {
            let swatch = HitboxRect {
                left: x,
                right: (x + geometry.text_height).min(right),
                top: y,
                bottom: y + geometry.text_height,
            };
            let swatch_color = state.editor.as_ref().map_or(state.color, |editor| {
                crate::config::parse_hex_color(&editor.text).unwrap_or([0, 0, 0])
            });
            fill_rounded_rect(frame, width, height, rounded(swatch), swatch_color, 255);
            x += geometry.text_height + geometry.pad;
        }
        if setting != AccentColor
            && !(setting == PlaybackControlsAutohide && state.seconds_editor.is_some())
        {
            x += right.saturating_sub(x + overlay_text_width(&mut font, text, geometry.scale)) / 2;
        }
        let fitted = fit_overlay_text(&mut font, text, geometry.scale, right.saturating_sub(x));
        draw_overlay_text(
            font.as_deref_mut(),
            frame,
            width,
            height,
            x,
            y,
            geometry.scale,
            &fitted,
            TEXT_COLOR,
            248,
        );
        if setting == PlaybackControlsAutohide {
            if let Some(editor) = &state.seconds_editor {
                let field = geometry.seconds_editor_rect(&mut font);
                fill_rounded_rect(frame, width, height, rounded(field), TRACK_COLOR, 60);
                if state.selected_setting == OptionsSetting::PlaybackControlsAutohide {
                    stroke_rounded_rect(
                        frame,
                        width,
                        height,
                        rounded(field),
                        SELECTED_FIELD_STROKE_WIDTH,
                        state.color,
                        220,
                    );
                }
                let value = if editor.text.is_empty() {
                    "1–9999s".to_owned()
                } else {
                    format!("{}s", editor.text)
                };
                let text_left = field.left.saturating_add(geometry.pad);
                let fitted = fit_overlay_text(
                    &mut font,
                    &value,
                    geometry.scale,
                    field.right.saturating_sub(text_left),
                );
                draw_overlay_text(
                    font.as_deref_mut(),
                    frame,
                    width,
                    height,
                    text_left,
                    y,
                    geometry.scale,
                    &fitted,
                    TEXT_COLOR,
                    if editor.text.is_empty() { 115 } else { 248 },
                );
                let cursor_x =
                    text_left + overlay_text_width(&mut font, &editor.text, geometry.scale);
                if editor.focused && cursor_x < field.right {
                    fill_solid_rect(
                        frame,
                        width,
                        height,
                        cursor_x,
                        y,
                        1,
                        geometry.text_height,
                        TEXT_COLOR,
                        255,
                    );
                }
            }
            continue;
        }
        if let Some((value, maximum)) = match setting {
            VolumeMax => Some((
                state.preferences.volume_max - MIN_VOLUME_MAX,
                MAX_VOLUME_MAX - MIN_VOLUME_MAX,
            )),
            PanelOpacity => Some((u16::from(state.panel_opacity), 100)),
            BackgroundBlur => Some((u16::from(state.background_blur), 24)),
            _ => None,
        } {
            let track = value_track(&geometry, setting);
            const SLIDER_HEIGHT: u32 = 5;
            let track_y = y + geometry.text_height.saturating_sub(SLIDER_HEIGHT) / 2;
            fill_rounded_rect(
                frame,
                width,
                height,
                RoundedRect {
                    x: f64::from(track.left),
                    y: f64::from(track_y),
                    width: f64::from(track.right.saturating_sub(track.left)),
                    height: f64::from(SLIDER_HEIGHT),
                    radius: 2.0,
                },
                TRACK_COLOR,
                180,
            );
            let filled = slider_handle_x(track, value, maximum);
            let slider_focused = setting == state.selected_setting;
            fill_rounded_rect(
                frame,
                width,
                height,
                RoundedRect {
                    x: f64::from(track.left),
                    y: f64::from(track_y),
                    width: f64::from(filled.saturating_sub(track.left)),
                    height: f64::from(SLIDER_HEIGHT),
                    radius: 2.0,
                },
                if slider_focused {
                    state.color
                } else {
                    TEXT_COLOR
                },
                if slider_focused { 248 } else { 72 },
            );
            if slider_focused {
                fill_circle(
                    frame,
                    width,
                    height,
                    Circle {
                        x: f64::from(filled),
                        y: f64::from(track_y) + f64::from(SLIDER_HEIGHT) / 2.0 + 0.75,
                        radius: SLIDER_HANDLE_SHADOW_RADIUS,
                    },
                    SHADOW_COLOR,
                    SLIDER_HANDLE_SHADOW_ALPHA,
                );
                fill_circle(
                    frame,
                    width,
                    height,
                    Circle {
                        x: f64::from(filled),
                        y: f64::from(track_y) + f64::from(SLIDER_HEIGHT) / 2.0,
                        radius: SLIDER_HANDLE_RADIUS,
                    },
                    state.color,
                    255,
                );
            }
        }
        if setting == AccentColor
            && let Some(editor) = &state.editor
        {
            let field = HitboxRect {
                top: geometry.arrow(AccentColor, -1).top,
                bottom: geometry.arrow(AccentColor, -1).bottom,
                ..geometry.editor_rect(state.name, &mut font)
            };
            let empty = editor.text.len() == 1;
            let background = HitboxRect {
                left: field.left.saturating_sub(geometry.pad / 2),
                ..field
            };
            fill_rounded_rect(frame, width, height, rounded(background), TRACK_COLOR, 60);
            if state.selected_setting == OptionsSetting::AccentColor {
                stroke_rounded_rect(
                    frame,
                    width,
                    height,
                    rounded(background),
                    SELECTED_FIELD_STROKE_WIDTH,
                    state.color,
                    220,
                );
            }
            let fitted = fit_overlay_text(
                &mut font,
                if empty { "#RRGGBB" } else { &editor.text },
                geometry.scale,
                field
                    .right
                    .saturating_sub(field.left.saturating_add(geometry.pad)),
            );
            let text_left = field.left.saturating_add(geometry.pad);
            draw_overlay_text(
                font.as_deref_mut(),
                frame,
                width,
                height,
                text_left,
                y,
                geometry.scale,
                &fitted,
                TEXT_COLOR,
                if empty { 115 } else { 248 },
            );
            let cursor_x = text_left
                + overlay_text_width(&mut font, &editor.text[..editor.cursor], geometry.scale);
            if (editor.focused || state.selected_setting == OptionsSetting::AccentColor)
                && cursor_x < field.right
            {
                fill_solid_rect(
                    frame,
                    width,
                    height,
                    cursor_x,
                    y,
                    1,
                    geometry.text_height,
                    TEXT_COLOR,
                    255,
                );
            }
        }
    }
}

pub(crate) fn autohide_choice(seconds: u16) -> usize {
    match seconds {
        2 => 0,
        4 => 1,
        8 => 2,
        0 => 3,
        _ => 4,
    }
}

pub(crate) fn autohide_name(seconds: u16) -> &'static str {
    ["2s", "4s", "8s", "Never", "Custom"][autohide_choice(seconds)]
}

#[cfg(test)]
#[path = "tests/options_overlay.rs"]
mod tests;
