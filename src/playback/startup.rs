use std::{
    io::{self, BufWriter},
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result};

use crate::{
    audio::AudioPlayer,
    font::FontSystem,
    overlay::MediaInfo,
    playlist::{Playlist, PlaylistControls, PlaylistStep, PlaylistView, same_path},
    resume::ResumeTracker,
    subtitle::SubtitleTrack,
    video::probe_video,
};

use super::{
    PlaybackOptions,
    carryover::PlaybackCarryover,
    engine::PlaybackEngine,
    layout::terminal_target_and_canvas,
    metadata::file_info_summary,
    options::OptionsMenu,
    recently_watched,
    resume_selection::{
        restore_subtitle_selection, resume_available, sync_resume_audio, sync_resume_subtitle,
    },
    seek::{PendingSeek, SeekCoordinator},
    session::{PlaybackOutcome, PlaybackSession, PlaybackSessionInit},
    subtitles::{SubtitleCatalog, initial_external_subtitle_paths, load_initial_subtitle_tracks},
    tracks::AudioCatalog,
    ui::{PlaybackUi, resolve_media_title},
    view::PlaybackView,
};

pub(crate) fn run(
    path: Option<PathBuf>,
    sub_file: Option<&Path>,
    mut options: PlaybackOptions,
    font_system: &FontSystem,
) -> Result<()> {
    let path = match path {
        Some(path) => path,
        None => {
            let Some(path) = recently_watched::select_media(&mut options, font_system)? else {
                return Ok(());
            };
            path
        }
    };
    let mut playlist = Playlist::from_opened_path(path);
    let mut carryover = PlaybackCarryover::new(options.preferences.volume_max);
    let mut recover_paths = options.resume_enabled;
    let initial_path = playlist.current().to_path_buf();
    loop {
        let playlist_view = playlist.view();
        let playlist_controls = playlist_view.controls;
        let (entry_sub_file, entry_media_title) = media_overrides_for_entry(
            playlist.current(),
            &initial_path,
            sub_file,
            options.force_media_title.as_deref(),
        );
        let result = play_current(
            playlist.current().to_path_buf(),
            playlist_view,
            carryover,
            entry_sub_file,
            entry_media_title,
            &options,
            font_system,
        )?;
        if recover_paths && result.outcome != PlaybackOutcome::QuitWithoutSaving {
            crate::resume::history::recover_playlist(playlist.paths());
            recover_paths = false;
        }
        carryover = result.carryover;
        options.preferences = result.preferences;
        options.accent_color = result.accent_color;
        options.custom_accent_color = result.custom_accent_color;
        options.ui_scale = result.ui_scale;
        options.panel_opacity = result.panel_opacity;
        options.background_blur = result.background_blur;
        options.hardware_acceleration = result.hardware_acceleration;
        options.playback_controls_autohide = result.playback_controls_autohide;
        options.custom_playback_controls_autohide = result.custom_playback_controls_autohide;
        let next_path = match result.outcome {
            PlaybackOutcome::Completed
                if options
                    .preferences
                    .end_action(playlist_controls.next_available)
                    == Some(crate::config::PlaybackEnd::RecentlyWatched) =>
            {
                recently_watched::select_media(&mut options, font_system)?
            }
            PlaybackOutcome::ReturnToRecentlyWatched => {
                recently_watched::select_media(&mut options, font_system)?
            }
            PlaybackOutcome::OpenFile(path) => Some(path),
            outcome => {
                let Some(change) = next_playlist_change(
                    outcome,
                    playlist_controls,
                    options.preferences.autoplay_next,
                ) else {
                    return Ok(());
                };
                let changed = match change {
                    PlaylistChange::Step(step) => playlist.step(step),
                    PlaylistChange::Select(index) => playlist.select(index),
                };
                if changed.is_none() {
                    return Ok(());
                }
                continue;
            }
        };
        let Some(path) = next_path else {
            return Ok(());
        };
        carryover.volume_max = options.preferences.volume_max;
        carryover.volume_percent = carryover.volume_percent.min(carryover.volume_max);
        playlist = Playlist::from_opened_path(path);
        recover_paths = options.resume_enabled;
    }
}

