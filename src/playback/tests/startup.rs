use super::*;
use crate::playlist::PlaylistStep;

#[test]
fn completion_autoplays_next_only_when_enabled_and_available() {
    let middle = PlaylistControls {
        previous_available: true,
        next_available: true,
    };
    let last = PlaylistControls {
        previous_available: true,
        next_available: false,
    };

    assert_eq!(
        next_playlist_change(PlaybackOutcome::Completed, middle, true),
        Some(PlaylistChange::Step(PlaylistStep::Next))
    );
    assert_eq!(
        next_playlist_change(PlaybackOutcome::Completed, middle, false),
        None
    );
    assert_eq!(
        next_playlist_change(PlaybackOutcome::Completed, last, true),
        None
    );
}

#[test]
fn manual_playlist_switch_ignores_autoplay_policy() {
    assert_eq!(
        next_playlist_change(
            PlaybackOutcome::Switch(PlaylistStep::Previous),
            PlaylistControls::default(),
            false,
        ),
        Some(PlaylistChange::Step(PlaylistStep::Previous))
    );
    assert_eq!(
        next_playlist_change(
            PlaybackOutcome::SelectPlaylistEntry(7),
            PlaylistControls::default(),
            false,
        ),
        Some(PlaylistChange::Select(7))
    );
}

#[test]
fn choosing_a_file_is_not_a_playlist_navigation() {
    assert_eq!(
        next_playlist_change(
            PlaybackOutcome::OpenFile("/other/videos/Episode 1.mkv".into()),
            PlaylistControls::default(),
            true,
        ),
        None
    );
}

#[test]
fn media_overrides_only_apply_to_the_initial_media() {
    let initial = Path::new("/videos/Episode 1.mkv");
    let sibling = Path::new("/videos/Episode 2.mkv");
    let subtitle = Some(Path::new("/videos/Episode 1.srt"));
    let title = Some("Custom title");

    assert_eq!(
        media_overrides_for_entry(initial, initial, subtitle, title),
        (subtitle, title)
    );
    assert_eq!(
        media_overrides_for_entry(sibling, initial, subtitle, title),
        (None, None)
    );
}
