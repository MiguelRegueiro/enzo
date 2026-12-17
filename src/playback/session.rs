use std::{
    io::Write,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};

use crate::{
    cli::read_input_events,
    font::FontSystem,
    playlist::{PlaylistControls, PlaylistStep},
    resume::ResumeTracker,
    runtime::shutdown_requested,
    subtitle::{SubtitleRenderer, SubtitleTrack},
    video::{FRAME_PREPARE_AHEAD, FrameStatus, VideoInfo},
};

#[cfg(test)]
use super::metadata::{container_display_name, format_file_size};
#[cfg(test)]
use super::ui::MEDIA_INFO_VISIBLE_FOR;
#[cfg(test)]
use super::ui::{MediaInfoOverlay, media_info_fps_visible, overlay_state, overlay_visible};
use super::{
    carryover::PlaybackCarryover,
    engine::PlaybackEngine,
    interaction::InteractionContext,
    layout::{ResizeTracker, TargetFrame, terminal_target_and_canvas},
    seek::{
        SeekCoordinator, advance_keyboard_seek_preview, mark_pending_seek_frame_displayed,
        progress_pending_seek, resize_pending_seek, resize_restart_position, seek_playback,
    },
    subtitles::SubtitleCatalog,
    tracks::AudioCatalog,
    ui::{PlaybackUi, media_info_display_fps},
    view::PlaybackView,
};

#[cfg(test)]
use super::{
    layout::{CanvasFrame, RESIZE_SETTLE_FOR},
    pointer::canvas_position as mouse_canvas_position,
    seek::{
        PendingSeek, is_end_seek, keyboard_preview_target, seek_from_progress_ratio, seek_position,
    },
    view::copy_video_into_canvas,
};
#[cfg(test)]
use crate::overlay::MediaInfo;

pub(super) struct PlaybackSession<'fonts, W: Write> {
    font_system: &'fonts FontSystem,
    path: PathBuf,
    source: VideoInfo,
    playlist_controls: PlaylistControls,
    resume: ResumeTracker,
    audio: AudioCatalog,
    subtitles: SubtitleCatalog,
    engine: PlaybackEngine,
    view: PlaybackView<W>,
    ui: PlaybackUi,
    seeking: SeekCoordinator,
    resize: ResizeTracker,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum PlaybackOutcome {
    Quit,
    QuitWithoutSaving,
    ReturnToRecentlyWatched,
    Completed,
    Interrupted,
    Switch(PlaylistStep),
    SelectPlaylistEntry(usize),
    OpenFile(PathBuf),
}

pub(super) struct PlaybackSessionResult {
    pub(super) accent_color: [u8; 3],
    pub(super) ui_scale: u8,
    pub(super) preferences: crate::config::PlaybackPreferences,
    pub(super) panel_opacity: u8,
    pub(super) background_blur: u8,
    pub(super) hardware_acceleration: crate::config::Acceleration,
    pub(super) playback_controls_autohide: u16,
    pub(super) custom_accent_color: Option<[u8; 3]>,
    pub(super) custom_playback_controls_autohide: Option<u16>,
    pub(super) outcome: PlaybackOutcome,
    pub(super) carryover: PlaybackCarryover,
}

impl PlaybackOutcome {
    fn carryover_paused(&self, paused: bool) -> bool {
        !matches!(
            self,
            Self::SelectPlaylistEntry(_) | Self::ReturnToRecentlyWatched | Self::Completed
        ) && paused
    }

    fn clears_resume(&self) -> bool {
        matches!(self, Self::Completed)
    }

    fn skips_resume_save(&self) -> bool {
        matches!(self, Self::QuitWithoutSaving)
    }
}

pub(super) struct PlaybackSessionInit<'fonts, W: Write> {
    pub(super) font_system: &'fonts FontSystem,
    pub(super) path: PathBuf,
    pub(super) source: VideoInfo,
    pub(super) playlist_controls: PlaylistControls,
    pub(super) resume: ResumeTracker,
    pub(super) audio: AudioCatalog,
    pub(super) subtitles: SubtitleCatalog,
    pub(super) engine: PlaybackEngine,
    pub(super) view: PlaybackView<W>,
    pub(super) ui: PlaybackUi,
    pub(super) seeking: SeekCoordinator,
}

impl<'fonts, W: Write> PlaybackSession<'fonts, W> {
    pub(super) fn new(init: PlaybackSessionInit<'fonts, W>) -> Self {
        Self {
            font_system: init.font_system,
            path: init.path,
            source: init.source,
            playlist_controls: init.playlist_controls,
            resume: init.resume,
            audio: init.audio,
            subtitles: init.subtitles,
            engine: init.engine,
            view: init.view,
            ui: init.ui,
            seeking: init.seeking,
            resize: ResizeTracker::default(),
        }
    }
}

