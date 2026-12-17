use super::*;

#[test]
fn arrow_keys_map_to_fixed_seek_durations() {
    assert_eq!(seek_seconds_for_key(&KeyCode::Left), Some(-5));
    assert_eq!(seek_seconds_for_key(&KeyCode::Right), Some(5));
    assert_eq!(seek_seconds_for_key(&KeyCode::Down), Some(-60));
    assert_eq!(seek_seconds_for_key(&KeyCode::Up), Some(60));
}

#[test]
fn non_seek_keys_have_no_seek_duration() {
    assert_eq!(seek_seconds_for_key(&KeyCode::Char('q')), None);
    assert_eq!(seek_seconds_for_key(&KeyCode::Enter), None);
}

#[test]
fn open_and_settings_have_distinct_keys() {
    assert_eq!(
        playback_command_for_key(&KeyCode::Char('o')),
        PlaybackCommand::OpenFile
    );
    assert_eq!(
        playback_command_for_key(&KeyCode::Char('S')),
        PlaybackCommand::ToggleOptions
    );
    assert_eq!(
        playback_command_for_key(&KeyCode::Char('s')),
        PlaybackCommand::ToggleSubtitlePicker
    );
}

#[test]
fn only_vertical_arrows_drive_picker_navigation() {
    assert_eq!(picker_direction_for_key(&KeyCode::Up), Some(-1));
    assert_eq!(picker_direction_for_key(&KeyCode::Down), Some(1));
    assert_eq!(picker_direction_for_key(&KeyCode::Left), None);
    assert_eq!(picker_direction_for_key(&KeyCode::Right), None);
}

#[test]
fn volume_keys_map_to_two_percent_steps() {
    assert_eq!(volume_steps_for_key(&KeyCode::Char('9')), Some(-1));
    assert_eq!(volume_steps_for_key(&KeyCode::Char('0')), Some(1));
    assert_eq!(volume_steps_for_key(&KeyCode::Char('m')), None);
}

#[test]
fn wheel_input_does_not_interrupt_keyboard_seek() {
    assert!(PlaybackMouse::Down { column: 1, row: 1 }.interrupts_keyboard_seek());
    assert!(PlaybackMouse::Drag { column: 1, row: 1 }.interrupts_keyboard_seek());
    assert!(PlaybackMouse::Up { column: 1, row: 1 }.interrupts_keyboard_seek());
    assert!(!PlaybackMouse::ScrollUp.interrupts_keyboard_seek());
    assert!(!PlaybackMouse::ScrollDown.interrupts_keyboard_seek());
}

#[test]
fn playback_keys_map_to_commands() {
    assert_eq!(
        playback_command_for_key(&KeyCode::Char('a')),
        PlaybackCommand::ToggleAudioPicker
    );
    assert_eq!(
        playback_command_for_key(&KeyCode::Char('s')),
        PlaybackCommand::ToggleSubtitlePicker
    );
    assert_eq!(
        playback_command_for_key(&KeyCode::Char('p')),
        PlaybackCommand::TogglePlaylistMenu
    );
    assert_eq!(
        playback_command_for_key(&KeyCode::Char('v')),
        PlaybackCommand::ToggleSubtitles
    );
    assert_eq!(
        playback_command_for_key(&KeyCode::Enter),
        PlaybackCommand::ConfirmPicker
    );
    assert_eq!(
        playback_command_for_key(&KeyCode::PageUp),
        PlaybackCommand::PlaylistPrevious
    );
    assert_eq!(
        playback_command_for_key(&KeyCode::PageDown),
        PlaybackCommand::PlaylistNext
    );
    assert_eq!(
        playback_command_for_key(&KeyCode::Home),
        PlaybackCommand::PlaylistFirst
    );
    assert_eq!(
        playback_command_for_key(&KeyCode::End),
        PlaybackCommand::PlaylistLast
    );
    assert_eq!(
        playback_command_for_key(&KeyCode::Char('[')),
        PlaybackCommand::None
    );
    assert_eq!(
        playback_command_for_key(&KeyCode::Char(']')),
        PlaybackCommand::None
    );
    assert_eq!(
        playback_command_for_key(&KeyCode::Char('Q')),
        PlaybackCommand::QuitWithoutSaving
    );
    assert_eq!(
        playback_command_for_key(&KeyCode::Char('?')),
        PlaybackCommand::ToggleHelp
    );
    assert_eq!(
        playback_command_for_key(&KeyCode::Esc),
        PlaybackCommand::CloseTransientUi
    );
}

