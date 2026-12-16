use super::{
    centered_picker_offset_for_focus, close_help_on_outside_click, picker_owns_scroll,
    transient_ui_is_visible,
};

#[test]
fn an_open_track_picker_owns_mouse_wheel_input() {
    assert!(picker_owns_scroll(true, false));
    assert!(picker_owns_scroll(false, true));
    assert!(picker_owns_scroll(true, true));
    assert!(!picker_owns_scroll(false, false));
}

#[test]
fn outside_click_closes_help_and_resets_scroll() {
    let mut help_visible = true;
    let mut help_scroll_offset = 3;

    assert!(close_help_on_outside_click(
        &mut help_visible,
        &mut help_scroll_offset
    ));
    assert!(!help_visible);
    assert_eq!(help_scroll_offset, 0);
}

#[test]
fn scrub_preview_counts_as_transient_ui_state() {
    assert!(transient_ui_is_visible(
        false, false, false, false, None, None, true
    ));
    assert!(transient_ui_is_visible(
        false, true, false, false, None, None, false
    ));
}

#[test]
fn playlist_focus_opens_centered_when_space_allows() {
    assert_eq!(centered_picker_offset_for_focus(10, 30, 9), 6);
    assert_eq!(centered_picker_offset_for_focus(1, 30, 9), 0);
    assert_eq!(centered_picker_offset_for_focus(29, 30, 9), 21);
}

#[test]
fn picker_focus_moves_one_row_even_when_the_list_fits() {
    use super::{moved_picker_focus, picker_offset_for_focus};
    let next = moved_picker_focus(Some(1), 1, 3).unwrap();
    assert_eq!(next, 2);
    assert_eq!(picker_offset_for_focus(0, next, 3, 3), 0);
    assert_eq!(picker_offset_for_focus(0, next, 3, 2), 1);
    assert_eq!(moved_picker_focus(Some(next), 1, 3), Some(2));
    assert_eq!(moved_picker_focus(Some(next), -1, 3), Some(1));
}
