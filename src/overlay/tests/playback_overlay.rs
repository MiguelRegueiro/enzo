//! Cross-module overlay composition and pixel-output regression tests.

use std::{sync::Arc, time::Duration};

use super::{
    acrylic::AcrylicScratch,
    geometry::{OverlayMetrics, fallback_text_scale, text_size},
    raster::rgb_offset,
    render_overlay_rgb, render_overlay_rgb_with_palette,
    state::{MediaInfo, MediaInfoState, OverlayState},
    style::OverlayPalette,
    time_progress::{progress_pixels, time_column_width},
};

#[test]
fn paused_overlay_draws_play_button() {
    let width = 320;
    let height = 180;
    let mut frame = vec![20_u8; (width * height * 3) as usize];
    let mut scratch = String::new();
    let mut acrylic = AcrylicScratch::default();

    render_overlay_rgb(
        &mut frame,
        width,
        height,
        width as u16,
        height as u16,
        100,
        OverlayState {
            position: Duration::from_secs(30),
            duration: Some(Duration::from_secs(120)),
            paused: true,
            visible: true,
            playlist_previous_available: false,
            playlist_next_available: false,
            playlist: super::state::PlaylistMenuState::default(),
            audio_available: false,
            selected_audio: None,
            audio_picker_open: false,
            audio_picker_offset: 0,
            audio_picker_focus: None,
            audio_labels: Arc::default(),
            subtitles_available: false,
            selected_subtitle: None,
            subtitle_picker_open: false,
            subtitle_picker_offset: 0,
            subtitle_picker_focus: None,
            subtitle_labels: Arc::default(),
            status_message: None,
            media_title: None,
            media_info: None,
            help_visible: false,
            help_scroll_offset: 0,
            options: None,
        },
        &mut scratch,
        &mut acrylic,
        None,
    );

    let metrics = test_metrics(width, height);
    let offset = rgb_offset(
        width,
        metrics.playback_x + metrics.control_size / 2,
        metrics.control_y + metrics.control_size / 2,
    );
    assert!(frame[offset] > 180);
    assert!(frame[offset + 1] > 180);
    assert!(frame[offset + 2] > 180);
}

#[test]
fn playing_overlay_draws_pause_button() {
    let width = 320;
    let height = 180;
    let mut frame = vec![20_u8; (width * height * 3) as usize];
    let mut scratch = String::new();
    let mut acrylic = AcrylicScratch::default();

    render_overlay_rgb(
        &mut frame,
        width,
        height,
        width as u16,
        height as u16,
        100,
        OverlayState {
            position: Duration::from_secs(30),
            duration: Some(Duration::from_secs(120)),
            paused: false,
            visible: true,
            playlist_previous_available: false,
            playlist_next_available: false,
            playlist: super::state::PlaylistMenuState::default(),
            audio_available: false,
            selected_audio: None,
            audio_picker_open: false,
            audio_picker_offset: 0,
            audio_picker_focus: None,
            audio_labels: Arc::default(),
            subtitles_available: false,
            selected_subtitle: None,
            subtitle_picker_open: false,
            subtitle_picker_offset: 0,
            subtitle_picker_focus: None,
            subtitle_labels: Arc::default(),
            status_message: None,
            media_title: None,
            media_info: None,
            help_visible: false,
            help_scroll_offset: 0,
            options: None,
        },
        &mut scratch,
        &mut acrylic,
        None,
    );

    let metrics = test_metrics(width, height);
    let offset = rgb_offset(
        width,
        metrics.playback_x + metrics.control_size / 3,
        metrics.control_y + metrics.control_size / 2,
    );
    assert!(frame[offset] > 180);
    assert!(frame[offset + 1] > 180);
    assert!(frame[offset + 2] > 180);
}