#[test]
fn plain_r_returns_to_recently_watched() {
    assert_eq!(
        playback_command_for_event(&KeyEvent::new(KeyCode::Char('r'), KeyModifiers::NONE)),
        PlaybackCommand::ReturnToRecentlyWatched
    );
    assert_eq!(
        playback_command_for_event(&KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL)),
        PlaybackCommand::None
    );
    assert_eq!(
        playback_command_for_event(&KeyEvent::new(KeyCode::Char('w'), KeyModifiers::NONE)),
        PlaybackCommand::None
    );
}

#[test]
fn ctrl_c_maps_to_close_without_reserving_plain_c() {
    assert_eq!(
        playback_command_for_event(&KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL,)),
        PlaybackCommand::CloseTransientUi
    );
    assert_eq!(
        playback_command_for_event(&KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE)),
        PlaybackCommand::None
    );
}

#[test]
fn options_input_keeps_hex_keys_out_of_playback_commands() {
    for ch in ['a', 'c', '9', '0', 'q', 'o', '#'] {
        assert_eq!(
            options_input(&KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE)),
            Some(OptionsInput::Character(ch))
        );
    }
    assert_eq!(
        options_input(&KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
        Some(OptionsInput::Close)
    );
    assert_eq!(
        options_input(&KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
        Some(OptionsInput::Close)
    );
    assert_eq!(
        options_input(&KeyEvent::new(KeyCode::Char('a'), KeyModifiers::ALT)),
        None
    );
}

#[test]
fn control_keys_map_to_hex_word_editing() {
    for (key, expected) in [
        (KeyCode::Left, OptionsInput::Home),
        (KeyCode::Right, OptionsInput::End),
        (KeyCode::Backspace, OptionsInput::DeleteToStart),
        (KeyCode::Char('w'), OptionsInput::DeleteToStart),
        (KeyCode::Delete, OptionsInput::DeleteToEnd),
    ] {
        assert_eq!(
            options_input(&KeyEvent::new(key, KeyModifiers::CONTROL)),
            Some(expected)
        );
    }
}

#[test]
fn options_navigation_maps_vertical_keys_to_settings() {
    assert_eq!(
        options_input(&KeyEvent::new(KeyCode::Up, KeyModifiers::NONE)),
        Some(OptionsInput::Navigate(-1))
    );
    assert_eq!(
        options_input(&KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)),
        Some(OptionsInput::Navigate(1))
    );
}

#[test]
fn rapid_help_toggles_preserve_open_close_parity() {
    use PlaybackCommand::{None, ToggleHelp};
    let help = playback_command_for_key(&KeyCode::Char('?'));
    let mut pending = None;
    for expected in [ToggleHelp, None, ToggleHelp, None] {
        pending = merge_command(pending, help);
        assert_eq!(pending, expected);
    }
}

#[test]
fn settings_wheel_navigates_rows_and_shift_wheel_adjusts_values() {
    use MouseEventKind::*;
    let input =
        |kind, modifiers| wheel_key(kind, modifiers).and_then(|code| options_input(&code.into()));
    for (vertical, horizontal, step) in [(ScrollUp, ScrollLeft, -1), (ScrollDown, ScrollRight, 1)] {
        assert_eq!(
            input(vertical, KeyModifiers::NONE),
            Some(OptionsInput::Navigate(step))
        );
        assert_eq!(
            input(vertical, KeyModifiers::SHIFT),
            Some(OptionsInput::Cycle(step))
        );
        assert_eq!(
            input(horizontal, KeyModifiers::NONE),
            Some(OptionsInput::Cycle(step))
        );
    }
    assert_eq!(input(Moved, KeyModifiers::NONE), None);
    assert_eq!(input(Down(MouseButton::Left), KeyModifiers::NONE), None);
}

#[test]
fn settings_tabs_accept_both_shift_tab_encodings() {
    for (code, modifiers, step) in [
        (KeyCode::Tab, KeyModifiers::NONE, 1),
        (KeyCode::Tab, KeyModifiers::SHIFT, -1),
        (KeyCode::BackTab, KeyModifiers::SHIFT, -1),
    ] {
        assert_eq!(
            options_input(&KeyEvent::new(code, modifiers)),
            Some(OptionsInput::Section(step))
        );
    }
}

#[test]
fn settings_space_ignores_key_repeats() {
    let mut key = KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE);
    assert_eq!(options_input(&key), Some(OptionsInput::Character(' ')));
    key.kind = KeyEventKind::Repeat;
    assert_eq!(options_input(&key), None);
}
