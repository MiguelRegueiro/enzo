use std::{
    io,
    path::Path,
    time::{Duration, Instant},
};

use super::{
    saved_media_identity::{MediaIdentity, record_name_for_path_key, resume_position},
    saved_playback_state::{
        RestoredPlayback, ResumeAudioSelection, ResumePlaybackState, ResumeRecord,
        ResumeSubtitleSelection,
    },
    storage::{Durability, ResumeStore},
};

const CHECKPOINT_INTERVAL: Duration = Duration::from_secs(30);
pub(super) const MINIMUM_RESUME_POSITION: Duration = Duration::from_secs(5);

#[derive(Clone, Copy)]
pub(super) enum SaveMode {
    CleanupBelowThreshold,
    PreserveBelowThreshold,
}

pub(crate) struct ResumeTracker {
    pub(super) store: Option<ResumeStore>,
    pub(super) identity: MediaIdentity,
    pub(super) record_name: String,
    pub(super) loaded_record_name: Option<String>,
    pub(super) restored: Option<RestoredPlayback>,
    pub(super) state: ResumePlaybackState,
    pub(super) last_saved_state: Option<ResumePlaybackState>,
    pub(super) last_checkpoint_at: Instant,
    pub(super) last_error: Option<io::Error>,
    pub(super) finished: bool,
}

impl ResumeTracker {
    pub(crate) fn open(
        media_path: &Path,
        duration: Option<Duration>,
        resume_enabled: bool,
        remote_title: Option<&str>,
    ) -> Self {
        if !resume_enabled {
            return Self::disabled(media_path, duration, remote_title);
        }
        let Some(store) = ResumeStore::default() else {
            return Self::disabled(media_path, duration, remote_title);
        };
        let mut last_error = store.housekeep().err();
        let (identity, loaded) =
            match store.load_with_remote_title(media_path, duration, remote_title) {
                Ok(loaded) => loaded,
                Err(error) => {
                    if last_error.is_none() {
                        last_error = Some(error);
                    }
                    (
                        MediaIdentity::for_media(media_path, duration, false, remote_title),
                        None,
                    )
                }
            };
        let record_name = record_name_for_path_key(&identity.path_key);
        let (loaded_record_name, restored) = loaded
            .map(|loaded| {
                (
                    Some(loaded.record_name),
                    (!loaded.record.position.is_zero()).then_some(RestoredPlayback {
                        position: resume_position(loaded.record.position, duration),
                        audio: loaded.record.audio,
                        subtitle: loaded.record.subtitle,
                    }),
                )
            })
            .unwrap_or((None, None));

        Self {
            store: Some(store),
            identity,
            record_name,
            loaded_record_name,
            restored,
            state: ResumePlaybackState::new(),
            last_saved_state: None,
            last_checkpoint_at: Instant::now(),
            last_error,
            finished: false,
        }
    }

    pub(crate) fn clear_all() -> io::Result<usize> {
        let Some(store) = ResumeStore::default() else {
            return Ok(0);
        };
        store.clear_all()
    }

    pub(crate) fn restored(&self) -> Option<&RestoredPlayback> {
        self.restored.as_ref()
    }

    pub(crate) fn set_position(&mut self, position: Duration) {
        self.state.position = position;
    }

    pub(crate) fn set_audio(&mut self, audio: ResumeAudioSelection) {
        self.state.audio = audio;
    }

    pub(crate) fn set_subtitle(&mut self, subtitle: ResumeSubtitleSelection) {
        self.state.subtitle = subtitle;
    }

    pub(crate) fn maybe_checkpoint(&mut self, now: Instant) {
        if self.finished
            || now.saturating_duration_since(self.last_checkpoint_at) < CHECKPOINT_INTERVAL
        {
            return;
        }
        self.last_checkpoint_at = now;
        if self
            .last_saved_state
            .as_ref()
            .is_some_and(|saved| saved == &self.state)
        {
            return;
        }
        if let Err(error) =
            self.save_current(SaveMode::CleanupBelowThreshold, Durability::Checkpoint)
        {
            self.last_error = Some(error);
        }
    }

    pub(crate) fn take_error(&mut self) -> Option<io::Error> {
        self.last_error.take()
    }

    pub(crate) fn save_now(&mut self) -> io::Result<()> {
        if self.finished {
            return Ok(());
        }
        self.save_current(SaveMode::CleanupBelowThreshold, Durability::Final)?;
        self.finished = true;
        Ok(())
    }

