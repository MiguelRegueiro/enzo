use super::*;

fn context(width: u32, height: u32) -> OverlayRenderContext {
    OverlayRenderContext {
        width,
        height,
        terminal_cols: 80,
        terminal_rows: 24,
        scale_percent: 100,
    }
}

fn state() -> OptionsMenuState {
    OptionsMenuState {
        preferences: crate::config::PlaybackPreferences::resolve(
            &crate::config::Config::default(),
            None,
            None,
            None,
        ),
        name: "Blue",
        position: 2,
        count: 7,
        color: [68, 80, 239],
        editor: None,
        selected_setting: OptionsSetting::AccentColor,
        ui_scale: 100,
        panel_opacity: 70,
        background_blur: 12,
        hardware_acceleration: Default::default(),
        playback_controls_autohide: 2,
        seconds_editor: None,
        error: None,
    }
}

fn point(x: u32, y: u32) -> OverlayHitPoint {
    OverlayHitPoint {
        x,
        y,
        cell: HitboxRect {
            left: x,
            top: y,
            right: x,
            bottom: y,
        },
    }
}

#[test]
fn only_arrow_buttons_cycle_presets() {
    let context = context(1280, 720);
    let state = state();
    let geometry = geometry(context, &state, &mut None);
    for direction in [-1, 1] {
        let button = geometry.arrow(AccentColor, direction);
        assert_eq!(
            options_action(
                context,
                &state,
                point(button.left + 1, button.top + 1),
                None
            ),
            Some(OptionsAction::CycleAccent(direction))
        );
    }
    let row = geometry.row(AccentColor);
    assert_eq!(
        options_action(
            context,
            &state,
            point((row.left + row.right) / 2, row.top + 1),
            None
        ),
        None
    );
    assert_eq!(
        options_action(
            context,
            &state,
            point(geometry.arrow(AccentColor, -1).right + 1, row.top + 1),
            None
        ),
        None
    );
    assert_eq!(
        options_action(context, &state, point(0, 0), None),
        Some(OptionsAction::Close)
    );
}

#[test]
fn clicking_hex_field_places_caret_at_measured_character() {
    let context = context(1280, 720);
    let mut state = state();
    state.name = "Custom";
    state.editor = Some(HexInputState {
        text: "#123456".into(),
        cursor: 7,
        selected: true,
        focused: true,
    });
    let geometry = geometry(context, &state, &mut None);
    let row = geometry.editor_rect(state.name, &mut None);
    let x = row.left + overlay_text_width(&mut None, "#12", geometry.scale);
    assert_eq!(
        options_action(context, &state, point(x, row.top + 1), None),
        Some(OptionsAction::Cursor(3))
    );
}

#[test]
fn custom_seconds_editor_aligns_with_hex_editor_arrow_gap() {
    let context = context(1280, 720);
    let mut state = state();
    state.name = "Custom";
    state.editor = Some(HexInputState {
        text: "#123456".into(),
        cursor: 7,
        selected: false,
        focused: false,
    });
    state.seconds_editor = Some(SecondsInputState {
        text: "1".into(),
        selected: false,
        focused: false,
    });
    let geometry = geometry(context, &state, &mut None);
    let hex = geometry.editor_rect(state.name, &mut None);
    state.selected_setting = PlaybackControlsAutohide;
    let playback = super::geometry(context, &state, &mut None);
    let seconds = playback.seconds_editor_rect(&mut None);
    assert_eq!(
        geometry.arrow(AccentColor, 1).left - hex.right,
        playback.arrow(PlaybackControlsAutohide, 1).left - seconds.right
    );
}

#[test]
fn focus_surrounds_the_label_and_both_buttons_for_every_setting() {
    let context = context(1280, 720);
    let mut state = state();
    for &setting in SECTIONS.iter().flat_map(|(_, items)| *items) {
        state.selected_setting = setting;
        let geometry = geometry(context, &state, &mut None);
        let focus = geometry.focus_rect(setting);
        assert!(focus.left < geometry.line(0).left);
        assert!(focus.right > geometry.arrow(setting, 1).right);
        let arrow = geometry.arrow(setting, -1);
        assert!(focus.top < arrow.top && focus.bottom > arrow.bottom);
        assert_eq!(
            focus.bottom - focus.top,
            geometry.pitch - 2 * (geometry.pad / 2)
        );
    }
}

