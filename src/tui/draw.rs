//! Frame rendering and modal/menu/text-window drawing for the TUI frontend.

use std::cell::RefCell;
use std::time::Instant;

use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::text::Line;
use ratatui::widgets::{Clear, Paragraph, Wrap};

use crate::engine::Engine;

use super::game_flow::{GameFlow, Mode, NAME_ENTRY_QUESTION};
use super::io_error;
use super::menu::{MenuMode, TitleMenu};
use super::render::{self, RenderOptions};
use super::text_window::{self, OwnedView, TextWindowAnimator};
use super::transition;
use super::{MIN_TERMINAL_HEIGHT, MIN_TERMINAL_WIDTH, Screen, terminal_fits};

/// Per-frame render flags (kept in a struct so `draw` stays readable).
#[derive(Debug, Clone, Copy)]
pub(super) struct DrawFlags {
    pub(super) blink_on: bool,
    pub(super) pause_blink: Option<bool>,
    pub(super) transition_fill: bool,
}

/// Renders a centered overlay when the terminal is below the fixed 80x25
/// layout. The normal board/sidebar/menu rendering is skipped in that case.
pub(crate) fn draw_too_small(
    frame: &mut ratatui::Frame<'_>,
    width: u16,
    height: u16,
    options: RenderOptions,
) {
    let area = frame.area();
    let lines = vec![
        Line::from("Terminal too small"),
        Line::from(format!(
            "Need at least {MIN_TERMINAL_WIDTH}x{MIN_TERMINAL_HEIGHT} (current {width}x{height})"
        )),
        Line::from("Resize the window to continue."),
    ];
    let message_height = lines.len() as u16;
    let y = area.y + area.height.saturating_sub(message_height) / 2;
    let message_area = Rect {
        x: area.x,
        y,
        width: area.width,
        height: message_height.min(area.height),
    };
    let style = render::dos_style(options, 0x0F);
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines)
            .alignment(Alignment::Center)
            .style(style)
            .wrap(Wrap { trim: true }),
        message_area,
    );
}

pub(super) fn draw(
    frame: &mut ratatui::Frame<'_>,
    engine: &Engine,
    screen_buffer: &mut render::ScreenBuffer,
    flow: &GameFlow,
    menu: &TitleMenu,
    screen: Screen,
    flags: DrawFlags,
) {
    let area = frame.area();
    let options = RenderOptions::detected(menu.video_mode());
    if !terminal_fits(area.width, area.height) {
        // While the configuration screen is open, follow its pending selection
        // so the overlay does not flash the old accepted mode.
        let overlay_options = RenderOptions::detected(menu.display_video_mode());
        draw_too_small(frame, area.width, area.height, overlay_options);
        return;
    }

    // The reference `GameConfigure` clears the full 80x25 text screen
    // (`SRC/ZZT.PAS:88-127`); the port draws it over the board and sidebar.
    if screen == Screen::Menu && menu.mode() == MenuMode::Configure {
        frame.render_widget(Clear, area);
        frame.render_widget(Paragraph::new(menu.config_lines()), area);
        return;
    }

    let columns = Layout::horizontal([
        Constraint::Length(render::BOARD_WIDTH as u16),
        Constraint::Length(render::SIDEBAR_WIDTH as u16),
    ])
    .split(area);
    let board_area = columns[0];
    let sidebar_area = columns[1];

    let board = if flags.transition_fill {
        Paragraph::new(transition::fill_lines(options))
    } else {
        Paragraph::new(render::board_lines_from_screen_with_blink(
            screen_buffer,
            engine,
            options,
            flags.pause_blink,
            flags.blink_on,
        ))
    };
    frame.render_widget(board, board_area);

    // The base screen is the persistent 80x25 buffer (ADR 0062): the board
    // (including the message row at board row 25) and the 20-column sidebar
    // carry the appearance last written by the reference draw sites. Stale
    // cells are intentional.
    let sidebar = Paragraph::new(render::sidebar_lines_from_screen_with_blink(
        screen_buffer,
        options,
        flags.blink_on,
    ));
    frame.render_widget(sidebar, sidebar_area);

    // Sidebar prompts replace the normal sidebar rows rather than opening a
    // text window (`SidebarPromptYesNo`, `SidebarPromptString`,
    // `GameDebugPrompt`; `SRC/GAME.PAS:611-644`, `1354-1409`).
    if let Some((row, lines)) = match screen {
        Screen::Menu => render::menu_prompt_lines(menu, options, flags.blink_on),
        Screen::Play => render::play_prompt_lines(flow, options, flags.blink_on),
    } {
        let prompt_area = Rect {
            x: sidebar_area.x,
            y: sidebar_area.y + row as u16,
            width: render::SIDEBAR_WIDTH as u16,
            height: lines.len() as u16,
        };
        frame.render_widget(Paragraph::new(lines), prompt_area);
    }

    // A port-only monitor notice (for example a failed picker load) is an
    // overlay; the reference has no base-screen write for it (ADR 0062).
    if screen == Screen::Menu
        && let Some((row, column, lines)) = render::menu_notice_overlay(menu, options)
    {
        let max_width = lines
            .iter()
            .map(ratatui::text::Line::width)
            .max()
            .unwrap_or(0)
            .min(render::SIDEBAR_WIDTH.saturating_sub(column));
        let notice_area = Rect {
            x: sidebar_area.x + column as u16,
            y: sidebar_area.y + row as u16,
            width: max_width as u16,
            height: lines.len() as u16,
        };
        frame.render_widget(Paragraph::new(lines), notice_area);
    }

    // `Pausing...` (`SRC/GAME.PAS:1533`) and the port-only `Saved` notice are
    // transient overlays; the reference clears the sidebar row on unpause
    // (`1563`). The buffer keeps the row beneath them.
    if screen == Screen::Play
        && let Some(status) = flow.status()
    {
        let status_area = Rect {
            x: sidebar_area.x + 4,
            y: sidebar_area.y + 5,
            width: sidebar_area.width.saturating_sub(4),
            height: 1,
        };
        frame.render_widget(
            Paragraph::new(render::status_line_with_options(status, options)),
            status_area,
        );
    }

    match screen {
        Screen::Menu => draw_menu(frame, board_area, engine, menu, options, screen_buffer),
        Screen::Play => {
            let view = play_text_window_view(engine, flow);
            draw_animated_text_window(
                frame,
                board_area,
                &flow.text_animator,
                view,
                options,
                screen_buffer,
            );
        }
    }

    // `HighScoresAdd` draws the preview, then `PopupPromptString` overlays its
    // six-row prompt frame (`SRC/EDITOR.PAS:1054-1061`,
    // `SRC/GAME.PAS:1055-1071`). The reference draws the prompt after the
    // blocking `TextWindowDrawOpen` animation, so wait for it to finish.
    if screen == Screen::Play
        && flow.mode() == Mode::NameEntry
        && engine.text_window().is_none()
        && (cfg!(test) || !flow.text_animator.borrow().is_animating(Instant::now()))
    {
        draw_name_entry_popup(frame, board_area, flow.name(), options);
    }
}

