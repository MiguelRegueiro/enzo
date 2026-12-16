//! Playback orchestration and its internal component boundaries.
//!
//! `startup` assembles a session, `session` owns its lifecycle and tick order,
//! and `interaction` translates terminal intent into state changes. The
//! remaining modules own one policy or resource family each.

mod carryover;
mod engine;
mod interaction;
mod layout;
mod metadata;
mod options;
mod pointer;
mod recently_watched;
mod resume_selection;
mod seek;
mod session;
mod startup;
mod subtitles;
mod tracks;
mod ui;
mod view;

pub(crate) use startup::run;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PlaybackOptions {
    pub(crate) resume_enabled: bool,
    pub(crate) autoplay_next: bool,
    pub(crate) volume_max: u16,
    pub(crate) accent_color: [u8; 3],
    pub(crate) custom_accent_color: Option<[u8; 3]>,
    pub(crate) ui_scale: u8,
    pub(crate) panel_opacity: u8,
    pub(crate) background_blur: u8,
    pub(crate) hardware_acceleration: crate::config::Acceleration,
    pub(crate) playback_controls_autohide: u16,
    pub(crate) custom_playback_controls_autohide: Option<u16>,
    pub(crate) config_path: Option<std::path::PathBuf>,
    pub(crate) force_media_title: Option<std::sync::Arc<str>>,
}
