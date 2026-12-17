use super::{
    PlaybackOptions, layout::terminal_target_and_canvas, options::OptionsMenu,
    pointer::canvas_position,
};
use crate::{
    cli::{OptionsInput, choose_file, options_input, wheel_key},
    font::{FontRenderer, FontSystem},
    media_source::media_path_from_drop_text,
    overlay::{
        OverlayRenderContext,
        recently_watched::{Hit, RecentlyWatched},
    },
    resume::history,
    terminal::{
        KITTY_IMAGE_IDS, KITTY_PLACEMENT_ID, KittyFramePlacement, PixelFormat,
        clear_screen_and_images, write_kitty_frame,
    },
};
use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, MouseButton, MouseEventKind};
use std::{
    io::{self, BufWriter, Write},
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};

pub(super) fn select_media(
    options: &mut PlaybackOptions,
    fonts: &FontSystem,
) -> Result<Option<PathBuf>> {
    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    let mut status = None;
    let mut entries = if options.resume_enabled {
        history::list().unwrap_or_else(|e| {
            status = Some(format!("Cannot load history: {e}"));
            vec![]
        })
    } else {
        vec![]
    };
    let (tx, rx) = mpsc::channel();
    let work = entries.clone();
    std::thread::spawn(move || {
        for e in work {
            if let Some(image) = e.load_image()
                && tx.send((e.path, image)).is_err()
            {
                break;
            }
        }
    });
    let mut font = FontRenderer::open_ui(fonts);
    let mut menu = OptionsMenu::from_options(options);
    let (mut first, mut selected) = (0, 0);
    let mut help: Option<usize> = None;
    let mut dirty = true;
    let mut navigation_started: Option<Instant> = None;
    let mut last_draw = Instant::now();
    let mut cached = None;
    let mut previous = None;
    let mut sequence = vec![];
    clear_screen_and_images(&mut out)?;
    let path = loop {
        if crate::runtime::shutdown_requested() {
            return Ok(None);
        }
        for (path, image) in rx.try_iter() {
            if let Some(e) = entries.iter_mut().find(|e| e.path == path) {
                cached = None;
                e.image = image;
                dirty = true;
            }
        }
        let (_, canvas) = terminal_target_and_canvas(16, 9);
        let context = OverlayRenderContext {
            width: canvas.width,
            height: canvas.height,
            terminal_cols: canvas.area.cols,
            terminal_rows: canvas.area.rows,
            scale_percent: canvas.ui_scale_percent(menu.ui_scale),
        };
        let screen =
            RecentlyWatched::new(context, first, selected, entries.len(), menu.panel_opacity);
        first = screen.first;
        // Drain queued navigation before sending another full terminal image.
        // Bound each batch so sustained input still produces visible updates.
        let batching = if let Some(start) = navigation_started {
            let frame_wait =
                Duration::from_secs_f64(1.0 / 60.0).saturating_sub(last_draw.elapsed());
            (start.elapsed() < Duration::from_millis(8) || !frame_wait.is_zero())
                && event::poll(frame_wait)?
        } else {
            false
        };
        if !batching
            && (dirty || (!entries.is_empty() && last_draw.elapsed() >= Duration::from_secs(60)))
        {
            let plain = menu.state.is_none() && help.is_none() && status.is_none();
            if !plain || navigation_started.is_none() {
                cached = None;
            }
            last_draw = Instant::now();
            let frame = screen.draw(
                font.as_mut(),
                &entries,
                selected,
                menu.preview_color(),
                menu.overlay_state().as_ref(),
                status.as_deref(),
                help.as_mut().map(|offset| (offset, menu.background_blur)),
                cached.as_ref(),
            );
            let image_id = KITTY_IMAGE_IDS[usize::from(previous == Some(KITTY_IMAGE_IDS[0]))];
            write_kitty_frame(
                PixelFormat::Rgba,
                &mut out,
                KittyFramePlacement {
                    image_id,
                    placement_id: KITTY_PLACEMENT_ID,
                    z_index: 0,
                    previous_image_id: previous,
                    width: canvas.width,
                    height: canvas.height,
                    area: canvas.area,
                },
                &frame.pixels,
                &mut sequence,
            )?;
            out.flush()?;
            cached = plain.then_some(frame);
            previous = Some(image_id);
            dirty = false;
        }
        if !batching {
            navigation_started = None;
        }
        if !batching && !event::poll(Duration::from_millis(80))? {
            continue;
        }
        let event = match event::read()? {
            Event::Mouse(m) => wheel_key(m.kind, m.modifiers)
                .map(|code| Event::Key(code.into()))
                .unwrap_or(Event::Mouse(m)),
            event => event,
        };
        let code = match event {
            Event::Resize(..) => {
                cached = None;
                dirty = true;
                continue;
            }
            Event::Key(k) if k.kind != KeyEventKind::Release => {
                if menu.state.is_some() {
                    if let Some(input) = options_input(&k) {
                        dirty = true;
                        if menu.input(input).is_some() {
                            return Ok(None);
                        }
                    }
                    continue;
                }
                if k.kind == KeyEventKind::Repeat
                    && !matches!(
                        k.code,
                        KeyCode::Up | KeyCode::Down | KeyCode::Char('j' | 'k')
                    )
                {
                    continue;
                }
                k.code
            }
            Event::Paste(text) => {
                dirty = true;
                if menu.state.is_some() {
                    menu.input(OptionsInput::Paste(text));
                    continue;
                }
                match media_path_from_drop_text(&text) {
                    Ok(p) => break p,
                    Err(e) => status = Some(e.to_string()),
                }
                continue;
            }
            Event::Mouse(m) => match m.kind {
                MouseEventKind::Drag(MouseButton::Left) if menu.state.is_some() => {
                    if let Some(p) = canvas_position(m.column, m.row, canvas)
                        && let Some(Hit::Menu(
                            action @ crate::overlay::OptionsAction::SetVolumeMax(_),
                        )) = screen.hit(p, menu.state.as_ref(), font.as_mut(), entries.len())
                    {
                        menu.action(action);
                        dirty = true;
                    }
                    continue;
                }
                MouseEventKind::Down(MouseButton::Left) => {
                    if help.take().is_some() {
                        dirty = true;
                        continue;
                    }
                    let Some(p) = canvas_position(m.column, m.row, canvas) else {
                        continue;
                    };
                    match screen.hit(p, menu.state.as_ref(), font.as_mut(), entries.len()) {
                        Some(Hit::Menu(action)) => {
                            menu.action(action);
                            dirty = true;
                            continue;
                        }

                        Some(Hit::Open) => KeyCode::Char('o'),
                        Some(Hit::Row(i)) => {
                            selected = i;
                            KeyCode::Enter
                        }
                        None => continue,
                    }
                }
                _ => continue,
            },
            _ => continue,
        };
        dirty |= status.take().is_some();
        let direction = match code {
            KeyCode::Up | KeyCode::Char('k') => Some(-1),
            KeyCode::Down | KeyCode::Char('j') => Some(1),
            _ => None,
        };
        if let Some(step) = direction {
            let (position, limit) = match help.as_mut() {
                Some(offset) => (offset, usize::MAX),
                None => (&mut selected, entries.len().saturating_sub(1)),
            };
            let next = position.saturating_add_signed(step).min(limit);
            if next != *position {
                navigation_started.get_or_insert_with(Instant::now);
                dirty = true;
            }
            *position = next;
            continue;
        }
        if help.is_some() {
            match code {
                KeyCode::Esc | KeyCode::Char('?') => {
                    help = None;
                    dirty = true;
                }
                KeyCode::Char('q') => return Ok(None),
                _ => {}
            }
            continue;
        }
        let last = entries.len().saturating_sub(1);
        match code {
            KeyCode::Char('q') | KeyCode::Esc => return Ok(None),
            KeyCode::Char('?') => help = Some(0),
            KeyCode::Char('S') => menu.open(),
            KeyCode::PageUp => selected = selected.saturating_sub(screen.visible),
            KeyCode::PageDown => selected = (selected + screen.visible).min(last),
            KeyCode::Home => selected = 0,
            KeyCode::End => selected = last,
            KeyCode::Delete if !entries.is_empty() => {
                match history::remove(&entries[selected].path) {
                    Ok(()) => {
                        cached = None;
                        entries.remove(selected);
                        selected = selected.min(entries.len().saturating_sub(1));
                    }
                    Err(e) => status = Some(e.to_string()),
                }
            }
            KeyCode::Enter if !entries.is_empty() => {
                let path = &entries[selected].path;
                if path.is_file() {
                    break path.clone();
                }
                status = Some("File unavailable. Press Delete to remove it.".to_owned());
            }
            KeyCode::Char('o') | KeyCode::Enter => match choose_file()
                .and_then(|s| s.map(|s| media_path_from_drop_text(&s)).transpose())
            {
                Ok(Some(p)) => break p,
                Ok(None) => {}
                Err(e) => status = Some(e.to_string()),
            },
            _ => continue,
        }
        dirty = true;
    };
    clear_screen_and_images(&mut out)?;
    out.flush()?;
    options.preferences = menu.preferences;
    options.accent_color = menu.color;
    options.custom_accent_color = menu.custom_color;
    options.ui_scale = menu.ui_scale;
    options.panel_opacity = menu.panel_opacity;
    options.background_blur = menu.background_blur;
    options.hardware_acceleration = menu.hardware_acceleration;
    options.playback_controls_autohide = menu.playback_controls_autohide;
    options.custom_playback_controls_autohide = menu.custom_playback_controls_autohide;
    Ok(Some(path))
}