/// `PopupPromptString` writes a 49-cell frame at `(3, 18)` through row 23 and
/// centers the question on row 19 (`SRC/GAME.PAS:1055-1071`). The port draws
/// the same cells over the preview so the reference layout is preserved.
pub(super) fn draw_name_entry_popup(
    frame: &mut ratatui::Frame<'_>,
    board_area: Rect,
    name: &str,
    options: RenderOptions,
) {
    let popup_area = Rect {
        x: board_area.x + text_window::POPUP_X,
        y: board_area.y + text_window::POPUP_Y,
        width: text_window::GRID_WIDTH as u16,
        height: text_window::POPUP_ROWS as u16,
    };
    let cells = text_window::popup_cells(NAME_ENTRY_QUESTION, name);
    frame.render_widget(
        Paragraph::new(render::cells_to_lines(cells, options)),
        popup_area,
    );
}

/// The engine OOP/scroll text window, if one is open. A title-board object can
/// open one while the monitor ticks (`OopExecute` -> `TextWindowSelect`,
/// `SRC/OOP.PAS:831-845`); it blocks the menu just like a title modal.
pub(super) fn engine_text_window_view(engine: &Engine) -> Option<OwnedView> {
    let window = engine.text_window()?;
    let title = window.hint().unwrap_or(window.title.as_str());
    Some(OwnedView::new(
        title,
        window.lines.clone(),
        Some(window.selected),
        Some(0),
        window.viewing_file,
        false,
    ))
}

/// The active play-side text window, if any. The engine OOP/scroll window takes
/// priority; otherwise the flow's help/high-score/name-entry window.
pub(super) fn play_text_window_view(engine: &Engine, flow: &GameFlow) -> Option<OwnedView> {
    if let Some(view) = engine_text_window_view(engine) {
        return Some(view);
    }
    match flow.mode() {
        Mode::NameEntry => Some(OwnedView::new(
            flow.name_entry_title(),
            flow.preview_lines(),
            flow.preview_selected(),
            None,
            false,
            false,
        )),
        Mode::HelpWindow => Some(OwnedView::new(
            flow.help_window_title(),
            flow.help_window_all_lines(),
            Some(flow.help_selected()),
            Some(0),
            true,
            false,
        )),
        Mode::IoError => Some(io_error::view(flow.io_error_selected())),
        _ => None,
    }
}

