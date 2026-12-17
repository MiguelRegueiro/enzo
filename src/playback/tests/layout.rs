use super::*;

#[test]
fn target_caps_large_sources_at_1080p() {
    let target = target_for_bounds(3840, 2160, 3840, 2160);
    assert_eq!(target.width, 1920);
    assert_eq!(target.height, 1080);
}

#[test]
fn target_upscales_small_sources_to_the_display_bounds() {
    let target = target_for_bounds(1280, 720, 3840, 2160);
    assert_eq!(target.width, 1920);
    assert_eq!(target.height, 1080);
}

#[test]
fn target_preserves_aspect_inside_1080p_cap() {
    let target = target_for_bounds(2560, 1080, 3840, 2160);
    assert_eq!(target.width, 1920);
    assert_eq!(target.height, 810);
}

#[test]
fn canvas_uses_terminal_letterbox_space() {
    let canvas = canvas_for_terminal(1280, 536, 80, 24, 1920, 1080);
    assert_eq!(
        canvas,
        CanvasFrame {
            width: 1920,
            height: 1080,
            terminal_width: 1920,
            terminal_height: 1080,
            video_x: 0,
            video_y: 138,
            video_width: 1920,
            video_height: 804,
            overlay_scale_percent: 100,
            area: ImageArea {
                x: 0,
                y: 0,
                cols: 80,
                rows: 24,
            },
        }
    );
}

#[test]
fn canvas_caps_high_density_terminals() {
    let canvas = canvas_for_terminal(1280, 536, 120, 40, 2880, 1800);
    assert_eq!(
        canvas,
        CanvasFrame {
            width: 1920,
            height: 1200,
            terminal_width: 2880,
            terminal_height: 1800,
            video_x: 0,
            video_y: 198,
            video_width: 1920,
            video_height: 804,
            overlay_scale_percent: 120,
            area: ImageArea {
                x: 0,
                y: 0,
                cols: 120,
                rows: 40,
            },
        }
    );
}

#[test]
fn video_only_canvas_preserves_placement_and_letterbox_at_native_resolution() {
    for (width, height, expected) in [
        (1920, 1080, (1280, 720, 0, 0)),
        (1920, 1200, (1280, 800, 0, 40)),
        (1920, 900, (1536, 720, 128, 0)),
    ] {
        let canvas = canvas_for_terminal(1280, 720, 120, 40, width, height);
        let smaller = canvas.at_video_size(TargetFrame {
            width: 1280,
            height: 720,
        });
        assert_eq!(
            (
                smaller.width,
                smaller.height,
                smaller.video_x,
                smaller.video_y
            ),
            expected
        );
        assert_eq!((smaller.video_width, smaller.video_height), (1280, 720));
        assert_eq!(smaller.area, canvas.area);
        assert!(smaller.frame_len() <= canvas.frame_len());
    }
}

#[test]
fn video_only_canvas_does_not_enlarge_during_a_resize() {
    let canvas = canvas_for_terminal(1280, 720, 80, 24, 640, 360);
    assert_eq!(
        canvas.at_video_size(TargetFrame {
            width: 1280,
            height: 720
        }),
        canvas
    );
}

#[test]
fn scaled_info_preserves_display_size_and_rejects_tiny_text() {
    let source = TargetFrame {
        width: 1280,
        height: 720,
    };
    let canvas = canvas_for_terminal(source.width, source.height, 120, 40, 1920, 1200);
    let native = canvas.at_video_size(source);
    assert_eq!(canvas.scale_for_width(120, native.width), 80);
    assert_eq!(canvas.scale_for_width(120, canvas.width), 120);
    assert!(canvas.can_scale_info(source, 120));
    assert!(canvas.can_scale_info(source, 100));
    assert!(!canvas.can_scale_info(source, 80));
    assert!(!canvas.can_scale_info(
        TargetFrame {
            width: 640,
            height: 360
        },
        120
    ));
}

#[test]
fn history_uses_native_qhd_without_changing_playback_or_cell_placement() {
    let playback = canvas_for_terminal(16, 9, 200, 60, 2560, 1440);
    let history = playback.for_history();
    assert_eq!((playback.width, playback.height), (1920, 1080));
    assert_eq!((history.width, history.height), (2560, 1440));
    assert_eq!(history.area, playback.area);
    assert_eq!(history.ui_scale_percent(100), 151);
    let large = canvas_for_terminal(16, 9, 300, 90, 3840, 2160).for_history();
    assert_eq!((large.width, large.height), (2560, 1440));
}