#[test]
fn rendered_overlay_changes_bottom_pixels_only() {
    let width = 320;
    let height = 180;
    let mut frame = vec![20_u8; (width * height * 3) as usize];
    let before_top = frame[..(width * 20 * 3) as usize].to_vec();
    let mut scratch = String::new();
    let mut acrylic = AcrylicScratch::default();

    render_overlay_rgb(
        &mut frame,
        width,
        height,
        width as u16,
        height as u16,
        100,
        OverlayState {
            position: Duration::from_secs(30),
            duration: Some(Duration::from_secs(120)),
            paused: true,
            visible: true,
            playlist_previous_available: false,
            playlist_next_available: false,
            playlist: super::state::PlaylistMenuState::default(),
            audio_available: false,
            selected_audio: None,
            audio_picker_open: false,
            audio_picker_offset: 0,
            audio_picker_focus: None,
            audio_labels: Arc::default(),
            subtitles_available: false,
            selected_subtitle: None,
            subtitle_picker_open: false,
            subtitle_picker_offset: 0,
            subtitle_picker_focus: None,
            subtitle_labels: Arc::default(),
            status_message: None,
            media_title: None,
            media_info: None,
            help_visible: false,
            help_scroll_offset: 0,
            options: None,
        },
        &mut scratch,
        &mut acrylic,
        None,
    );

    assert_eq!(&frame[..before_top.len()], before_top.as_slice());
    assert!(
        frame
            .as_chunks::<3>()
            .0
            .iter()
            .any(|pixel| pixel[2] > 200 && pixel[1] < 160 && pixel[0] < 100)
    );

    let metrics = test_metrics(width, height);
    let filled = progress_pixels(
        metrics.bar_width,
        Duration::from_secs(30),
        Some(Duration::from_secs(120)),
    );
    let handle_x = metrics.bar_x + filled;
    let handle_y = metrics.bar_y + metrics.bar_height / 2;
    let offset = rgb_offset(width, handle_x, handle_y);
    assert!(frame[offset] < 120);
    assert!(frame[offset + 1] < 160);
    assert!(frame[offset + 2] > 200);
}

#[test]
fn configured_accent_colors_the_progress_bar() {
    let width = 320;
    let height = 180;
    let mut frame = vec![20_u8; (width * height * 3) as usize];
    let mut scratch = String::new();
    let mut acrylic = AcrylicScratch::default();
    let position = Duration::from_secs(30);
    let duration = Some(Duration::from_secs(120));

    render_overlay_rgb_with_palette(
        &mut frame,
        width,
        height,
        width as u16,
        height as u16,
        100,
        OverlayState {
            position,
            duration,
            paused: false,
            visible: true,
            playlist_previous_available: false,
            playlist_next_available: false,
            playlist: super::state::PlaylistMenuState::default(),
            audio_available: false,
            selected_audio: None,
            audio_picker_open: false,
            audio_picker_offset: 0,
            audio_picker_focus: None,
            audio_labels: Arc::default(),
            subtitles_available: false,
            selected_subtitle: None,
            subtitle_picker_open: false,
            subtitle_picker_offset: 0,
            subtitle_picker_focus: None,
            subtitle_labels: Arc::default(),
            status_message: None,
            media_title: None,
            media_info: None,
            help_visible: false,
            help_scroll_offset: 0,
            options: None,
        },
        OverlayPalette::new([0, 255, 32], 70, 12),
        &mut scratch,
        &mut acrylic,
        None,
    );

    let metrics = test_metrics(width, height);
    let filled = progress_pixels(metrics.bar_width, position, duration);
    let offset = rgb_offset(
        width,
        metrics.bar_x + filled / 2,
        metrics.bar_y + metrics.bar_height / 2,
    );
    assert!(frame[offset] < 40);
    assert!(frame[offset + 1] > 220);
    assert!(frame[offset + 2] < 70);
}

