use std::sync::Arc;

use anyhow::{Context, Result};

use crate::{
    cli::Options, font::FontSystem, playback, playback::run_media_drop_launcher,
    resume::ResumeTracker, terminal::TerminalGuard,
};

use super::{
    shutdown_signal::install_shutdown_handlers,
    terminal_preflight::{prepare_tmux_passthrough, require_supported_terminal},
};

pub(super) fn execute(options: Options) -> Result<()> {
    if options.clear_resume {
        crate::resume::history::clear_legacy()?;
        let removed = ResumeTracker::clear_all().context("failed to clear saved playback state")?;
        println!("Cleared watch history, thumbnails and {removed} saved playback state file(s).");
        return Ok(());
    }
    install_shutdown_handlers().context("failed to install shutdown handlers")?;
    let font_system = FontSystem::discover();
    require_supported_terminal(options.force)?;
    prepare_tmux_passthrough();

    let playback_options = playback::PlaybackOptions {
        resume_enabled: options.resume_enabled,
        autoplay_next: options.autoplay_next,
        volume_max: options.volume_max,
        accent_color: options.accent_color,
        custom_accent_color: options.custom_accent_color,
        ui_scale: options.ui_scale,
        panel_opacity: options.panel_opacity,
        background_blur: options.background_blur,
        hardware_acceleration: options.hardware_acceleration,
        playback_controls_autohide: options.playback_controls_autohide,
        custom_playback_controls_autohide: options.custom_playback_controls_autohide,
        config_path: options.config_path,
        force_media_title: options
            .force_media_title
            .filter(|title| !title.is_empty())
            .map(Arc::from),
    };

    if let Some(path) = options.path {
        let _terminal = TerminalGuard::enter()?;
        playback::play(
            path,
            options.sub_file.as_deref(),
            playback_options,
            &font_system,
        )
    } else {
        run_media_drop_launcher(options.sub_file.as_deref(), playback_options, &font_system)
    }
}