impl<W: Write> PlaybackSession<'_, W> {
    pub(super) fn run(self) -> Result<PlaybackSessionResult> {
        let mut session = self;
        let playback_outcome = loop {
            if shutdown_requested() {
                break PlaybackOutcome::Interrupted;
            }
            session.poll_backends()?;

            let input = read_input_events(session.ui.options.state.is_some())?;
            let input_at = Instant::now();
            if let Some(event) = input.options_event {
                let outcome = session.ui.options.input(event);
                session
                    .view
                    .overlay
                    .set_accent_color(session.ui.options.preview_color());
                session
                    .view
                    .overlay
                    .set_panel_opacity(session.ui.options.panel_opacity);
                session
                    .view
                    .overlay
                    .set_background_blur(session.ui.options.background_blur);
                session.ui.playback_controls_autohide =
                    session.ui.options.playback_controls_autohide;
                session.ui.show_overlay(input_at);
                session.view.dirty = session.view.have_frame;
                if let Some(outcome) = outcome {
                    break outcome;
                }
            }
            session.poll_loaded_subtitles(input_at);
            session.note_mouse_activity(input.mouse_activity, input_at);
            session
                .interaction()
                .handle_text(input.text.as_deref(), input_at);
            if let Some(outcome) = session
                .interaction()
                .handle_command(input.command, input_at)?
            {
                if outcome == PlaybackOutcome::Completed && session.hold_end(true)? {
                    continue;
                }
                break outcome;
            }

            session.advance_keyboard_preview();

            session.reconcile_layout()?;

            if let Some(outcome) = session
                .interaction()
                .handle_pointer(input.mouse_events, input_at)?
            {
                if outcome == PlaybackOutcome::Completed && session.hold_end(true)? {
                    continue;
                }
                break outcome;
            }

            let maximum = session.ui.options.preferences.volume_max;
            if session.engine.volume_max != maximum {
                session.engine.volume_max = maximum;
                if session.engine.volume_percent > maximum {
                    session.engine.adjust_volume(0);
                }
            }
            if session.engine.holding_end && !session.engine.paused {
                if !session.source.seekable {
                    break PlaybackOutcome::OpenFile(session.path.clone());
                }
                session.replay()?;
            }
            session.commit_keyboard_seek()?;
            session.mark_expired_ui_dirty();

            if session.present_or_wait()? {
                continue;
            }

            if session.engine.complete() && !session.hold_end(false)? {
                break PlaybackOutcome::Completed;
            }
        };
        let preferences = session.ui.options.preferences;
        let accent_color = session.ui.options.color;
        let ui_scale = session.ui.options.ui_scale;
        let panel_opacity = session.ui.options.panel_opacity;
        let background_blur = session.ui.options.background_blur;
        let hardware_acceleration = session.ui.options.hardware_acceleration;
        let playback_controls_autohide = session.ui.options.playback_controls_autohide;
        let custom_accent_color = session.ui.options.custom_color;
        let custom_playback_controls_autohide =
            session.ui.options.custom_playback_controls_autohide;
        let carryover = session.finish(&playback_outcome)?;
        Ok(PlaybackSessionResult {
            preferences,
            accent_color,
            ui_scale,
            panel_opacity,
            background_blur,
            hardware_acceleration,
            playback_controls_autohide,
            custom_accent_color,
            custom_playback_controls_autohide,
            outcome: playback_outcome,
            carryover,
        })
    }

    fn hold_end(&mut self, from_seek: bool) -> Result<bool> {
        if self
            .ui
            .options
            .preferences
            .end_action(self.playlist_controls.next_available)
            != Some(crate::config::PlaybackEnd::Hold)
        {
            return Ok(false);
        }
        if self.engine.holding_end {
            return Ok(true);
        }
        self.engine.holding_end = true;
        self.engine.paused = true;
        self.engine.video.set_paused(true);
        self.seeking = SeekCoordinator::default();
        if let Some(mut player) = self.engine.audio.take() {
            player.stop()?;
        }
        self.engine.audio_done = true;
        if let Some(duration) = self.source.duration {
            self.engine.position = duration;
            if from_seek && self.source.seekable {
                self.engine
                    .video
                    .seek(duration.saturating_sub(self.engine.frame_interval));
            }
        }
        self.view.dirty = self.view.have_frame;
        self.save_completion()?;
        Ok(true)
    }

    fn save_completion(&mut self) -> Result<()> {
        let target = self.view.target;
        let frame = if self.view.have_frame {
            self.view.frame.as_slice()
        } else {
            &[]
        };
        self.resume
            .finish_video(
                true,
                false,
                frame,
                target.width as usize,
                target.height as usize,
            )
            .context("failed to persist completed playback")
    }

    fn replay(&mut self) -> Result<()> {
        self.engine.holding_end = false;
        self.engine.video_ended = false;
        self.engine.position = Duration::ZERO;
        self.engine.next_frame_at = Instant::now();
        self.resume.resume_after_completion();
        self.resume.set_position(Duration::ZERO);
        self.seeking = SeekCoordinator::new(seek_playback(
            &self.path,
            self.engine.audio_enabled(self.source.has_audio),
            &mut self.engine.video,
            &mut self.engine.audio,
            &mut self.engine.audio_done,
            self.audio.choice(),
            Duration::ZERO,
            true,
            false,
            self.engine.muted,
            self.engine.volume_percent,
        )?);
        Ok(())
    }

    fn poll_backends(&mut self) -> Result<()> {
        self.resume.maybe_checkpoint(Instant::now());
        if self.resume.take_error().is_some() {
            self.ui.status_message = Some(PlaybackUi::status("RESUME SAVE FAILED", Instant::now()));
        }
        if self.view.subtitle_renderer.poll_ready() && self.engine.paused && self.view.have_frame {
            self.view.dirty = true;
        }
        if self.engine.poll_audio()? {
            self.ui.status_message = Some(PlaybackUi::status("AUDIO UNAVAILABLE", Instant::now()));
        }
        self.engine.sync_audio_clock();
        if progress_pending_seek(
            &mut self.seeking.pending,
            &self.engine.video,
            &mut self.engine.audio,
            self.engine.paused,
        ) {
            self.engine.next_frame_at = Instant::now();
        }
        Ok(())
    }

    fn poll_loaded_subtitles(&mut self, input_at: Instant) {
        while let Some(loaded) = self.subtitles.poll_loaded() {
            let (loaded_index, loaded_ok) = self.subtitles.apply_loaded(loaded);
            if self.subtitles.selected() != Some(loaded_index) {
                continue;
            }
            self.view.subtitle_renderer = SubtitleRenderer::new(
                self.font_system,
                self.subtitles.active().and_then(SubtitleTrack::language),
            );
            if !loaded_ok {
                self.ui.status_message = Some(PlaybackUi::status("SUBTITLE LOAD FAILED", input_at));
                self.ui.show_overlay(input_at);
            }
            self.view.dirty = self.view.have_frame;
        }
    }

    fn note_mouse_activity(&mut self, mouse_activity: bool, input_at: Instant) {
        if !mouse_activity {
            return;
        }
        let was_visible = self.ui.overlay_visible(
            self.engine.paused,
            self.seeking.scrub_position.is_some(),
            input_at,
        );
        self.ui.show_overlay(input_at);
        if self.view.have_frame && !was_visible {
            self.view.dirty = true;
        }
    }

    fn interaction(&mut self) -> InteractionContext<'_, W> {
        InteractionContext::new(
            self.font_system,
            &self.path,
            &self.source,
            self.playlist_controls,
            &mut self.resume,
            &mut self.audio,
            &mut self.subtitles,
            &mut self.engine,
            &mut self.view,
            &mut self.ui,
            &mut self.seeking,
        )
    }

    fn advance_keyboard_preview(&mut self) {
        if advance_keyboard_seek_preview(
            &mut self.seeking.pending,
            &mut self.engine.video,
            self.seeking.scrub_position,
            self.seeking.keyboard_commit_at.is_some(),
        ) {
            self.engine.next_frame_at = Instant::now();
            self.view.dirty = false;
        }
    }

    fn reconcile_layout(&mut self) -> Result<()> {
        let (mut observed_target, current_canvas) =
            terminal_target_and_canvas(self.source.width, self.source.height);
        let now = Instant::now();
        // Avoid software enlargement and transferring redundant pixels during
        // playback. Keep the display-sized target for captions and controls.
        if self.view.use_native_size
            && !self.engine.paused
            && self.source.width < observed_target.width
            && self.source.height < observed_target.height
        {
            observed_target = TargetFrame {
                width: self.source.width,
                height: self.source.height,
            };
        }
        // Refit the decoded video into the new canvas immediately. Only the
        // decoder output size waits for a stable target size.
        let (width, height) = self.engine.video.requested_size();
        let current_target =
            self.resize
                .decoder_target(TargetFrame { width, height }, observed_target, now);

        // Apply the final selection once on close. Do not reconnect live
        // or remote streams just to change a decoder preference.
        let change_decoder = !self.engine.holding_end
            && self.ui.options.state.is_none()
            && self.engine.acceleration != self.ui.options.hardware_acceleration
            && self.source.seekable
            && self.path.is_file();
        if !change_decoder {
            self.engine
                .video
                .request_size(current_target.width, current_target.height)?;
        } else {
            let interrupted_seek = self.seeking.pending.take();
            let pending_resize_position = self
                .seeking
                .scrub_position
                .or_else(|| interrupted_seek.as_ref().map(|seek| seek.video_target));
            let resize_position = resize_restart_position(
                self.engine.position,
                self.source.duration,
                self.engine.paused,
                self.engine.audio.as_ref(),
                pending_resize_position,
            );

            self.view.frame.resize(current_target.frame_len(), 0);
            self.view.target = current_target;
            self.engine.restart_video(
                &self.path,
                self.view.target,
                self.source.fps,
                resize_position,
                self.ui.options.hardware_acceleration,
            )?;
            self.seeking.pending = Some(resize_pending_seek(
                self.engine.video.seek_generation(),
                resize_position,
                interrupted_seek,
            ));
            self.resume.set_position(self.engine.position);

            self.view.reset_presented_frame();
            self.seeking.scrub_position = None;
            self.seeking.keyboard_commit_at = None;
        }

        if current_canvas != self.view.canvas {
            self.view.canvas = current_canvas;
            self.view
                .composited_frame
                .resize(self.view.canvas.frame_len(), 0);
            self.view.reset_overlay_cache();
            self.view.dirty |= self.engine.paused || self.engine.next_frame_at <= now;
        }
        Ok(())
    }

    fn commit_keyboard_seek(&mut self) -> Result<()> {
        if self
            .seeking
            .keyboard_commit_at
            .is_none_or(|deadline| Instant::now() < deadline)
        {
            return Ok(());
        }
        self.seeking.keyboard_commit_at = None;
        let Some(seek_target) = self.seeking.scrub_position.take() else {
            return Ok(());
        };
        if let Some(seek) = self.seeking.pending.as_mut() {
            if seek.needs_exact_retarget_for_release(seek_target) {
                seek.retarget_video(&mut self.engine.video, seek_target, true);
            }
            seek.request_release();
        } else {
            self.seeking.pending = Some(seek_playback(
                &self.path,
                self.engine.audio_enabled(self.source.has_audio),
                &mut self.engine.video,
                &mut self.engine.audio,
                &mut self.engine.audio_done,
                self.audio.choice(),
                seek_target,
                true,
                self.engine.paused,
                self.engine.muted,
                self.engine.volume_percent,
            )?);
        }
        self.engine.video_ended = false;
        self.engine.next_frame_at = Instant::now();
        self.view.dirty = false;
        Ok(())
    }

    fn mark_expired_ui_dirty(&mut self) {
        let now = Instant::now();
        let overlay_visible = self.ui.overlay_visible(
            self.engine.paused,
            self.seeking.scrub_position.is_some(),
            now,
        );
        let status_visible = super::ui::status_text(self.ui.status_message.as_ref(), now).is_some();
        let media_info_visible = self.ui.media_info.visible(now);
        let media_info_fps_visible = media_info_visible
            && media_info_display_fps(self.engine.paused, self.engine.video.display_fps(now))
                .is_some();
        if self.view.have_frame
            && ((self.view.last_overlay_visible && !overlay_visible)
                || (self.view.last_status_visible && !status_visible)
                || (self.view.last_media_info_visible && !media_info_visible)
                || (self.view.last_media_info_fps_visible && !media_info_fps_visible)
                || (self.view.last_help_visible && !self.ui.help_visible))
        {
            self.view.dirty = true;
        }
    }

    // A fresh video frame also paints pending UI changes. Only redraw
    // the previous frame when there is no replacement to present.
    fn render_if_dirty(&mut self) -> Result<()> {
        let volume_due = self
            .view
            .volume_redraw_at
            .is_some_and(|at| self.engine.paused || Instant::now() >= at);
        if (self.view.dirty || volume_due) && self.view.have_frame {
            self.render_current_frame()?;
        }
        Ok(())
    }

    fn present_or_wait(&mut self) -> Result<bool> {
        if self.engine.paused {
            match self
                .engine
                .read_latest_frame(&mut self.view.frame, &mut self.view.target)?
            {
                FrameStatus::NewFrame { .. } if self.engine.holding_end => {
                    self.render_current_frame()?;
                    self.save_completion()?;
                }
                FrameStatus::NewFrame { pts } => {
                    self.engine.position = pts;
                    self.resume.set_position(self.engine.position);
                    self.render_current_frame()?;
                    mark_pending_seek_frame_displayed(&mut self.seeking.pending, pts);
                    advance_keyboard_seek_preview(
                        &mut self.seeking.pending,
                        &mut self.engine.video,
                        self.seeking.scrub_position,
                        self.seeking.keyboard_commit_at.is_some(),
                    );
                }
                FrameStatus::NoFrame => self.render_if_dirty()?,
                FrameStatus::Ended => {
                    self.engine.video_ended = true;
                    self.render_if_dirty()?;
                }
            }
            self.view.output.flush()?;
            if self.engine.holding_end {
                crossterm::event::poll(Duration::from_millis(100))?;
            } else {
                thread::sleep(Duration::from_millis(15));
            }
            self.resume.maybe_checkpoint(Instant::now());
            return Ok(true);
        }

        let now = Instant::now();
        let prepare_in = self
            .engine
            .next_frame_at
            .saturating_duration_since(now)
            .saturating_sub(FRAME_PREPARE_AHEAD);
        if !prepare_in.is_zero() {
            self.render_if_dirty()?;
            self.view.output.flush()?;
            thread::sleep(prepare_in.min(Duration::from_millis(5)));
            self.resume.maybe_checkpoint(Instant::now());
            return Ok(true);
        }

        match self
            .engine
            .read_latest_frame(&mut self.view.frame, &mut self.view.target)?
        {
            FrameStatus::NewFrame { pts } => {
                self.engine.position = pts;
                self.resume.set_position(self.engine.position);
                self.render_current_frame()?;
                // The buffered command is small for shared-memory frames. Keep the
                // variable cost of preparing pixels off the presentation deadline.
                if let Some(deadline) = self.engine.video.present_at
                    && let Some(wait) = deadline
                        .max(self.engine.next_frame_at)
                        .checked_duration_since(Instant::now())
                {
                    thread::sleep(wait);
                }
                self.view.output.flush()?;
                mark_pending_seek_frame_displayed(&mut self.seeking.pending, pts);
                if advance_keyboard_seek_preview(
                    &mut self.seeking.pending,
                    &mut self.engine.video,
                    self.seeking.scrub_position,
                    self.seeking.keyboard_commit_at.is_some(),
                ) {
                    self.engine.next_frame_at = Instant::now();
                }
                self.engine.advance_frame_clock();
            }
            FrameStatus::NoFrame => {
                self.render_if_dirty()?;
                self.view.output.flush()?;
                thread::sleep(Duration::from_millis(6));
            }
            FrameStatus::Ended => {
                self.engine.video_ended = true;
                if let Some(duration) = self.source.duration {
                    self.engine.position = duration;
                    self.resume.set_position(self.engine.position);
                }
                if self.view.have_frame {
                    self.render_current_frame()?;
                }
                self.view.output.flush()?;
                thread::sleep(Duration::from_millis(10));
            }
        }
        Ok(false)
    }

    fn render_current_frame(&mut self) -> Result<()> {
        let state = self.ui.state(
            self.engine.position,
            self.seeking.scrub_position,
            self.source.duration,
            self.engine.paused,
            self.playlist_controls,
            &self.audio,
            &self.subtitles,
            self.view.canvas,
            &self.engine.video,
        );
        self.view.render(
            self.subtitles.active(),
            self.subtitles.selected().is_some(),
            self.engine.position,
            &state,
            self.ui.options.ui_scale,
            TargetFrame {
                width: self.source.width,
                height: self.source.height,
            },
        )?;
        Ok(())
    }

    fn finish(mut self, outcome: &PlaybackOutcome) -> Result<PlaybackCarryover> {
        let carryover = PlaybackCarryover {
            paused: outcome.carryover_paused(self.engine.paused && !self.engine.holding_end),
            muted: self.engine.muted,
            volume_percent: self.engine.volume_percent,
            volume_max: self.engine.volume_max,
            media_info_pinned: self.ui.media_info.pinned(),
        };
        if outcome.skips_resume_save() || self.engine.holding_end {
            self.resume.finish_without_saving();
        } else {
            let target = self.view.target;
            let frame = if self.view.have_frame {
                self.view.frame.as_slice()
            } else {
                &[]
            };
            self.resume
                .finish_video(
                    outcome.clears_resume(),
                    matches!(outcome, PlaybackOutcome::ReturnToRecentlyWatched),
                    frame,
                    target.width as usize,
                    target.height as usize,
                )
                .context("failed to persist playback state")?;
        }
        self.engine.stop()?;
        Ok(carryover)
    }
}

#[cfg(test)]
#[path = "tests/session.rs"]
mod tests;