#[test]
fn hidden_overlay_leaves_frame_unchanged() {
    let width = 320;
    let height = 180;
    let mut frame = vec![20_u8; (width * height * 3) as usize];
    let before = frame.clone();
    let mut scratch = String::new();
    let mut acrylic = AcrylicScratch::default();

    render_overlay_rgb(
        &mut frame,
        width,
        height,
        width as u16,
        height as u16,
        100,
        OverlayState {
            position: Duration::from_secs(30),
            duration: Some(Duration::from_secs(120)),
            paused: false,
            visible: false,
            playlist_previous_available: false,
            playlist_next_available: false,
            playlist: super::state::PlaylistMenuState::default(),
            audio_available: false,
            selected_audio: None,
            audio_picker_open: false,
            audio_picker_offset: 0,
            audio_picker_focus: None,
            audio_labels: Arc::default(),
            subtitles_available: false,
            selected_subtitle: None,
            subtitle_picker_open: false,
            subtitle_picker_offset: 0,
            subtitle_picker_focus: None,
            subtitle_labels: Arc::default(),
            status_message: None,
            media_title: None,
            media_info: None,
            help_visible: false,
            help_scroll_offset: 0,
            options: None,
        },
        &mut scratch,
        &mut acrylic,
        None,
    );

    assert_eq!(frame, before);
}

#[test]
fn status_message_can_render_without_playback_controls() {
    let width = 320;
    let height = 180;
    let mut frame = vec![20_u8; (width * height * 3) as usize];
    let before_top = frame[..(width * 40 * 3) as usize].to_vec();
    let before_bottom = frame[(width * 120 * 3) as usize..].to_vec();
    let mut scratch = String::new();
    let mut acrylic = AcrylicScratch::default();

    render_overlay_rgb(
        &mut frame,
        width,
        height,
        width as u16,
        height as u16,
        100,
        OverlayState {
            position: Duration::from_secs(30),
            duration: Some(Duration::from_secs(120)),
            paused: false,
            visible: false,
            playlist_previous_available: false,
            playlist_next_available: false,
            playlist: super::state::PlaylistMenuState::default(),
            audio_available: false,
            selected_audio: None,
            audio_picker_open: false,
            audio_picker_offset: 0,
            audio_picker_focus: None,
            audio_labels: Arc::default(),
            subtitles_available: false,
            selected_subtitle: None,
            subtitle_picker_open: false,
            subtitle_picker_offset: 0,
            subtitle_picker_focus: None,
            subtitle_labels: Arc::default(),
            status_message: Some(Arc::from("MUTE ON")),
            media_title: None,
            media_info: None,
            help_visible: false,
            help_scroll_offset: 0,
            options: None,
        },
        &mut scratch,
        &mut acrylic,
        None,
    );

    assert_ne!(&frame[..before_top.len()], before_top.as_slice());
    assert_eq!(
        &frame[(width * 120 * 3) as usize..],
        before_bottom.as_slice()
    );
}

#[test]
fn media_info_stacks_below_title_without_playback_controls() {
    let width = 640;
    let height = 360;
    let mut frame = vec![20_u8; (width * height * 3) as usize];
    let before = frame.clone();
    let mut scratch = String::new();
    let mut acrylic = AcrylicScratch::default();

    let mut state = OverlayState {
        position: Duration::from_secs(30),
        duration: Some(Duration::from_secs(120)),
        paused: false,
        visible: false,
        playlist_previous_available: false,
        playlist_next_available: false,
        playlist: super::state::PlaylistMenuState::default(),
        audio_available: false,
        selected_audio: None,
        audio_picker_open: false,
        audio_picker_offset: 0,
        audio_picker_focus: None,
        audio_labels: Arc::default(),
        subtitles_available: false,
        selected_subtitle: None,
        subtitle_picker_open: false,
        subtitle_picker_offset: 0,
        subtitle_picker_focus: None,
        subtitle_labels: Arc::default(),
        status_message: None,
        media_title: Some(Arc::from("movie.mkv")),
        media_info: Some(MediaInfoState {
            info: MediaInfo::new(
                "Matroska · 4.0 GiB".to_string(),
                "HEVC · Main 10 · 3840×2160 · 59.94 fps".to_string(),
                vec![
                    "Source: E-AC-3 · 5.1 · 48 kHz | Output: PCM S16 · Stereo · 48 kHz".to_string(),
                ],
            ),
            selected_audio: Some(0),
            display_width: 1280,
            display_height: 720,
            display_paused: false,
            decoder: "Software",
            display_fps: Some(29.8),
        }),
        help_visible: false,
        help_scroll_offset: 0,
        options: None,
    };
    assert!(state.needs_compositing());
    assert!(!state.needs_full_canvas());
    state.visible = true;
    assert!(state.needs_full_canvas());
    state.visible = false;

    render_overlay_rgb(
        &mut frame,
        width,
        height,
        width as u16,
        height as u16,
        100,
        state,
        &mut scratch,
        &mut acrylic,
        None,
    );

    assert_ne!(frame, before);
    assert_eq!(
        &frame[(width * 180 * 3) as usize..],
        &before[(width * 180 * 3) as usize..]
    );
}

