use anyhow::{Result, bail};

use crate::terminal::{enable_tmux_passthrough, inside_tmux, is_supported_terminal};

pub(super) fn require_supported_terminal(force: bool) -> Result<()> {
    if !force && !is_supported_terminal() {
        bail!(
            "Unrecognized terminal. Pass --force to bypass detection if it supports the Kitty graphics protocol."
        );
    }
    Ok(())
}

pub(super) fn prepare_tmux_passthrough() {
    if inside_tmux() {
        enable_tmux_passthrough();
    }
}

#[cfg(test)]
#[path = "tests/terminal_preflight.rs"]
mod tests;
