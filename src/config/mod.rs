mod acceleration;
pub(crate) use acceleration::Acceleration;
mod config_definition;
mod config_loading;
mod config_saving;

#[allow(unused_imports, reason = "preserve the existing config facade")]
pub(crate) use {
    config_definition::{
        Config, DEFAULT_ACCENT_COLOR, DEFAULT_BACKGROUND_BLUR, DEFAULT_PANEL_OPACITY,
        DEFAULT_PLAYBACK_CONTROLS_AUTOHIDE, DEFAULT_UI_SCALE, MAX_BACKGROUND_BLUR,
        MAX_PLAYBACK_CONTROLS_AUTOHIDE, MAX_UI_SCALE, MAX_VOLUME_MAX, MIN_UI_SCALE, MIN_VOLUME_MAX,
    },
    config_loading::{config_dir, config_path},
};

pub(crate) use config_definition::{PlaybackEnd, parse_hex_color};
pub(crate) use config_saving::{
    save_acceleration, save_accent_color, save_autoplay_next, save_background_blur,
    save_panel_opacity, save_playback_controls_autohide, save_playback_end, save_ui_scale,
    save_volume_max,
};

/// Effective playback settings, including explicit command-line overrides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PlaybackPreferences {
    pub(crate) autoplay_next: bool,
    pub(crate) on_playback_end: PlaybackEnd,
    pub(crate) end_overridden: bool,
    pub(crate) volume_max: u16,
    pub(crate) autoplay_overridden: bool,
    pub(crate) volume_overridden: bool,
}
impl PlaybackPreferences {
    /// None means the playlist advances to its next entry.
    pub(crate) fn end_action(self, next_available: bool) -> Option<PlaybackEnd> {
        (!(self.autoplay_next && next_available)).then_some(self.on_playback_end)
    }

    pub(crate) fn resolve(
        config: &Config,
        autoplay: Option<bool>,
        volume: Option<u16>,
        end: Option<PlaybackEnd>,
    ) -> Self {
        Self {
            autoplay_next: autoplay.unwrap_or(config.autoplay_next),
            on_playback_end: end.unwrap_or(config.on_playback_end),
            end_overridden: end.is_some(),
            volume_max: volume.unwrap_or(config.volume_max),
            autoplay_overridden: autoplay.is_some(),
            volume_overridden: volume.is_some(),
        }
    }
}