#[test]
fn media_title_renders_with_playback_controls() {
    let width = 320;
    let height = 180;
    let mut frame = vec![20_u8; (width * height * 3) as usize];
    let before_top = frame[..(width * 40 * 3) as usize].to_vec();
    let mut scratch = String::new();
    let mut acrylic = AcrylicScratch::default();

    render_overlay_rgb(
        &mut frame,
        width,
        height,
        width as u16,
        height as u16,
        100,
        OverlayState {
            position: Duration::from_secs(30),
            duration: Some(Duration::from_secs(120)),
            paused: false,
            visible: true,
            playlist_previous_available: false,
            playlist_next_available: false,
            playlist: super::state::PlaylistMenuState::default(),
            audio_available: false,
            selected_audio: None,
            audio_picker_open: false,
            audio_picker_offset: 0,
            audio_picker_focus: None,
            audio_labels: Arc::default(),
            subtitles_available: false,
            selected_subtitle: None,
            subtitle_picker_open: false,
            subtitle_picker_offset: 0,
            subtitle_picker_focus: None,
            subtitle_labels: Arc::default(),
            status_message: None,
            media_title: Some(Arc::from("movie.mkv")),
            media_info: None,
            help_visible: false,
            help_scroll_offset: 0,
            options: None,
        },
        &mut scratch,
        &mut acrylic,
        None,
    );

    assert_ne!(&frame[..before_top.len()], before_top.as_slice());
}

#[test]
fn help_overlay_renders_without_title_or_bottom_controls() {
    let width = 320;
    let height = 180;
    let mut frame = vec![20_u8; (width * height * 3) as usize];
    let mut scratch = String::new();
    let mut acrylic = AcrylicScratch::default();
    let help_state = OverlayState {
        position: Duration::from_secs(30),
        duration: Some(Duration::from_secs(120)),
        paused: false,
        visible: false,
        playlist_previous_available: false,
        playlist_next_available: false,
        playlist: super::state::PlaylistMenuState::default(),
        audio_available: true,
        selected_audio: Some(0),
        audio_picker_open: false,
        audio_picker_offset: 0,
        audio_picker_focus: None,
        audio_labels: Arc::default(),
        subtitles_available: true,
        selected_subtitle: Some(0),
        subtitle_picker_open: false,
        subtitle_picker_offset: 0,
        subtitle_picker_focus: None,
        subtitle_labels: Arc::default(),
        status_message: None,
        media_title: None,
        media_info: None,
        help_visible: true,
        help_scroll_offset: 0,
        options: None,
    };

    render_overlay_rgb(
        &mut frame,
        width,
        height,
        width as u16,
        height as u16,
        100,
        help_state.clone(),
        &mut scratch,
        &mut acrylic,
        None,
    );

    assert!(
        frame
            .as_chunks::<3>()
            .0
            .iter()
            .any(|pixel| pixel[2] > 120 && pixel[1] < 150 && pixel[0] < 90)
    );

    let help_only = frame.clone();
    let mut controls_requested = vec![20_u8; (width * height * 3) as usize];
    let mut state = help_state;
    state.visible = true;
    state.media_title = Some(Arc::from("movie.mkv"));
    render_overlay_rgb(
        &mut controls_requested,
        width,
        height,
        width as u16,
        height as u16,
        100,
        state,
        &mut scratch,
        &mut acrylic,
        None,
    );

    assert_eq!(controls_requested, help_only);
}