/// Draws a reference `TextWindow` at `TextWindowInit(5, 3, 50, 18)`
/// (`SRC/ZZT.PAS:160`, `SRC/TXTWIND.PAS:108-210`).
pub(super) fn draw_text_window_view(
    frame: &mut ratatui::Frame<'_>,
    board_area: Rect,
    view: text_window::View<'_>,
    options: RenderOptions,
    reveal: Option<(usize, usize)>,
    phase: Option<text_window::RevealPhase>,
    screen_buffer: &mut render::ScreenBuffer,
) {
    let window_area = Rect {
        x: board_area.x + text_window::X,
        y: board_area.y + text_window::Y,
        // `TextWindowStrTop`/`Text` are 49 cells; the reference leaves the
        // underlying cell at window column 49 visible.
        width: text_window::WIDTH - 1,
        height: text_window::FRAME_ROWS,
    };
    let rendered = match phase {
        Some(text_window::RevealPhase::Close) => text_window::render_closing(&view, reveal),
        _ => text_window::render(&view, reveal),
    };
    render::draw_window_cells(
        frame.buffer_mut(),
        (window_area.x, window_area.y),
        &rendered.cells,
        options,
    );
    render::draw_overflow_cells(
        frame,
        (window_area.x, window_area.y),
        &rendered.overflow,
        options,
    );
    // `TextWindowDrawLine` writes these cells into video memory. The close
    // restore covers only columns 5-54 (`SRC/TXTWIND.PAS:129-145`), so the
    // overflow cells at column 55 and later remain as residue after close.
    screen_buffer.record_text_window_overflow((window_area.x, window_area.y), &rendered.overflow);
}

/// Draws a text window through its open/close animation state.
pub(super) fn draw_animated_text_window(
    frame: &mut ratatui::Frame<'_>,
    board_area: Rect,
    animator: &RefCell<TextWindowAnimator>,
    view: Option<OwnedView>,
    options: RenderOptions,
    screen_buffer: &mut render::ScreenBuffer,
) {
    if cfg!(test) {
        // Unit tests draw the completed window; the animator has its own
        // deterministic timing tests (`tui::text_window::tests`).
        if let Some(view) = view {
            draw_text_window_view(
                frame,
                board_area,
                view.as_view(),
                options,
                None,
                None,
                screen_buffer,
            );
        }
        return;
    }
    let animation = animator.borrow_mut().observe(view, Instant::now());
    if let Some(view) = animation.view {
        draw_text_window_view(
            frame,
            board_area,
            view.as_view(),
            options,
            animation.reveal,
            animation.phase,
            screen_buffer,
        );
    }
}

pub(super) fn draw_menu(
    frame: &mut ratatui::Frame<'_>,
    board_area: Rect,
    engine: &Engine,
    menu: &TitleMenu,
    options: RenderOptions,
    screen_buffer: &mut render::ScreenBuffer,
) {
    // A title-board object's text window takes priority over the menu's own
    // modal; both are drawn through the same reference text-window renderer.
    // `DisplayIOError` is the exception: it blocks on top of whatever the
    // monitor was showing (`SRC/GAME.PAS:652-680`).
    let view = if menu.mode() == MenuMode::IoError {
        Some(io_error::view(menu.io_error_selected()))
    } else {
        engine_text_window_view(engine).or_else(|| match menu.mode() {
            MenuMode::WorldPicker | MenuMode::SavedGamePicker => {
                let lines = menu.picker_all_lines();
                Some(OwnedView::new(
                    menu.picker_title(),
                    lines,
                    Some(menu.selection()),
                    Some(0),
                    false,
                    false,
                ))
            }
            MenuMode::About => Some(OwnedView::new(
                menu.about_window_title(),
                menu.about_window_lines(),
                Some(menu.about_selected()),
                None,
                true,
                false,
            )),
            MenuMode::HighScores => Some(OwnedView::new(
                format!("High scores for {}", display_world_name_menu(menu)),
                menu.high_score_lines(),
                Some(menu.high_score_selected()),
                None,
                true,
                false,
            )),
            MenuMode::QuitPrompt
            | MenuMode::Speed
            | MenuMode::Configure
            | MenuMode::Monitor
            | MenuMode::DebugPrompt
            | MenuMode::IoError => None,
        })
    };
    draw_animated_text_window(
        frame,
        board_area,
        &menu.text_animator,
        view,
        options,
        screen_buffer,
    );
}

pub(super) fn display_world_name_menu(menu: &TitleMenu) -> &str {
    if menu.world_name().is_empty() {
        "Untitled"
    } else {
        menu.world_name()
    }
}