#[test]
fn slider_knobs_stay_inside_the_track_endpoints() {
    let track = HitboxRect {
        left: 20,
        right: 120,
        top: 0,
        bottom: 5,
    };
    assert_eq!(slider_handle_x(track, 0, 100), 23);
    assert_eq!(slider_handle_x(track, 100, 100), 117);
}

#[test]
fn ui_scale_arrows_stay_clickable_in_a_short_terminal() {
    let mut context = context(420, 240);
    context.scale_percent = 250;
    let mut state = state();
    state.ui_scale = 200;
    state.selected_setting = OptionsSetting::UiScale;
    let geometry = geometry(context, &state, &mut None);
    let row = geometry.row(UiScale);
    assert!(row.bottom - row.top >= geometry.text_height);
    for direction in [-1, 1] {
        let button = geometry.arrow(UiScale, direction);
        assert_eq!(
            options_action(
                context,
                &state,
                point(button.left + 1, button.top + 1),
                None,
            ),
            Some(OptionsAction::AdjustUiScale(direction)),
        );
    }
}

#[test]
fn panel_sizes_to_content_and_stays_bounded_on_small_canvases() {
    for (width, height) in [(1, 1), (120, 80), (320, 180), (1920, 1080)] {
        let context = context(width, height);
        let state = state();
        let geometry = geometry(context, &state, &mut None);
        assert!(geometry.panel.right <= width);
        assert!(geometry.panel.bottom <= height);
        let mut frame = vec![20; width as usize * height as usize * 3];
        draw_options_menu(
            None,
            &mut frame,
            context,
            &state,
            178,
            12,
            &mut AcrylicScratch::default(),
        );
        if height >= 200 {
            assert_eq!(
                geometry.panel.bottom - geometry.panel.top,
                geometry.pitch * 6 + geometry.pad * 2
            );
        }
    }
}

#[test]
fn acceleration_arrows_are_visible_and_clickable_in_small_windows() {
    for (w, h) in [(320, 180), (420, 240), (1280, 720)] {
        let context = context(w, h);
        let mut state = state();
        state.selected_setting = OptionsSetting::Acceleration;
        let bounds = geometry(context, &state, &mut None);
        let row = bounds.row(Acceleration);
        assert!(row.bottom - row.top >= bounds.text_height);
        for direction in [-1, 1] {
            let arrow = bounds.arrow(Acceleration, direction);
            assert_eq!(
                options_action(context, &state, point(arrow.left + 1, arrow.top + 1), None),
                Some(OptionsAction::CycleAcceleration(direction))
            );
        }
    }
}

#[test]
fn tabs_hit_the_same_position_across_sections() {
    let ctx = context(1280, 720);
    let mut state = state();
    let layout = geometry(ctx, &state, &mut None);
    for (i, (_, settings)) in SECTIONS.iter().enumerate() {
        state.selected_setting = settings[0];
        for j in 0..SECTIONS.len() {
            let tab = layout.tab(j);
            assert_eq!(
                options_action(
                    ctx,
                    &state,
                    point((tab.left + tab.right) / 2, tab.top + 1),
                    None
                ),
                (i != j).then_some(OptionsAction::Section(j as i32 - i as i32))
            );
        }
    }
}

#[test]
fn playback_controls_respect_cli_overrides_and_slider_endpoints() {
    let ctx = context(1280, 720);
    let mut state = state();
    state.selected_setting = VolumeMax;
    let layout = geometry(ctx, &state, &mut None);
    let track = value_track(&layout, VolumeMax);
    let switch = layout.row(AutoplayNext);
    for (p, action) in [
        (
            point((switch.left + switch.right) / 2, switch.top + 1),
            OptionsAction::ToggleAutoplay,
        ),
        (
            point(track.left, track.top + 1),
            OptionsAction::SetVolumeMax(MIN_VOLUME_MAX),
        ),
        (
            point(track.right - 1, track.top + 1),
            OptionsAction::SetVolumeMax(MAX_VOLUME_MAX),
        ),
    ] {
        assert_eq!(options_action(ctx, &state, p, None), Some(action));
        let mut locked = state.clone();
        locked.preferences.volume_overridden = true;
        locked.preferences.autoplay_overridden = true;
        assert_eq!(options_action(ctx, &locked, p, None), None);
    }
}