#[test]
fn playlist_menu_renders_centered_without_bottom_controls() {
    let width = 320;
    let height = 180;
    let mut frame = vec![20_u8; (width * height * 3) as usize];
    let before = frame.clone();
    let mut scratch = String::new();
    let mut acrylic = AcrylicScratch::default();

    render_overlay_rgb(
        &mut frame,
        width,
        height,
        width as u16,
        height as u16,
        100,
        OverlayState {
            position: Duration::from_secs(30),
            duration: Some(Duration::from_secs(120)),
            paused: false,
            visible: true,
            playlist_previous_available: true,
            playlist_next_available: true,
            playlist: super::state::PlaylistMenuState {
                open: true,
                current: 1,
                scroll_offset: 0,
                focus: Some(2),
                labels: Arc::from([
                    Arc::<str>::from("Episode 1.mkv"),
                    Arc::<str>::from("Episode 2.mkv"),
                    Arc::<str>::from("Episode 3.mkv"),
                ]),
            },
            audio_available: true,
            selected_audio: Some(0),
            audio_picker_open: false,
            audio_picker_offset: 0,
            audio_picker_focus: None,
            audio_labels: Arc::default(),
            subtitles_available: true,
            selected_subtitle: Some(0),
            subtitle_picker_open: false,
            subtitle_picker_offset: 0,
            subtitle_picker_focus: None,
            subtitle_labels: Arc::default(),
            status_message: Some(Arc::from("HIDDEN STATUS")),
            media_title: Some(Arc::from("movie.mkv")),
            media_info: None,
            help_visible: false,
            help_scroll_offset: 0,
            options: None,
        },
        &mut scratch,
        &mut acrylic,
        None,
    );

    assert_eq!(
        &frame[..(width * 30 * 3) as usize],
        &before[..(width * 30 * 3) as usize]
    );
    assert_eq!(
        &frame[(width * 150 * 3) as usize..],
        &before[(width * 150 * 3) as usize..]
    );
    assert_ne!(
        &frame[(width * 60 * 3) as usize..(width * 120 * 3) as usize],
        &before[(width * 60 * 3) as usize..(width * 120 * 3) as usize]
    );
    assert!(
        frame
            .as_chunks::<3>()
            .0
            .iter()
            .any(|pixel| pixel[2] > 180 && pixel[1] < 160 && pixel[0] < 100)
    );
}

fn test_metrics(width: u32, height: u32) -> OverlayMetrics {
    test_metrics_with_scale_and_controls(width, height, 100, false, false)
}

fn test_metrics_with_scale_and_controls(
    width: u32,
    height: u32,
    scale_percent: u32,
    audio_available: bool,
    subtitles_available: bool,
) -> OverlayMetrics {
    test_metrics_with_scale_controls_and_terminal_rows(
        width,
        height,
        height as u16,
        scale_percent,
        audio_available,
        subtitles_available,
    )
}

fn test_metrics_with_scale_controls_and_terminal_rows(
    width: u32,
    height: u32,
    terminal_rows: u16,
    scale_percent: u32,
    audio_available: bool,
    subtitles_available: bool,
) -> OverlayMetrics {
    let text_size = text_size(width, height, scale_percent);
    let fallback_text_scale = fallback_text_scale(width, height, scale_percent);
    let text_height = 7 * fallback_text_scale;
    let time_width = time_column_width(None, Some(Duration::from_secs(120)), fallback_text_scale);
    OverlayMetrics::new(
        width,
        height,
        text_size,
        fallback_text_scale,
        text_height,
        width as u16,
        terminal_rows,
        time_width,
        false,
        false,
        audio_available,
        subtitles_available,
    )
}
