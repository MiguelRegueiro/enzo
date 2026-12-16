use std::ffi::OsStr;

use super::*;

#[test]
fn passthrough_targets_the_current_tmux_pane_when_available() {
    assert_eq!(
        allow_passthrough_args(Some(OsStr::new("%7"))),
        vec![
            "set-option",
            "-p",
            "-q",
            "-t",
            "%7",
            "allow-passthrough",
            "on"
        ]
    );
}

#[test]
fn passthrough_falls_back_to_tmux_current_pane_resolution() {
    assert_eq!(
        allow_passthrough_args(None),
        vec!["set-option", "-p", "-q", "allow-passthrough", "on"]
    );
    assert_eq!(
        allow_passthrough_args(Some(OsStr::new(""))),
        vec!["set-option", "-p", "-q", "allow-passthrough", "on"]
    );
}

#[test]
fn ghostty_detection_accepts_either_terminal_identifier() {
    assert!(is_ghostty_or_rio("xterm-ghostty", ""));
    assert!(is_ghostty_or_rio("xterm-256color", "Ghostty"));
    assert!(!is_ghostty_or_rio("xterm-256color", ""));
    assert!(!is_ghostty_or_rio("xterm", "not-ghostty"));
}

#[test]
fn rio_detection_accepts_either_terminal_identifier() {
    assert!(is_ghostty_or_rio("rio", ""));
    assert!(is_ghostty_or_rio("xterm-256color", "Rio"));
    assert!(!is_ghostty_or_rio("xterm", "trio"));
}