fn play_current(
    path: PathBuf,
    playlist: PlaylistView,
    carryover: PlaybackCarryover,
    sub_file: Option<&Path>,
    force_media_title: Option<&str>,
    options: &PlaybackOptions,
    font_system: &FontSystem,
) -> Result<super::session::PlaybackSessionResult> {
    let source = probe_video(&path)
        .with_context(|| format!("could not open media\n  file: {}", path.display()))?;
    let mut resume = ResumeTracker::open(
        &path,
        source.duration,
        resume_available(options.resume_enabled, source.seekable),
        force_media_title,
    );
    let restored = resume.restored().cloned();
    let (initial_subtitle_paths, mut restored_external_subtitle_missing) =
        initial_external_subtitle_paths(&path, sub_file, restored.as_ref());
    let initial_subtitles = load_initial_subtitle_tracks(&path, &initial_subtitle_paths)?;
    restored_external_subtitle_missing |= initial_subtitles.restored_external_load_failed;
    let selected_subtitle = restore_subtitle_selection(
        &initial_subtitles.tracks,
        restored.as_ref(),
        initial_subtitles.restored_external_index,
    )
    .unwrap_or_else(|| (!initial_subtitles.tracks.is_empty()).then_some(0));
    let subtitles = SubtitleCatalog::new(path.clone(), initial_subtitles, selected_subtitle);
    let audio = AudioCatalog::load(&path, source.has_audio, restored.as_ref());
    let media_info = MediaInfo::new(
        file_info_summary(&path, &source),
        source.source_summary(),
        audio.playback_summaries(),
    );
    let (target, canvas) = terminal_target_and_canvas(source.width, source.height);
    let start_position = restored
        .as_ref()
        .and_then(|restored| restored.position)
        .unwrap_or(Duration::ZERO);

    let engine = PlaybackEngine::open(
        &path,
        target,
        source.fps,
        start_position,
        source.has_audio,
        audio.choice(),
        carryover,
        options.hardware_acceleration,
    )?;

    resume.set_position(start_position);
    sync_resume_audio(&mut resume, audio.tracks(), audio.selected());
    sync_resume_subtitle(&mut resume, &path, subtitles.tracks(), subtitles.selected());

    let stdout = io::stdout();
    let output =
        BufWriter::with_capacity(canvas.frame_len() + canvas.frame_len() / 2, stdout.lock());
    let view = PlaybackView::new(
        output,
        target,
        canvas,
        font_system,
        subtitles.active().and_then(SubtitleTrack::language),
        options.accent_color,
        options.panel_opacity,
        options.background_blur,
    )?;
    let status_message = if restored_external_subtitle_missing {
        Some(PlaybackUi::status(
            "SAVED SUBTITLE MISSING",
            engine.started_at,
        ))
    } else {
        resume
            .take_error()
            .map(|_| PlaybackUi::status("RESUME STATE UNAVAILABLE", engine.started_at))
    };
    let options_menu = OptionsMenu::from_options(options);
    let ui = PlaybackUi::new(
        resolve_media_title(&path, force_media_title),
        media_info,
        status_message,
        carryover.media_info_pinned,
        playlist.current,
        playlist.labels,
        options_menu,
        options.playback_controls_autohide,
    );
    let seeking = SeekCoordinator::new(PendingSeek {
        video_generation: engine.video.seek_generation(),
        video_target: start_position,
        video_pts: None,
        video_frame_displayed: false,
        audio_generation: engine.audio.as_ref().map(AudioPlayer::seek_generation),
        audio_target: engine.audio.as_ref().map(|_| start_position),
        release_requested: true,
    });

    PlaybackSession::new(PlaybackSessionInit {
        font_system,
        path,
        source,
        playlist_controls: playlist.controls,
        resume,
        audio,
        subtitles,
        engine,
        view,
        ui,
        seeking,
    })
    .run()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PlaylistChange {
    Step(PlaylistStep),
    Select(usize),
}

fn next_playlist_change(
    outcome: PlaybackOutcome,
    controls: PlaylistControls,
    autoplay_next: bool,
) -> Option<PlaylistChange> {
    match outcome {
        PlaybackOutcome::Switch(step) => Some(PlaylistChange::Step(step)),
        PlaybackOutcome::SelectPlaylistEntry(index) => Some(PlaylistChange::Select(index)),
        PlaybackOutcome::Completed if autoplay_next && controls.next_available => {
            Some(PlaylistChange::Step(PlaylistStep::Next))
        }
        _ => None,
    }
}

fn media_overrides_for_entry<'a>(
    current: &Path,
    initial: &Path,
    subtitle: Option<&'a Path>,
    title: Option<&'a str>,
) -> (Option<&'a Path>, Option<&'a str>) {
    if (subtitle.is_some() || title.is_some()) && same_path(current, initial) {
        (subtitle, title)
    } else {
        (None, None)
    }
}

#[cfg(test)]
#[path = "tests/startup.rs"]
mod tests;
