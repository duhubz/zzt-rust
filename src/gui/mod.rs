//! Native graphical window frontend (`winit` + `softbuffer`) with embedded
//! 8x14 IBM EGA CP437 font, 4:3 CRT scaling, `Alt+Enter` fullscreen, and
//! horizontal CRT scanlines (`Off`, `Light`, `Strong`) (ADR 0069).

pub mod font;
pub mod renderer;
#[cfg(not(target_arch = "wasm32"))]
pub mod window;

pub use renderer::{
    DEFAULT_NATIVE_WINDOW_HEIGHT, DEFAULT_NATIVE_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT,
    DEFAULT_WINDOW_WIDTH, GuiCell, GuiScreen, LOGICAL_HEIGHT, LOGICAL_WIDTH, SoftwareRenderer,
    Viewport, fit_viewport, fit_viewport_for_aspect, scanline_row_factors,
};
#[cfg(not(target_arch = "wasm32"))]
pub use window::{WindowBackend, WindowError, WindowEvent, WindowHandle, run_with_window};

#[cfg(not(target_arch = "wasm32"))]
use std::io;

#[cfg(not(target_arch = "wasm32"))]
use crossterm::event::KeyEventKind;
#[cfg(not(target_arch = "wasm32"))]
use ratatui::Terminal;
#[cfg(not(target_arch = "wasm32"))]
use ratatui::text::{Line, Span};
#[cfg(not(target_arch = "wasm32"))]
use ratatui::widgets::{Clear, Paragraph};

#[cfg(not(target_arch = "wasm32"))]
use crate::tui::render::{RenderOptions, VideoMode, dos_style, sanitize_text};

/// Renders the exit message (`END1.MSG`..`END4.MSG` or the registered banner)
/// inside the graphical window and waits for any key press or window close.
#[cfg(not(target_arch = "wasm32"))]
pub fn show_exit_message_in_window(
    handle: &WindowHandle,
    lines: &[String],
    video_mode: VideoMode,
) -> io::Result<()> {
    if handle.is_closed() || lines.is_empty() {
        return Ok(());
    }

    let mut terminal = Terminal::new(handle.backend())?;
    let options = RenderOptions::portable(video_mode);
    let body_style = dos_style(options, 0x07);
    let prompt_style = dos_style(options, 0x0F);

    let mut display_lines: Vec<Line<'static>> = lines
        .iter()
        .take(22)
        .map(|line| Line::from(Span::styled(sanitize_text(line), body_style)))
        .collect();
    display_lines.push(Line::from(Span::styled(String::new(), body_style)));
    display_lines.push(Line::from(Span::styled(
        "Press any key to exit...".to_string(),
        prompt_style,
    )));

    terminal.draw(|frame| {
        let area = frame.area();
        frame.render_widget(Clear, area);
        frame.render_widget(
            Paragraph::new(display_lines.clone()).style(body_style),
            area,
        );
    })?;

    while let Some(event) = handle.wait_event() {
        match event {
            WindowEvent::CloseRequested => break,
            WindowEvent::Key(key) if key.kind == KeyEventKind::Press => {
                // Ignore bare modifier presses so pressing Alt for Alt+Enter
                // or Shift alone does not prematurely dismiss the exit screen.
                if !matches!(key.code, crossterm::event::KeyCode::Modifier(_)) {
                    break;
                }
            }
            WindowEvent::FullscreenChanged(_)
            | WindowEvent::FocusGained
            | WindowEvent::FocusLost
            | WindowEvent::Key(_) => {}
        }
    }

    Ok(())
}
