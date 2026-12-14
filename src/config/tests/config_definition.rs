use super::*;

#[test]
fn defaults_match_existing_playback_behavior() {
    assert_eq!(
        Config::default(),
        Config {
            volume_max: 100,
            resume: true,
            autoplay_next: true,
            accent_color: DEFAULT_ACCENT_COLOR,
            custom_accent_color: None,
            ui_scale: 100,
            panel_opacity: DEFAULT_PANEL_OPACITY,
            background_blur: DEFAULT_BACKGROUND_BLUR,
            playback_controls_autohide: DEFAULT_PLAYBACK_CONTROLS_AUTOHIDE,
            custom_playback_controls_autohide: None,
        }
    );
}

#[test]
fn partial_config_overrides_defaults() {
    let config = Config::from_str("volume_max = 220\nresume = false\naccent_color = \"#1aB2c3\"\n")
        .expect("valid config should parse");

    assert_eq!(config.volume_max, 220);
    assert_eq!(config.ui_scale, 100);
    assert!(!config.resume);
    assert!(config.autoplay_next);
    assert_eq!(config.accent_color, [0x1a, 0xb2, 0xc3]);
}

#[test]
fn config_rejects_invalid_values_and_unknown_keys() {
    for contents in [
        "volume_max = 99\n",
        "volume_max = 1001\n",
        "resum = true\n",
        "accent_color = \"ef4444\"\n",
        "accent_color = \"#abcd\"\n",
        "accent_color = \"#gg0000\"\n",
        "accent_color = #ef4444\n",
        "custom_accent_color = \"#invalid\"\n",
        "ui_scale = 49\n",
        "ui_scale = 201\n",
        "panel_opacity = 101\n",
        "background_blur = 25\n",
        "playback_controls_autohide = 10000\n",
        "custom_playback_controls_autohide = 0\n",
        "custom_playback_controls_autohide = 10000\n",
    ] {
        assert!(Config::from_str(contents).is_err(), "contents: {contents}");
    }
}
