use anyhow::{Result, bail};
use serde::Deserialize;

pub(crate) const MIN_VOLUME_MAX: u16 = 100;
pub(crate) const MAX_VOLUME_MAX: u16 = 1000;
pub(crate) const DEFAULT_ACCENT_COLOR: [u8; 3] = [0x3b, 0x82, 0xf6];
pub(crate) const DEFAULT_UI_SCALE: u8 = 100;
pub(crate) const MIN_UI_SCALE: u8 = 50;
pub(crate) const MAX_UI_SCALE: u8 = 200;
pub(crate) const DEFAULT_PANEL_OPACITY: u8 = 70;
pub(crate) const DEFAULT_BACKGROUND_BLUR: u8 = 12;
pub(crate) const MAX_BACKGROUND_BLUR: u8 = 24;
pub(crate) const DEFAULT_PLAYBACK_CONTROLS_AUTOHIDE: u16 = 2;
pub(crate) const MAX_PLAYBACK_CONTROLS_AUTOHIDE: u16 = 9_999;
const DEFAULT_VOLUME_MAX: u16 = MIN_VOLUME_MAX;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PlaybackEnd {
    #[default]
    Hold,
    RecentlyWatched,
    Exit,
}

impl PlaybackEnd {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Hold => "Stay open",
            Self::RecentlyWatched => "Recently watched",
            Self::Exit => "Exit Enzo",
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Hold => "hold",
            Self::RecentlyWatched => "recently_watched",
            Self::Exit => "exit",
        }
    }

    pub(crate) fn cycle(self, step: i32) -> Self {
        let choices = [Self::Hold, Self::RecentlyWatched, Self::Exit];
        choices[(self as i32 + step).rem_euclid(choices.len() as i32) as usize]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Config {
    pub(crate) volume_max: u16,
    pub(crate) resume: bool,
    pub(crate) autoplay_next: bool,
    pub(crate) on_playback_end: PlaybackEnd,
    pub(crate) accent_color: [u8; 3],
    pub(crate) custom_accent_color: Option<[u8; 3]>,
    pub(crate) ui_scale: u8,
    pub(crate) panel_opacity: u8,
    pub(crate) background_blur: u8,
    pub(crate) hardware_acceleration: crate::config::Acceleration,
    /// Seconds; zero keeps playback controls visible until another action closes them.
    pub(crate) playback_controls_autohide: u16,
    /// Last valid custom auto-hide duration, independent of the active preset.
    pub(crate) custom_playback_controls_autohide: Option<u16>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigFile {
    volume_max: Option<u16>,
    resume: Option<bool>,
    autoplay_next: Option<bool>,
    on_playback_end: Option<PlaybackEnd>,
    accent_color: Option<String>,
    custom_accent_color: Option<String>,
    ui_scale: Option<u8>,
    panel_opacity: Option<u8>,
    background_blur: Option<u8>,
    hardware_acceleration: Option<super::Acceleration>,
    playback_controls_autohide: Option<u16>,
    custom_playback_controls_autohide: Option<u16>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            volume_max: DEFAULT_VOLUME_MAX,
            resume: true,
            autoplay_next: true,
            on_playback_end: Default::default(),
            accent_color: DEFAULT_ACCENT_COLOR,
            custom_accent_color: None,
            ui_scale: DEFAULT_UI_SCALE,
            panel_opacity: DEFAULT_PANEL_OPACITY,
            background_blur: DEFAULT_BACKGROUND_BLUR,
            hardware_acceleration: Default::default(),
            playback_controls_autohide: DEFAULT_PLAYBACK_CONTROLS_AUTOHIDE,
            custom_playback_controls_autohide: None,
        }
    }
}

impl Config {
    pub(super) fn from_str(contents: &str) -> Result<Self> {
        let parsed = toml::from_str::<ConfigFile>(contents)?;
        let volume_max = parsed.volume_max.unwrap_or(DEFAULT_VOLUME_MAX);
        if !(MIN_VOLUME_MAX..=MAX_VOLUME_MAX).contains(&volume_max) {
            bail!("volume_max must be between {MIN_VOLUME_MAX} and {MAX_VOLUME_MAX}");
        }
        let ui_scale = parsed.ui_scale.unwrap_or(DEFAULT_UI_SCALE);
        if !(MIN_UI_SCALE..=MAX_UI_SCALE).contains(&ui_scale) {
            bail!("ui_scale must be between {MIN_UI_SCALE} and {MAX_UI_SCALE}");
        }
        let panel_opacity = parsed.panel_opacity.unwrap_or(DEFAULT_PANEL_OPACITY);
        if panel_opacity > 100 {
            bail!("panel_opacity must be between 0 and 100");
        }
        let background_blur = parsed.background_blur.unwrap_or(DEFAULT_BACKGROUND_BLUR);
        if background_blur > MAX_BACKGROUND_BLUR {
            bail!("background_blur must be between 0 and {MAX_BACKGROUND_BLUR}");
        }
        let playback_controls_autohide = parsed
            .playback_controls_autohide
            .unwrap_or(DEFAULT_PLAYBACK_CONTROLS_AUTOHIDE);
        if playback_controls_autohide > MAX_PLAYBACK_CONTROLS_AUTOHIDE {
            bail!(
                "playback_controls_autohide must be between 0 and {MAX_PLAYBACK_CONTROLS_AUTOHIDE}"
            );
        }
        let custom_playback_controls_autohide = parsed.custom_playback_controls_autohide;
        if custom_playback_controls_autohide
            .is_some_and(|seconds| !(1..=MAX_PLAYBACK_CONTROLS_AUTOHIDE).contains(&seconds))
        {
            bail!(
                "custom_playback_controls_autohide must be between 1 and {MAX_PLAYBACK_CONTROLS_AUTOHIDE}"
            );
        }
        Ok(Self {
            volume_max,
            resume: parsed.resume.unwrap_or(true),
            autoplay_next: parsed.autoplay_next.unwrap_or(true),
            on_playback_end: parsed.on_playback_end.unwrap_or_default(),
            accent_color: parsed
                .accent_color
                .as_deref()
                .map(parse_hex_color)
                .transpose()?
                .unwrap_or(DEFAULT_ACCENT_COLOR),
            custom_accent_color: parsed
                .custom_accent_color
                .as_deref()
                .map(parse_hex_color)
                .transpose()?,
            ui_scale,
            panel_opacity,
            background_blur,
            hardware_acceleration: parsed.hardware_acceleration.unwrap_or_default(),
            playback_controls_autohide,
            custom_playback_controls_autohide,
        })
    }
}

pub(crate) fn parse_hex_color(value: &str) -> Result<[u8; 3]> {
    let bytes = value.as_bytes();
    if bytes.len() != 7 || bytes[0] != b'#' {
        bail!("accent_color must use #RRGGBB format");
    }
    let mut color = [0_u8; 3];
    for (component, pair) in color.iter_mut().zip(bytes[1..].as_chunks::<2>().0) {
        let Some(high) = hex_digit(pair[0]) else {
            bail!("accent_color must use #RRGGBB format");
        };
        let Some(low) = hex_digit(pair[1]) else {
            bail!("accent_color must use #RRGGBB format");
        };
        *component = high * 16 + low;
    }
    Ok(color)
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
#[path = "tests/config_definition.rs"]
mod tests;