    pub(crate) fn finish_video(
        &mut self,
        completed: bool,
        returning_to_recently_watched: bool,
        frame: &[u8],
        width: usize,
        height: usize,
    ) -> io::Result<()> {
        let Some(store) = self.store.clone() else {
            return Ok(());
        };
        if self.identity.fingerprint_path.is_some()
            && (returning_to_recently_watched || !frame.is_empty())
        {
            let can_resume = !completed
                && (returning_to_recently_watched
                    || self.state.position >= MINIMUM_RESUME_POSITION)
                && resume_position(self.state.position, self.identity.duration).is_some();
            let state = if can_resume {
                self.state.clone()
            } else {
                ResumePlaybackState::new()
            };
            self.write_state(&store, state, completed, Durability::Final)?;
            self.finished = true;
            // Cache failures must not prevent a successful resume save.
            if !frame.is_empty() {
                let _ = super::history::thumbnail(&store, &self.record_name, frame, width, height);
            }
        } else if completed {
            self.finished = true;
            self.remove_saved_records(&store, Durability::Final)?;
        } else {
            self.save_now()?;
        }
        Ok(())
    }

    /// Allow a new checkpoint after replaying or seeking away from a completed frame.
    pub(crate) fn resume_after_completion(&mut self) {
        self.finished = false;
        self.last_checkpoint_at = Instant::now();
    }

    pub(crate) fn finish_without_saving(&mut self) {
        self.finished = true;
    }

    pub(super) fn save_current(
        &mut self,
        mode: SaveMode,
        durability: Durability,
    ) -> io::Result<()> {
        let Some(store) = self.store.clone() else {
            return Ok(());
        };
        if self.state.position < MINIMUM_RESUME_POSITION {
            if matches!(mode, SaveMode::PreserveBelowThreshold) {
                return Ok(());
            }
            self.remove_saved_records(&store, durability)?;
            self.last_saved_state = Some(self.state.clone());
            return Ok(());
        }
        if self.identity.duration.is_some()
            && resume_position(self.state.position, self.identity.duration).is_none()
        {
            self.remove_saved_records(&store, durability)?;
            self.last_saved_state = Some(self.state.clone());
            return Ok(());
        }
        self.write_state(&store, self.state.clone(), false, durability)
    }

    fn write_state(
        &mut self,
        store: &ResumeStore,
        state: ResumePlaybackState,
        watched: bool,
        durability: Durability,
    ) -> io::Result<()> {
        self.identity.ensure_fingerprint();
        let mut record = ResumeRecord::from_state(&self.identity, state);
        record.watched = watched;
        store.write_record(&self.record_name, &record, durability)?;
        if let Some(loaded_record_name) = self
            .loaded_record_name
            .as_deref()
            .filter(|name| *name != self.record_name.as_str())
            .map(str::to_string)
        {
            store.remove_record(&loaded_record_name)?;
            self.loaded_record_name = None;
            if matches!(durability, Durability::Final) {
                store.sync_dir()?;
            }
        }
        self.last_saved_state = Some(self.state.clone());
        Ok(())
    }

    fn disabled(media_path: &Path, duration: Option<Duration>, remote_title: Option<&str>) -> Self {
        let identity = MediaIdentity::for_media(media_path, duration, false, remote_title);
        let record_name = record_name_for_path_key(&identity.path_key);
        Self {
            store: None,
            identity,
            record_name,
            loaded_record_name: None,
            restored: None,
            state: ResumePlaybackState::new(),
            last_saved_state: None,
            last_checkpoint_at: Instant::now(),
            last_error: None,
            finished: true,
        }
    }

    fn remove_saved_records(&self, store: &ResumeStore, durability: Durability) -> io::Result<()> {
        store.remove_record(&self.record_name)?;
        if let Some(loaded_record_name) = self
            .loaded_record_name
            .as_deref()
            .filter(|name| *name != self.record_name)
        {
            store.remove_record(loaded_record_name)?;
        }
        if matches!(durability, Durability::Final) {
            store.sync_dir()?;
        }
        store.remove_empty_dir()
    }
}

impl Drop for ResumeTracker {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.save_current(SaveMode::PreserveBelowThreshold, Durability::Checkpoint);
        }
    }
}
