use std::time::Duration;

use anyhow::{Context, Result};
use crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};

const INPUT_EVENTS_PER_TICK: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PlaybackCommand {
    None,
    Quit,
    QuitWithoutSaving,
    ReturnToRecentlyWatched,
    TogglePause,
    ToggleMute,
    ToggleSubtitles,
    ToggleAudioPicker,
    ToggleSubtitlePicker,
    TogglePlaylistMenu,
    ShowMediaInfo,
    ToggleMediaInfo,
    ToggleHelp,
    ToggleOptions,
    OpenFile,
    CloseTransientUi,
    ConfirmPicker,
    PlaylistPrevious,
    PlaylistNext,
    PlaylistFirst,
    PlaylistLast,
    AdjustVolume { steps: i32 },
    SeekBySeconds { seconds: i32, picker_direction: i32 },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PlaybackInput {
    pub(crate) command: PlaybackCommand,
    pub(crate) mouse_activity: bool,
    pub(crate) mouse_events: Vec<PlaybackMouse>,
    pub(crate) text: Option<String>,
    pub(crate) options_event: Option<OptionsInput>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum OptionsInput {
    Cycle(i32),
    Navigate(i32),
    Section(i32),
    Confirm,
    Close,
    Character(char),
    Backspace,
    Delete,
    Home,
    End,
    SelectAll,
    DeleteToStart,
    DeleteToEnd,
    Paste(String),
}

pub(crate) fn wheel_key(kind: MouseEventKind, modifiers: KeyModifiers) -> Option<KeyCode> {
    let shifted = modifiers.contains(KeyModifiers::SHIFT);
    match kind {
        MouseEventKind::ScrollUp => Some(if shifted { KeyCode::Left } else { KeyCode::Up }),
        MouseEventKind::ScrollDown => Some(if shifted {
            KeyCode::Right
        } else {
            KeyCode::Down
        }),
        MouseEventKind::ScrollLeft => Some(KeyCode::Left),
        MouseEventKind::ScrollRight => Some(KeyCode::Right),
        _ => None,
    }
}

pub(crate) fn options_input(key: &KeyEvent) -> Option<OptionsInput> {
    if key.code == KeyCode::Char(' ') && key.kind == KeyEventKind::Repeat {
        return None;
    }
    if playback_command_for_event(key) == PlaybackCommand::CloseTransientUi {
        return Some(OptionsInput::Close);
    }
    if key.modifiers == KeyModifiers::CONTROL {
        return match key.code {
            KeyCode::Char('a') => Some(OptionsInput::SelectAll),
            KeyCode::Left => Some(OptionsInput::Home),
            KeyCode::Right => Some(OptionsInput::End),
            // Some terminals encode Ctrl+Backspace as Ctrl+W.
            KeyCode::Backspace | KeyCode::Char('w') => Some(OptionsInput::DeleteToStart),
            KeyCode::Delete => Some(OptionsInput::DeleteToEnd),
            _ => None,
        };
    }
    if key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
    {
        return None;
    }
    match key.code {
        KeyCode::Left => Some(OptionsInput::Cycle(-1)),
        KeyCode::Right => Some(OptionsInput::Cycle(1)),
        KeyCode::BackTab => Some(OptionsInput::Section(-1)),
        KeyCode::Tab => Some(OptionsInput::Section(
            if key.modifiers.contains(KeyModifiers::SHIFT) {
                -1
            } else {
                1
            },
        )),
        KeyCode::Up => Some(OptionsInput::Navigate(-1)),
        KeyCode::Down => Some(OptionsInput::Navigate(1)),
        KeyCode::Enter => Some(OptionsInput::Confirm),
        KeyCode::Backspace => Some(OptionsInput::Backspace),
        KeyCode::Delete => Some(OptionsInput::Delete),
        KeyCode::Home => Some(OptionsInput::Home),
        KeyCode::End => Some(OptionsInput::End),
        KeyCode::Char(ch) => Some(OptionsInput::Character(ch)),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PlaybackMouse {
    Down { column: u16, row: u16 },
    Drag { column: u16, row: u16 },
    Up { column: u16, row: u16 },
    ScrollUp,
    ScrollDown,
}

impl PlaybackMouse {
    pub(crate) fn interrupts_keyboard_seek(self) -> bool {
        !matches!(self, PlaybackMouse::ScrollUp | PlaybackMouse::ScrollDown)
    }
}

fn seek_seconds_for_key(key: &KeyCode) -> Option<i32> {
    match key {
        KeyCode::Left => Some(-5),
        KeyCode::Right => Some(5),
        KeyCode::Down => Some(-60),
        KeyCode::Up => Some(60),
        _ => None,
    }
}

fn picker_direction_for_key(key: &KeyCode) -> Option<i32> {
    match key {
        KeyCode::Up => Some(-1),
        KeyCode::Down => Some(1),
        _ => None,
    }
}

fn volume_steps_for_key(key: &KeyCode) -> Option<i32> {
    match key {
        KeyCode::Char('9') => Some(-1),
        KeyCode::Char('0') => Some(1),
        _ => None,
    }
}

fn playback_command_for_key(key: &KeyCode) -> PlaybackCommand {
    match key {
        KeyCode::Char('q') => PlaybackCommand::Quit,
        KeyCode::Char('Q') => PlaybackCommand::QuitWithoutSaving,
        KeyCode::Char(' ') => PlaybackCommand::TogglePause,
        KeyCode::Char('m') => PlaybackCommand::ToggleMute,
        KeyCode::Char('v') => PlaybackCommand::ToggleSubtitles,
        KeyCode::Char('a') => PlaybackCommand::ToggleAudioPicker,
        KeyCode::Char('s') => PlaybackCommand::ToggleSubtitlePicker,
        KeyCode::Char('p') => PlaybackCommand::TogglePlaylistMenu,
        KeyCode::Char('i') => PlaybackCommand::ShowMediaInfo,
        KeyCode::Char('I') => PlaybackCommand::ToggleMediaInfo,
        KeyCode::Char('?') => PlaybackCommand::ToggleHelp,
        KeyCode::Char('S') => PlaybackCommand::ToggleOptions,
        KeyCode::Char('o') => PlaybackCommand::OpenFile,
        KeyCode::Esc => PlaybackCommand::CloseTransientUi,
        KeyCode::Enter => PlaybackCommand::ConfirmPicker,
        KeyCode::PageUp => PlaybackCommand::PlaylistPrevious,
        KeyCode::PageDown => PlaybackCommand::PlaylistNext,
        KeyCode::Home => PlaybackCommand::PlaylistFirst,
        KeyCode::End => PlaybackCommand::PlaylistLast,
        _ => PlaybackCommand::None,
    }
}

fn playback_command_for_event(key: &KeyEvent) -> PlaybackCommand {
    if key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char('c')) {
        PlaybackCommand::CloseTransientUi
    } else if key.code == KeyCode::Char('r') && key.modifiers.is_empty() {
        PlaybackCommand::ReturnToRecentlyWatched
    } else {
        playback_command_for_key(&key.code)
    }
}

fn merge_command(pending: PlaybackCommand, next: PlaybackCommand) -> PlaybackCommand {
    use PlaybackCommand::{None, ToggleHelp};
    match (pending, next) {
        (pending, None) => pending,
        // A quick open and close can arrive in the same terminal read.
        (ToggleHelp, ToggleHelp) => None,
        (_, next) => next,
    }
}

pub(crate) fn read_input_events(options_open: bool) -> Result<PlaybackInput> {
    let mut input = PlaybackInput {
        command: PlaybackCommand::None,
        mouse_activity: false,
        mouse_events: Vec::new(),
        text: None,
        options_event: None,
    };
    let mut seek_seconds = 0_i32;
    let mut picker_direction = 0_i32;
    let mut volume_steps = 0_i32;
    // Passive movement can keep the terminal queue continuously non-empty.
    // Bound each drain so input can never starve frame delivery or UI expiry.
    for _ in 0..INPUT_EVENTS_PER_TICK {
        // The EOF-aware crossterm tty backend skips even buffered events
        // for a zero timeout. Keep the input budget well below one millisecond.
        if !event::poll(Duration::from_micros(20)).context("failed to poll terminal input")? {
            break;
        }
        match event::read().context("failed to read terminal input")? {
            Event::Key(key) => {
                if !matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) {
                    continue;
                }
                if options_open {
                    if let Some(event) = options_input(&key) {
                        input.options_event = Some(event);
                        // Process each input before reading the next: opening/closing
                        // an editor or menu changes who owns subsequent keys.
                        break;
                    }
                    continue;
                }
                let command = playback_command_for_event(&key);
                if matches!(
                    command,
                    PlaybackCommand::ToggleOptions | PlaybackCommand::OpenFile
                ) {
                    input.command = command;
                    break;
                }
                if matches!(
                    command,
                    PlaybackCommand::Quit
                        | PlaybackCommand::QuitWithoutSaving
                        | PlaybackCommand::ReturnToRecentlyWatched
                ) {
                    input.command = command;
                    return Ok(input);
                }
                input.command = merge_command(input.command, command);
                if let Some(seconds) = seek_seconds_for_key(&key.code) {
                    seek_seconds = seek_seconds.saturating_add(seconds);
                }
                if let Some(direction) = picker_direction_for_key(&key.code) {
                    picker_direction = picker_direction.saturating_add(direction);
                }
                if let Some(steps) = volume_steps_for_key(&key.code) {
                    volume_steps = volume_steps.saturating_add(steps);
                }
            }
            Event::Mouse(mouse) => {
                input.mouse_activity = true;
                if let Some(key) = wheel_key(mouse.kind, mouse.modifiers) {
                    if options_open {
                        input.options_event = options_input(&key.into());
                        break;
                    }
                    match key {
                        KeyCode::Up => input.mouse_events.push(PlaybackMouse::ScrollUp),
                        KeyCode::Down => input.mouse_events.push(PlaybackMouse::ScrollDown),
                        _ => {}
                    }
                    continue;
                }
                match mouse.kind {
                    MouseEventKind::Down(MouseButton::Left) => {
                        input.mouse_events.push(PlaybackMouse::Down {
                            column: mouse.column,
                            row: mouse.row,
                        });
                    }
                    MouseEventKind::Drag(MouseButton::Left) => {
                        input.mouse_events.push(PlaybackMouse::Drag {
                            column: mouse.column,
                            row: mouse.row,
                        });
                    }
                    MouseEventKind::Up(MouseButton::Left) => {
                        input.mouse_events.push(PlaybackMouse::Up {
                            column: mouse.column,
                            row: mouse.row,
                        });
                    }
                    MouseEventKind::Down(MouseButton::Right) => {
                        input.command = PlaybackCommand::TogglePause;
                    }
                    _ => {}
                }
                if options_open && !matches!(mouse.kind, MouseEventKind::Moved) {
                    break;
                }
            }
            Event::Paste(text) => {
                if options_open {
                    input.options_event = Some(OptionsInput::Paste(text));
                    break;
                } else {
                    input.text = Some(text);
                }
            }
            _ => {}
        }
    }

    if input.command == PlaybackCommand::None {
        if seek_seconds != 0 {
            input.command = PlaybackCommand::SeekBySeconds {
                seconds: seek_seconds,
                picker_direction,
            };
        } else if volume_steps != 0 {
            input.command = PlaybackCommand::AdjustVolume {
                steps: volume_steps,
            };
        }
    }

    Ok(input)
}

#[cfg(test)]
#[path = "tests/terminal_input.rs"]
mod tests;
