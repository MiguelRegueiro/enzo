mod image_geometry;
mod kitty_graphics;
mod terminal_detection;
mod terminal_mode;

pub(crate) use image_geometry::{ImageArea, terminal_pixel_size};
pub(crate) use kitty_graphics::{
    KITTY_IMAGE_IDS, KITTY_PLACEMENT_ID, KittyFramePlacement, PixelFormat, clear_screen_and_images,
    write_kitty_frame,
};
pub(crate) use terminal_detection::{
    enable_tmux_passthrough, inside_tmux, looks_like_ghostty, looks_like_kitty,
};
pub(crate) use terminal_mode::TerminalGuard;
