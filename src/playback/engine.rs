use std::{
    path::Path,
    time::{Duration, Instant},
};

use anyhow::Result;

use crate::{
    audio::AudioPlayer,
    video::{FrameStatus, VideoDecoder},
};

use super::{carryover::PlaybackCarryover, layout::TargetFrame};

pub(super) const VOLUME_STEP_PERCENT: u16 = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AudioChoice {
    Off,
    Default,
    Stream(usize),
}

impl AudioChoice {
    pub(super) fn stream_index(self) -> Option<Option<usize>> {
        match self {
            Self::Off => None,
            Self::Default => Some(None),
            Self::Stream(index) => Some(Some(index)),
        }
    }
}

pub(super) struct PlaybackEngine {
    pub(super) video: VideoDecoder,
    pub(super) acceleration: crate::config::Acceleration,
    pub(super) audio: Option<AudioPlayer>,
    pub(super) audio_done: bool,
    /// Set once audio output fails to open; later seeks stay video-only.
    pub(super) audio_unavailable: bool,
    pub(super) video_ended: bool,
    pub(super) holding_end: bool,
    pub(super) paused: bool,
    pub(super) muted: bool,
    pub(super) volume_percent: u16,
    pub(super) volume_max: u16,
    pub(super) position: Duration,
    pub(super) frame_interval: Duration,
    pub(super) next_frame_at: Instant,
    pub(super) started_at: Instant,
}

impl PlaybackEngine {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn open(
        path: &Path,
        target: TargetFrame,
        fps: f64,
        position: Duration,
        has_audio: bool,
        audio_choice: AudioChoice,
        carryover: PlaybackCarryover,
        acceleration: crate::config::Acceleration,
    ) -> Result<Self> {
        let video = VideoDecoder::spawn_at(
            path,
            target.width,
            target.height,
            fps,
            position,
            true,
            acceleration,
        )?;
        let audio = if has_audio {
            audio_choice
                .stream_index()
                .map(|stream_index| {
                    AudioPlayer::spawn_held_at(
                        path,
                        stream_index,
                        position,
                        carryover.paused,
                        carryover.muted,
                        carryover.volume_percent,
                    )
                })
                .transpose()?
        } else {
            None
        };
        video.set_audio_clock(audio.as_ref());
        let started_at = Instant::now();
        Ok(Self {
            video,
            acceleration,
            audio,
            audio_done: !has_audio || audio_choice == AudioChoice::Off,
            audio_unavailable: false,
            video_ended: false,
            holding_end: false,
            paused: carryover.paused,
            muted: carryover.muted,
            volume_percent: carryover.volume_percent,
            volume_max: carryover.volume_max,
            position,
            frame_interval: frame_interval(fps),
            next_frame_at: started_at,
            started_at,
        })
    }

    /// Reaps a finished audio thread. Returns `true` when audio output has
    /// just been found unavailable, so the caller can tell the user once.
    pub(super) fn poll_audio(&mut self) -> Result<bool> {
        if let Some(player) = self.audio.as_mut()
            && player.is_finished()?
        {
            let unavailable = player.output_unavailable().is_some();
            self.audio = None;
            self.audio_done = true;
            if unavailable && !self.audio_unavailable {
                self.audio_unavailable = true;
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether seeks should (re)start audio for a source with `has_audio`.
    pub(super) fn audio_enabled(&self, has_audio: bool) -> bool {
        has_audio && !self.audio_unavailable
    }

    pub(super) fn sync_audio_clock(&self) {
        self.video.set_audio_clock(self.audio.as_ref());
    }

    pub(super) fn toggle_pause(&mut self, seek_pending: bool) {
        self.paused = !self.paused;
        self.video
            .set_paused(self.paused || seek_pending || self.holding_end);
        if let Some(audio) = self.audio.as_mut() {
            audio.set_paused(self.paused);
        }
        if !self.paused {
            self.next_frame_at = Instant::now();
        }
    }

    pub(super) fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        if let Some(audio) = self.audio.as_mut() {
            audio.set_muted(self.muted);
        }
    }

    pub(super) fn adjust_volume(&mut self, steps: i32) -> u16 {
        self.volume_percent = adjusted_volume(self.volume_percent, steps, self.volume_max);
        if let Some(audio) = self.audio.as_ref() {
            audio.set_volume(self.volume_percent);
        }
        self.volume_percent
    }

    pub(super) fn restart_video(
        &mut self,
        path: &Path,
        target: TargetFrame,
        fps: f64,
        position: Duration,
        acceleration: crate::config::Acceleration,
    ) -> Result<()> {
        let replacement = VideoDecoder::spawn_at(
            path,
            target.width,
            target.height,
            fps,
            position,
            true,
            acceleration,
        )?;
        self.video.stop()?;
        self.video = replacement;
        self.acceleration = acceleration;
        self.sync_audio_clock();
        self.position = position;
        self.video_ended = false;
        self.next_frame_at = Instant::now();
        Ok(())
    }

    pub(super) fn read_latest_frame(
        &mut self,
        frame: &mut Vec<u8>,
        target: &mut TargetFrame,
    ) -> std::io::Result<FrameStatus> {
        let status = self.video.read_latest_frame(frame)?;
        (target.width, target.height) = self.video.delivered_size;
        Ok(status)
    }

    pub(super) fn advance_frame_clock(&mut self) {
        self.next_frame_at += self.frame_interval;

        let now = Instant::now();
        if self.next_frame_at + self.frame_interval < now {
            // The worker already gates publication on PTS. After a stall,
            // check for a due frame immediately instead of adding a full interval.
            self.next_frame_at = now;
        }
    }

    pub(super) fn complete(&self) -> bool {
        self.video_ended && self.audio_done
    }

    pub(super) fn stop(&mut self) -> Result<()> {
        self.video.request_stop();
        if let Some(audio) = self.audio.as_ref() {
            audio.request_stop();
        }
        let video_result = self.video.join();
        let audio_result = self.audio.as_mut().map(AudioPlayer::join).transpose();
        video_result?;
        audio_result?;
        Ok(())
    }
}

fn frame_interval(fps: f64) -> Duration {
    Duration::from_secs_f64(1.0 / fps.max(1.0))
}

fn adjusted_volume(current: u16, steps: i32, maximum: u16) -> u16 {
    let delta = steps.saturating_mul(i32::from(VOLUME_STEP_PERCENT));
    i32::from(current)
        .saturating_add(delta)
        .clamp(0, i32::from(maximum)) as u16
}

#[cfg(test)]
#[path = "tests/engine.rs"]
mod tests;
