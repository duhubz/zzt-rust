//! Reference `TextWindow` geometry and drawing (`SRC/TXTWIND.PAS:102-210`,
//! `634-660`).
//!
//! The reference initializes every text window once with
//! `TextWindowInit(5, 3, 50, 18)` (`SRC/ZZT.PAS:160`). The frame uses 19 rows
//! (top border at row 3 through the bottom border at row 21), a title row, a
//! separator row, and 15 content rows. This module produces the full 50x19
//! cell grid; the terminal frontend only has to convert it to ratatui lines.

use std::time::{Duration, Instant};

use crate::tui::cp437::cp437_char;

/// `TEXT_WINDOW_ANIM_SPEED = 25` (`SRC/TXTWIND.PAS:82`); `TextWindowDrawOpen`
/// calls `Delay(25)` once per reveal step (`:116-122`).
pub const OPEN_STEP_MS: u64 = 25;
/// `TextWindowDrawClose` calls `Delay(TEXT_WINDOW_ANIM_SPEED * 3 div 4)`
/// (`SRC/TXTWIND.PAS:138`), i.e. 18 ms per step.
pub const CLOSE_STEP_MS: u64 = 18;
/// `for iy := (TextWindowHeight div 2) downto 0` is ten steps for height 18
/// (`SRC/TXTWIND.PAS:116`).
pub const REVEAL_STEPS: usize = 10;

/// `TextWindowInit(5, 3, 50, 18)` (`SRC/ZZT.PAS:160`).
pub const X: u16 = 5;
pub const Y: u16 = 3;
pub const WIDTH: u16 = 50;
/// `TextWindowHeight` is 18, but the top and bottom borders are drawn at
/// `Y + Height`, so the frame occupies 19 rows.
pub const FRAME_ROWS: u16 = 19;
/// The reference loop `for i := 0 to (TextWindowHeight - 4)` runs 15 times
/// (`SRC/TXTWIND.PAS:206`), i.e. `TextWindowHeight - 3` rows.
pub const CONTENT_ROWS: usize = 15;
/// `TextWindowWidth - 5` inner cells (`SRC/TXTWIND.PAS:644-647`).
pub const INNER_WIDTH: usize = 45;
/// `TextWindowStrTop`/`TextWindowStrText` are 49 cells. The reference leaves
/// the underlying cell at window column 49 visible unless a long line writes
/// over it (`SRC/TXTWIND.PAS:648-651`).
pub const GRID_WIDTH: usize = WIDTH as usize - 1;
/// `TextWindowDrawLine` writes up to `Length(Lines[lpos])` characters at
/// `TextWindowX + 4`; a 50-character `TTextWindowLine` can reach grid column
/// 53 (`SRC/TXTWIND.PAS:160`, `185-187`). These cells are drawn over the board
/// after the 49-column frame, matching the DOS screen buffer.
pub const OVERFLOW_WIDTH: usize = 5;

/// `PopupPromptString` geometry (`SRC/GAME.PAS:1055-1071`): a 49-cell frame
/// starting at screen column 3 and row 18, occupying rows 18 through 23.
pub const POPUP_X: u16 = 3;
pub const POPUP_Y: u16 = 18;
pub const POPUP_ROWS: usize = 6;
/// `PromptString(10, 22, $4F, $4E, TextWindowWidth - 16, ...)`
/// (`SRC/GAME.PAS:1067`): the input row starts at screen column 10 and is 34
/// cells wide.
pub const POPUP_INPUT_X: usize = 10;
pub const POPUP_INPUT_WIDTH: usize = 34;
/// `PopupPromptString` writes the frame and question with `$4F` and the input
/// row with `$4E` (`SRC/GAME.PAS:1059-1067`); the arrow row uses the
/// `arrowColor` argument, `$4F` (`SRC/GAME.PAS:1067`, `559-575`).
pub const POPUP_FRAME: u8 = 0x4F;
pub const POPUP_INPUT: u8 = 0x4E;

/// One cell written by a text-window line: `(grid column, character,
/// attribute)`.
type CellWrite = (usize, char, u8);

/// One text window view. `selected` is a 0-based absolute line index; when it
/// is `None`, `start` selects the top visible line for scroll-only windows.
#[derive(Debug, Clone, Copy)]
pub struct View<'a> {
    pub title: &'a str,
    pub lines: &'a [String],
    pub selected: Option<usize>,
    pub start: Option<usize>,
    pub viewing_file: bool,
    /// `TextWindowEdit` draws `Lines[LinePos]` with `withoutFormatting = true`
    /// (`SRC/TXTWIND.PAS:403`, `507`).
    pub without_formatting: bool,
}

impl<'a> View<'a> {
    pub fn new(title: &'a str, lines: &'a [String]) -> Self {
        Self {
            title,
            lines,
            selected: None,
            start: Some(0),
            viewing_file: false,
            without_formatting: false,
        }
    }

    pub fn selected(mut self, selected: usize) -> Self {
        self.selected = Some(selected);
        self
    }

    pub fn start(mut self, start: usize) -> Self {
        self.start = Some(start);
        self
    }

    pub fn viewing_file(mut self, viewing_file: bool) -> Self {
        self.viewing_file = viewing_file;
        self
    }

    pub fn without_formatting(mut self, without_formatting: bool) -> Self {
        self.without_formatting = without_formatting;
        self
    }
}

/// An owned text-window view so the animator can keep a closing window visible
/// after the engine/menu has cleared it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedView {
    pub title: String,
    pub lines: Vec<String>,
    pub selected: Option<usize>,
    pub start: Option<usize>,
    pub viewing_file: bool,
    pub without_formatting: bool,
    /// Optional explicit window-session identity. When both views
    /// carry a `window_id`, `same_window` compares IDs instead of content so
    /// live `TextWindowEdit` mutations never replay the 430 ms animation.
    pub window_id: Option<u64>,
}

impl OwnedView {
    pub fn new(
        title: impl Into<String>,
        lines: Vec<String>,
        selected: Option<usize>,
        start: Option<usize>,
        viewing_file: bool,
        without_formatting: bool,
    ) -> Self {
        Self {
            title: title.into(),
            lines,
            selected,
            start,
            viewing_file,
            without_formatting,
            window_id: None,
        }
    }

    pub fn with_window_id(mut self, window_id: u64) -> Self {
        self.window_id = Some(window_id);
        self
    }

    pub fn from_view(view: &View<'_>) -> Self {
        Self::new(
            view.title,
            view.lines.to_vec(),
            view.selected,
            view.start,
            view.viewing_file,
            view.without_formatting,
        )
    }

    pub fn as_view(&self) -> View<'_> {
        View {
            title: &self.title,
            lines: &self.lines,
            selected: self.selected,
            start: self.start,
            viewing_file: self.viewing_file,
            without_formatting: self.without_formatting,
        }
    }

    /// Content/session identity for restarting the open animation. When both
    /// views specify an explicit `window_id`, that ID is authoritative,
    /// so live `TextWindowEdit` edits never trigger close/open
    /// replays. Otherwise, the title can change inside `TextWindowSelect` when
    /// the cursor moves onto/off a `!` line (`TextWindowDrawTitle`,
    /// `SRC/TXTWIND.PAS:353-357`) without reopening the window (`273-367`).
    fn same_window(&self, other: &Self) -> bool {
        if let (Some(a), Some(b)) = (self.window_id, other.window_id) {
            return a == b;
        }
        self.lines.len() == other.lines.len()
            && self.lines.first() == other.lines.first()
            && self.viewing_file == other.viewing_file
            && self.without_formatting == other.without_formatting
    }
}

/// The visible frame row range (0-based, inclusive) for the current animation
/// phase, or `None` for the fully drawn window.
pub fn open_reveal(elapsed: Duration) -> Option<(usize, usize)> {
    if elapsed.as_millis() as u64 >= OPEN_STEP_MS * REVEAL_STEPS as u64 {
        return None;
    }
    let step = (elapsed.as_millis() as usize / OPEN_STEP_MS as usize).min(REVEAL_STEPS - 1);
    let middle = FRAME_ROWS as usize / 2;
    Some((middle.saturating_sub(step), middle + step))
}

/// `TextWindowDrawClose` marches `TextWindowStrTop` and `TextWindowStrBottom`
/// inward over ten 18 ms steps (`for iy := 0 to TextWindowHeight div 2`,
/// `SRC/TXTWIND.PAS:135-143`): step 0 draws `(0, 18)`, step 1 draws
/// `(1, 17)`, ..., step 9 draws `(9, 9)`, and at 180 ms the window is fully
/// closed.
pub fn close_reveal(elapsed: Duration) -> Option<(usize, usize)> {
    let step = elapsed.as_millis() as usize / CLOSE_STEP_MS as usize;
    if step >= REVEAL_STEPS {
        return None;
    }
    let top = step;
    let bottom = (FRAME_ROWS as usize - 1).saturating_sub(step);
    Some((top, bottom))
}

/// Which reference animation phase a reveal belongs to. `TextWindowDrawOpen`
/// grows a blank bordered frame (`SRC/TXTWIND.PAS:108-127`); `TextWindowDrawClose`
/// removes the outer rows while the content stays visible (`:129-145`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevealPhase {
    Open,
    Close,
}

/// One frame of the text-window animation.
#[derive(Debug, Clone)]
pub struct AnimationFrame {
    pub view: Option<OwnedView>,
    pub reveal: Option<(usize, usize)>,
    /// `Some(Open)` while the blank frame grows; `Some(Close)` while the outer
    /// rows are removed.
    pub phase: Option<RevealPhase>,
    pub blocking: bool,
}

/// Tracks a single text window's open/close animation. The draw loop calls
/// `observe` once per frame with the current window, if any.
#[derive(Debug, Default)]
pub struct TextWindowAnimator {
    current: Option<OwnedView>,
    opened_at: Option<Instant>,
    closing: Option<(OwnedView, Instant)>,
    /// A link's new window waits for the old window's `TextWindowDrawClose`
    /// (`SRC/OOP.PAS:843-845`: close, free, then the link's `DrawOpen`).
    pending: Option<OwnedView>,
    /// The next observed window replaces the current one in place. A
    /// `TextWindowOpenFile` link calls `TextWindowFree`/`OpenFile` and then
    /// `TextWindowDraw` without `DrawClose`/`DrawOpen` (`SRC/TXTWIND.PAS:300-312`).
    replace_next: bool,
}

impl TextWindowAnimator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks the next observed window as an in-place content replacement, used
    /// by `!-FILE` links (`TextWindowOpenFile` + `TextWindowDraw`,
    /// `SRC/TXTWIND.PAS:300-312`). It updates the window without a
    /// `DrawClose`/`DrawOpen` animation.
    pub fn replace_in_place(&mut self) {
        self.replace_next = true;
    }

    pub fn observe(&mut self, view: Option<OwnedView>, now: Instant) -> AnimationFrame {
        match view {
            Some(view) => {
                if std::mem::take(&mut self.replace_next) {
                    // `TextWindowOpenFile` replaces the lines and the caller
                    // redraws the same window; no close/open animation runs.
                    self.closing = None;
                    self.pending = None;
                    if self.current.is_none() {
                        self.opened_at = Some(now);
                    }
                    self.current = Some(view);
                } else if let Some(current) = self.current.as_ref() {
                    if current.same_window(&view) {
                        // Keep the latest title/hint for the close animation
                        // without restarting the open reveal.
                        self.current = Some(view);
                    } else {
                        // A link replaced the window in the same frame. DOS runs
                        // `TextWindowDrawClose` on the old window before the
                        // link's `DrawOpen` (`SRC/OOP.PAS:842-845`).
                        let current = self.current.take().expect("checked above");
                        self.closing = Some((current, now));
                        self.opened_at = None;
                        self.pending = Some(view);
                    }
                } else {
                    self.pending = Some(view);
                }
            }
            None => {
                // The engine closed the window; any queued link window is gone
                // with it.
                self.pending = None;
                self.replace_next = false;
                if let Some(current) = self.current.take() {
                    self.closing = Some((current, now));
                    self.opened_at = None;
                }
            }
        }

        if let Some((closing, started)) = self.closing.as_ref() {
            let elapsed = now.saturating_duration_since(*started);
            if let Some(reveal) = close_reveal(elapsed) {
                return AnimationFrame {
                    view: Some(closing.clone()),
                    reveal: Some(reveal),
                    phase: Some(RevealPhase::Close),
                    blocking: true,
                };
            }
            self.closing = None;
            // The old window finished closing; the link's window opens now.
            if let Some(pending) = self.pending.take() {
                self.current = Some(pending);
                self.opened_at = Some(now);
            }
        }

        // A window that arrived while nothing was open starts opening now.
        if self.current.is_none()
            && self.closing.is_none()
            && let Some(pending) = self.pending.take()
        {
            self.current = Some(pending);
            self.opened_at = Some(now);
        }

        if let Some(current) = self.current.as_ref() {
            let elapsed = self
                .opened_at
                .map(|started| now.saturating_duration_since(started))
                .unwrap_or_default();
            let reveal = open_reveal(elapsed);
            return AnimationFrame {
                view: Some(current.clone()),
                reveal,
                phase: reveal.map(|_| RevealPhase::Open),
                blocking: reveal.is_some(),
            };
        }

        AnimationFrame {
            view: None,
            reveal: None,
            phase: None,
            blocking: false,
        }
    }

    /// Whether input should remain blocked while the window animates.
    pub fn is_animating(&self, now: Instant) -> bool {
        if self.pending.is_some() {
            return true;
        }
        if let Some(started) = self.opened_at
            && open_reveal(now.saturating_duration_since(started)).is_some()
        {
            return true;
        }
        if let Some((_, started)) = &self.closing {
            return close_reveal(now.saturating_duration_since(*started)).is_some();
        }
        false
    }
}

/// A rendered text window: the 49-column frame/content grid plus cells written
/// beyond the frame by long lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedWindow {
    pub cells: Vec<Vec<(char, u8)>>,
    /// `(row, grid column, character, attribute)` for cells at or beyond
    /// `GRID_WIDTH`; the renderer overlays these on the board after drawing the
    /// frame.
    pub overflow: Vec<(usize, usize, char, u8)>,
}

/// Builds the complete reference text-window cell grid.
pub fn cells(view: &View<'_>) -> Vec<Vec<(char, u8)>> {
    render(view, None).cells
}

/// Builds the grid with rows outside `reveal` blanked for the open animation.
/// `TextWindowDrawOpen` grows a blank bordered frame and draws the title,
/// separator, and content only after it returns (`SRC/TXTWIND.PAS:108-127`,
/// `285`).
pub fn cells_with_reveal(view: &View<'_>, reveal: Option<(usize, usize)>) -> Vec<Vec<(char, u8)>> {
    render(view, reveal).cells
}

/// Builds the grid for the open phase. During a reveal it draws only the blank
/// bordered frame; the separator, title, and content appear after `DrawOpen`
/// returns (`SRC/TXTWIND.PAS:108-127`, `285`).
pub fn render(view: &View<'_>, reveal: Option<(usize, usize)>) -> RenderedWindow {
    render_phase(view, reveal, reveal.map(|_| RevealPhase::Open))
}

/// Builds the grid for the close phase. `TextWindowDrawClose` removes the outer
/// rows while the title/content stay visible until the restore
/// (`SRC/TXTWIND.PAS:129-145`).
pub fn render_closing(view: &View<'_>, reveal: Option<(usize, usize)>) -> RenderedWindow {
    render_phase(view, reveal, reveal.map(|_| RevealPhase::Close))
}

/// Marks a grid cell that the reveal leaves untouched. `TextWindowDrawOpen`
/// copies the saved board into the window area before growing the frame, so
/// rows the animation has not reached yet still show the board
/// (`SRC/TXTWIND.PAS:108-127`); `TextWindowDrawClose` restores rows the same
/// way (`:129-145`).
pub const TRANSPARENT: char = '\0';

/// Builds the frame grid and the overflow cells written beyond it.
pub fn render_phase(
    view: &View<'_>,
    reveal: Option<(usize, usize)>,
    phase: Option<RevealPhase>,
) -> RenderedWindow {
    let mut grid = vec![vec![(' ', 0x0F); GRID_WIDTH]; FRAME_ROWS as usize];
    let mut overflow = Vec::new();

    match (reveal, phase) {
        // `TextWindowDrawOpen` writes only `TextWindowStrText`/`StrTop`/
        // `StrBottom`; the separator, title, and content follow after it
        // returns (`SRC/TXTWIND.PAS:108-127`, `285`).
        (Some((top, bottom)), Some(RevealPhase::Open)) => {
            draw_blank_frame(&mut grid, top, bottom);
            for (row, cells) in grid.iter_mut().enumerate() {
                if row < top || row > bottom {
                    cells.fill((TRANSPARENT, 0));
                }
            }
        }
        (reveal, phase) => {
            draw_frame(&mut grid);
            draw_title(&mut grid, view.title, &mut overflow);
            draw_content(&mut grid, view, &mut overflow);

            if let Some((top, bottom)) = reveal {
                if phase == Some(RevealPhase::Close) {
                    // `TextWindowDrawClose` writes `TextWindowStrTop` at
                    // `TextWindowY + iy` and `TextWindowStrBottom` at
                    // `TextWindowY + TextWindowHeight - iy` before `Delay`
                    // (`SRC/TXTWIND.PAS:135-138`). Writing `StrBottom`
                    // second matches the final middle-row overlap when
                    // `top == bottom`.
                    if top < grid.len() {
                        for (column, character) in frame_top().into_iter().enumerate() {
                            grid[top][column] = (character, 0x0F);
                        }
                    }
                    if bottom < grid.len() {
                        for (column, character) in frame_bottom().into_iter().enumerate() {
                            grid[bottom][column] = (character, 0x0F);
                        }
                    }
                }
                for (row, cells) in grid.iter_mut().enumerate() {
                    if row < top || row > bottom {
                        // The close loop has already restored these rows from
                        // `ScreenCopy`, so let the board show through.
                        cells.fill((TRANSPARENT, 0));
                    }
                }
                if phase == Some(RevealPhase::Close) {
                    overflow.retain(|(row, ..)| *row > top && *row < bottom);
                } else {
                    overflow.retain(|(row, ..)| *row >= top && *row <= bottom);
                }
            }
        }
    }

    RenderedWindow {
        cells: grid,
        overflow,
    }
}

/// The blank bordered frame `TextWindowDrawOpen` writes while growing: the
/// outer revealed rows get `TextWindowStrTop`/`StrBottom`, and the rows between
/// them get `TextWindowStrText` (`SRC/TXTWIND.PAS:116-122`).
fn draw_blank_frame(grid: &mut [Vec<(char, u8)>], top: usize, bottom: usize) {
    for (row, cells) in grid.iter_mut().enumerate() {
        if row < top || row > bottom {
            continue;
        }
        // `TextWindowDrawOpen` writes `StrBottom` after `StrTop`, so a single
        // revealed row shows the bottom border.
        let border = if row == bottom {
            frame_bottom()
        } else if row == top {
            frame_top()
        } else {
            frame_text()
        };
        for (column, character) in border.into_iter().enumerate() {
            cells[column] = (character, 0x0F);
        }
    }
}

/// Overflow cells for the fully drawn window.
pub fn overflow_cells(view: &View<'_>) -> Vec<(usize, usize, char, u8)> {
    render(view, None).overflow
}

fn draw_frame(grid: &mut [Vec<(char, u8)>]) {
    // `TextWindowStrTop` / `TextWindowStrBottom` (`SRC/TXTWIND.PAS:648-649`).
    for (column, character) in frame_top().into_iter().enumerate() {
        grid[0][column] = (character, 0x0F);
    }
    for (column, character) in frame_bottom().into_iter().enumerate() {
        grid[FRAME_ROWS as usize - 1][column] = (character, 0x0F);
    }

    // `TextWindowStrText` side rows (`SRC/TXTWIND.PAS:651`). The title and
    // content rows overwrite the inner cells; the side borders stay `$0F`.
    for row in grid.iter_mut().take(FRAME_ROWS as usize - 1).skip(1) {
        row[0] = (' ', 0x0F);
        row[1] = ('│', 0x0F);
        row[GRID_WIDTH - 2] = ('│', 0x0F);
        row[GRID_WIDTH - 1] = (' ', 0x0F);
    }

    // `TextWindowStrSep` at `Y + 2` (`SRC/TXTWIND.PAS:124`, `649`). The
    // reference draws it after the side rows, so it replaces that row.
    for (column, character) in frame_separator().into_iter().enumerate() {
        grid[2][column] = (character, 0x0F);
    }
}

/// `TextWindowStrTop` (`SRC/TXTWIND.PAS:648`): 49 cells.
fn frame_top() -> Vec<char> {
    let mut top = vec!['╞', '╤'];
    top.extend(std::iter::repeat_n('═', INNER_WIDTH));
    top.push('╤');
    top.push('╡');
    top
}

/// `TextWindowStrBottom` (`SRC/TXTWIND.PAS:649`): 49 cells.
fn frame_bottom() -> Vec<char> {
    let mut bottom = vec!['╞', '╧'];
    bottom.extend(std::iter::repeat_n('═', INNER_WIDTH));
    bottom.push('╧');
    bottom.push('╡');
    bottom
}

/// `TextWindowStrText` (`SRC/TXTWIND.PAS:651`): side borders with 45 inner
/// blanks, 49 cells.
fn frame_text() -> Vec<char> {
    let mut text = vec![' ', '│'];
    text.extend(std::iter::repeat_n(' ', INNER_WIDTH));
    text.push('│');
    text.push(' ');
    text
}

/// `TextWindowStrSep` (`SRC/TXTWIND.PAS:650`): 49 cells.
fn frame_separator() -> Vec<char> {
    let mut separator = vec![' ', '╞'];
    separator.extend(std::iter::repeat_n('═', INNER_WIDTH));
    separator.push('╡');
    separator.push(' ');
    separator
}

/// Builds the reference `PopupPromptString` cell grid (`SRC/GAME.PAS:1055-1071`):
/// six 49-cell rows at `(3, 18)`, the question centered on row 19, the prompt's
/// cursor/arrow row on row 21, and the input row on row 22. `PromptString`
/// clears the input row with `$4E` and draws the cursor with the `arrowColor`
/// `$4F` (`SRC/GAME.PAS:559-575`, `1067`).
pub fn popup_cells(question: &str, buffer: &str) -> Vec<Vec<(char, u8)>> {
    let mut grid = vec![vec![(' ', POPUP_FRAME); GRID_WIDTH]; POPUP_ROWS];

    for (column, character) in frame_top().into_iter().enumerate() {
        grid[0][column] = (character, POPUP_FRAME);
    }
    for (column, character) in frame_text().into_iter().enumerate() {
        grid[1][column] = (character, POPUP_FRAME);
    }

    // `VideoWriteText(4 + (TextWindowWidth - Length(question)) div 2, 19, $4F,
    // question)` (`SRC/GAME.PAS:1065`); the popup origin is column 3.
    let question: Vec<char> = question.chars().collect();
    let start = 1 + (WIDTH as usize).saturating_sub(question.len()) / 2;
    for (offset, character) in question.into_iter().enumerate() {
        let column = start + offset;
        if column < GRID_WIDTH {
            grid[1][column] = (character, POPUP_FRAME);
        }
    }

    for (column, character) in frame_separator().into_iter().enumerate() {
        grid[2][column] = (character, POPUP_FRAME);
    }
    for (column, character) in frame_text().into_iter().enumerate() {
        grid[3][column] = (character, POPUP_FRAME);
    }

    let input_start = POPUP_INPUT_X - POPUP_X as usize;
    let cursor = input_start + buffer.chars().count();
    if cursor < GRID_WIDTH {
        grid[3][cursor] = (cp437_char(31), POPUP_FRAME);
    }

    for (column, character) in frame_text().into_iter().enumerate() {
        grid[4][column] = (character, POPUP_FRAME);
    }
    for cell in grid[4].iter_mut().skip(input_start).take(POPUP_INPUT_WIDTH) {
        *cell = (' ', POPUP_INPUT);
    }
    for (offset, character) in buffer.chars().take(POPUP_INPUT_WIDTH).enumerate() {
        if let Some(cell) = grid[4].get_mut(input_start + offset) {
            *cell = (character, POPUP_INPUT);
        }
    }

    for (column, character) in frame_bottom().into_iter().enumerate() {
        grid[5][column] = (character, POPUP_FRAME);
    }

    grid
}

fn draw_title(
    grid: &mut [Vec<(char, u8)>],
    title: &str,
    overflow: &mut Vec<(usize, usize, char, u8)>,
) {
    // `TextWindowDrawTitle`: clear the inner title row with `$1E`, then center
    // the title at `TextWindowX + ((TextWindowWidth - Length(title)) div 2)`.
    for cell in grid[1].iter_mut().take(GRID_WIDTH - 2).skip(2) {
        *cell = (' ', 0x1E);
    }
    let title = title.chars().take(WIDTH as usize).collect::<Vec<_>>();
    let start = (WIDTH as usize).saturating_sub(title.len()) / 2;
    for (offset, character) in title.into_iter().enumerate() {
        let column = start + offset;
        if column < GRID_WIDTH {
            grid[1][column] = (character, 0x1E);
        } else {
            overflow.push((1, column, character, 0x1E));
        }
    }
}

fn draw_content(
    grid: &mut [Vec<(char, u8)>],
    view: &View<'_>,
    overflow: &mut Vec<(usize, usize, char, u8)>,
) {
    let line_count = view.lines.len();
    // The reference does not clamp `LinePos`: a rank past `LineCount` still
    // draws the `$1C` arrow row (`SRC/TXTWIND.PAS:154-158`, `189-190`).
    let selected = view.selected;
    let top = view
        .start
        .unwrap_or_else(|| selected.unwrap_or(0).saturating_sub(CONTENT_ROWS / 2))
        .min(line_count);

    for offset in 0..CONTENT_ROWS {
        let row = 3 + offset;
        for cell in grid[row].iter_mut().take(GRID_WIDTH - 2).skip(2) {
            *cell = (' ', 0x1E);
        }

        // `TextWindowDraw` uses `LinePos` as the 1-based center:
        // `lpos = LinePos - (Height div 2) + i + 2` (`SRC/TXTWIND.PAS:206-208`).
        // A 0-based `selected` therefore maps to `selected + 1 - 7 + i`.
        let lpos = match selected {
            Some(selected) => selected as isize + 1 - (CONTENT_ROWS as isize / 2) + offset as isize,
            None => top as isize + offset as isize + 1,
        };

        if lpos == 0 || lpos == line_count as isize + 1 {
            draw_separator(grid, row);
        } else if lpos >= 1 && lpos <= line_count as isize {
            let index = (lpos - 1) as usize;
            let selected_row = selected == Some(index);
            let (inner, writes) =
                format_line_cells(&view.lines[index], selected_row, view.without_formatting);
            for (column, cell) in inner.into_iter().enumerate() {
                grid[row][2 + column] = cell;
            }
            for (column, character, attribute) in writes {
                if column < GRID_WIDTH {
                    grid[row][column] = (character, attribute);
                } else {
                    overflow.push((row, column, character, attribute));
                }
            }
        } else if selected.is_some_and(|selected| selected as isize + 1 == lpos) {
            // `TextWindowDrawLine` draws the arrow row before the text/separator
            // overwrites it (`SRC/TXTWIND.PAS:154-158`); when `LinePos` is past
            // `LineCount`, only the arrows remain.
            draw_selected_arrows(grid, row);
        } else if view.viewing_file && lpos == -4 {
            draw_view_hint_first(grid, row);
        } else if view.viewing_file && lpos == -3 {
            draw_view_hint_second(grid, row);
        }
    }
}

/// `TextWindowStrInnerArrows` in `$1C` (`SRC/TXTWIND.PAS:154-157`, `652-654`).
fn draw_selected_arrows(grid: &mut [Vec<(char, u8)>], row: usize) {
    for cell in grid[row].iter_mut().take(GRID_WIDTH - 2).skip(2) {
        *cell = (' ', 0x1C);
    }
    if INNER_WIDTH > 1 {
        grid[row][2] = (cp437_char(175), 0x1C);
        grid[row][GRID_WIDTH - 3] = (cp437_char(174), 0x1C);
    }
}

/// `TextWindowStrInnerSep` (`SRC/TXTWIND.PAS:654-657`): inner blanks with a
/// CP437 `#7` marker every five cells.
fn draw_separator(grid: &mut [Vec<(char, u8)>], row: usize) {
    for (column, cell) in grid[row]
        .iter_mut()
        .enumerate()
        .take(GRID_WIDTH - 2)
        .skip(2)
    {
        let index = column - 2;
        let character = if index > 0 && index % 5 == 4 {
            cp437_char(7)
        } else {
            ' '
        };
        *cell = (character, 0x1E);
    }
}

/// `TextWindowDrawLine`'s `viewingFile` hint rows (`SRC/TXTWIND.PAS:191-197`).
fn draw_view_hint_first(grid: &mut [Vec<(char, u8)>], row: usize) {
    for cell in grid[row].iter_mut().take(GRID_WIDTH - 2).skip(2) {
        *cell = (' ', 0x1E);
    }
    write_inner(grid, row, 0, "   Use            to view text,", 0x1A);
    write_inner(grid, row, 7, "↑ ↓, Enter", 0x1F);
}

fn draw_view_hint_second(grid: &mut [Vec<(char, u8)>], row: usize) {
    for cell in grid[row].iter_mut().take(GRID_WIDTH - 2).skip(2) {
        *cell = (' ', 0x1E);
    }
    write_inner(grid, row, 1, "                 to print.", 0x1A);
    write_inner(grid, row, 12, "Alt-P", 0x1F);
}

fn write_inner(grid: &mut [Vec<(char, u8)>], row: usize, start: usize, text: &str, attribute: u8) {
    for (offset, character) in text.chars().enumerate() {
        let column = 2 + start + offset;
        if column >= GRID_WIDTH - 2 {
            break;
        }
        grid[row][column] = (character, attribute);
    }
}

/// Applies `TextWindowDrawLine` formatting (`SRC/TXTWIND.PAS:147-210`).
///
/// Returns the 45-cell inner row and the cells written by the line text. The
/// text starts at `TextWindowX + 4`; the reference writes the full
/// `TTextWindowLine` (up to 50 characters), so long lines overwrite the right
/// border and the cells beyond it (`SRC/TXTWIND.PAS:160`, `185-187`).
fn format_line_cells(
    line: &str,
    selected: bool,
    without_formatting: bool,
) -> (Vec<(char, u8)>, Vec<CellWrite>) {
    let mut inner = if selected {
        vec![(' ', 0x1C); INNER_WIDTH]
    } else {
        vec![(' ', 0x1E); INNER_WIDTH]
    };
    if selected && INNER_WIDTH > 1 {
        inner[0] = (cp437_char(175), 0x1C);
        inner[INNER_WIDTH - 1] = (cp437_char(174), 0x1C);
    }

    let characters: Vec<char> = line.chars().take(WIDTH as usize).collect();
    if characters.is_empty() {
        return (inner, Vec::new());
    }

    let mut writes = Vec::new();
    if without_formatting {
        write_line(&mut writes, 4, &characters, 0x1E);
        return (inner, writes);
    }

    match characters[0] {
        '$' => {
            // `textX := (textX - 4) + ((TextWindowWidth - Length(line)) div 2)`
            // with `textX = TextWindowX + 4` (`SRC/TXTWIND.PAS:177-181`).
            let start = (WIDTH as isize - characters.len() as isize) / 2;
            write_line(&mut writes, start.max(0) as usize, &characters[1..], 0x1F);
        }
        '!' => {
            // Marker at `textX + 2`, text at `textX + 5`
            // (`SRC/TXTWIND.PAS:167-171`).
            writes.push((6, cp437_char(16), 0x1D));
            write_line(&mut writes, 9, after_semicolon(&characters), 0x1F);
        }
        ':' => {
            // Text at `textX` (`SRC/TXTWIND.PAS:173-176`).
            write_line(&mut writes, 4, after_semicolon(&characters), 0x1F);
        }
        _ => write_line(&mut writes, 4, &characters, 0x1E),
    }

    (inner, writes)
}

fn write_line(writes: &mut Vec<CellWrite>, start: usize, text: &[char], attribute: u8) {
    for (offset, character) in text.iter().enumerate() {
        writes.push((start + offset, *character, attribute));
    }
}

/// `Pos(';', line) + 1` (`SRC/TXTWIND.PAS:168`, `174`): text after the
/// semicolon, or the whole line when there is no semicolon.
fn after_semicolon(characters: &[char]) -> &[char] {
    match characters.iter().position(|character| *character == ';') {
        Some(index) => &characters[index + 1..],
        None => characters,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: `TextWindowInit(5, 3, 50, 18)` (`SRC/ZZT.PAS:160`) and
    // `TextWindowStrTop` (`SRC/TXTWIND.PAS:648`).
    #[test]
    fn frame_uses_the_reference_geometry() {
        let grid = cells(&View::new("Title", &[]));
        assert_eq!(grid.len(), 19);
        assert_eq!(grid[0].len(), GRID_WIDTH);
        assert_eq!(grid[0][0].0, '╞');
        assert_eq!(grid[0][1].0, '╤');
        assert_eq!(grid[0][48].0, '╡');
        assert_eq!(grid[18][0].0, '╞');
        assert_eq!(grid[18][1].0, '╧');
        assert_eq!(grid[18][48].0, '╡');
        assert_eq!(grid[2][1].0, '╞');
        assert_eq!(grid[2][48].0, ' ');
        assert_eq!(grid[1][1].0, '│');
        assert_eq!(grid[1][47].0, '│');
    }

    // Reference: `TextWindowDrawTitle` centers the title on `Y + 1`
    // (`SRC/TXTWIND.PAS:102-106`).
    #[test]
    fn title_is_centered_below_the_top_border() {
        let grid = cells(&View::new("Hello", &[]));
        let title: String = grid[1][2..47]
            .iter()
            .map(|(character, _)| *character)
            .collect();
        assert!(title.contains("Hello"));
        assert_eq!(grid[1][2].1, 0x1E);
        assert_eq!(grid[1][25].1, 0x1E);
    }

    // Reference: `TextWindowDrawLine` indents plain text by two inner columns
    // (`SRC/TXTWIND.PAS:160`).
    #[test]
    fn plain_lines_start_two_columns_into_the_inner_area() {
        let lines = vec!["Plain".to_string()];
        let grid = cells(&View::new("T", &lines).selected(0));
        assert_eq!(grid[10][2].0, '»');
        assert_eq!(grid[10][3].0, ' ');
        assert_eq!(grid[10][4].0, 'P');
        assert_eq!(grid[10][46].0, '«');
    }

    // Reference: `!` draws the `#16` marker at inner offset 4 and the
    // post-semicolon text at offset 7 (`SRC/TXTWIND.PAS:167-171`).
    #[test]
    fn bang_links_use_the_reference_offsets() {
        let lines = vec!["!DOOR;Open".to_string()];
        let grid = cells(&View::new("T", &lines).selected(0));
        assert_eq!(grid[10][6].0, cp437_char(16));
        assert_eq!(grid[10][6].1, 0x1D);
        assert_eq!(grid[10][9].0, 'O');
        assert_eq!(grid[10][9].1, 0x1F);
    }

    // Reference: `$` centers the heading within the 50-column window
    // (`SRC/TXTWIND.PAS:177-181`).
    #[test]
    fn dollar_headings_use_the_window_width() {
        let lines = vec!["$Hello".to_string()];
        let grid = cells(&View::new("T", &lines).selected(0));
        let text: String = grid[10][2..47]
            .iter()
            .map(|(character, _)| *character)
            .collect();
        assert!(text.contains("Hello"));
        // `(50 - 6) div 2 - 2 = 20` inner columns; the selected arrow occupies
        // inner column 0, so the heading starts at grid column 22.
        assert_eq!(grid[10][22].1, 0x1F);
    }

    // Reference: `TextWindowDraw` centers `LinePos` in the 15-row content area
    // (`SRC/TXTWIND.PAS:201-210`).
    #[test]
    fn selection_is_vertically_centered() {
        let lines: Vec<String> = (1..=20).map(|value| format!("L{value}")).collect();
        let grid = cells(&View::new("T", &lines).selected(9));
        assert_eq!(grid[10][4].0, 'L');
        assert_eq!(grid[10][5].0, '1');
        assert_eq!(grid[10][6].0, '0');
    }

    // Reference: `TextWindowDrawLine` draws the separator row when the visible
    // range crosses `lpos = 0` or `LineCount + 1` (`SRC/TXTWIND.PAS:189-190`).
    #[test]
    fn separator_rows_appear_at_the_window_edges() {
        let lines: Vec<String> = (1..=20).map(|value| format!("L{value}")).collect();
        let grid = cells(&View::new("T", &lines).selected(0));
        assert_eq!(grid[3 + 6][6].0, cp437_char(7));
        // `TextWindowStrInnerSep` places `#7` at inner offsets 4, 9, ..., 44.
        let markers: Vec<usize> = (0..INNER_WIDTH)
            .filter(|offset| grid[3 + 6][2 + offset].0 == cp437_char(7))
            .collect();
        assert_eq!(markers, vec![4, 9, 14, 19, 24, 29, 34, 39, 44]);
    }

    // Reference: `TextWindowStrInnerArrows` writes the whole selected row in
    // `$1C` before the text overwrites it (`TXTWIND.PAS:155-160`).
    #[test]
    fn selected_row_blanks_use_the_arrow_attribute() {
        let lines = vec!["Plain".to_string()];
        let grid = cells(&View::new("T", &lines).selected(0));
        assert_eq!(grid[10][2].0, '»');
        assert_eq!(grid[10][2].1, 0x1C);
        assert_eq!(grid[10][3].1, 0x1C);
        assert_eq!(grid[10][46].0, '«');
        assert_eq!(grid[10][46].1, 0x1C);
    }

    // Reference: the `viewingFile` hint rows are cleared with `$1E` before the
    // `$1A` hint text (`TXTWIND.PAS:191-197`).
    #[test]
    fn viewing_file_hint_rows_use_the_inner_attribute() {
        let lines = vec!["one".to_string()];
        let grid = cells(&View::new("T", &lines).selected(0).viewing_file(true));
        assert_eq!(grid[3 + 2][2 + INNER_WIDTH - 1].1, 0x1E);
        assert_eq!(grid[3 + 3][2].1, 0x1E);
    }

    // Reference: the frame strings are 49 cells. A plain 50-character line is
    // written at `TextWindowX + 4` and overwrites the right border and the
    // cells beyond it (`SRC/TXTWIND.PAS:160`, `185-187`).
    #[test]
    fn long_plain_lines_overwrite_the_right_border_and_overflow() {
        let line = "X".repeat(50);
        let view = View::new("T", std::slice::from_ref(&line)).selected(0);
        let grid = cells(&view);
        assert_eq!(grid[10][4].0, 'X');
        assert_eq!(grid[10][47].0, 'X');
        assert_eq!(grid[10][48].0, 'X');

        let overflow = overflow_cells(&view);
        let row_cells: Vec<_> = overflow
            .into_iter()
            .filter(|(row, ..)| *row == 10)
            .collect();
        assert_eq!(row_cells.len(), OVERFLOW_WIDTH);
        assert_eq!(row_cells[0], (10, GRID_WIDTH, 'X', 0x1E));
        assert_eq!(
            row_cells[OVERFLOW_WIDTH - 1],
            (10, GRID_WIDTH + OVERFLOW_WIDTH - 1, 'X', 0x1E)
        );
    }

    // Reference: a 50-character `$` heading is centered at `TextWindowX` and
    // overwrites the left border (`SRC/TXTWIND.PAS:177-181`).
    #[test]
    fn long_dollar_headings_overwrite_the_left_border() {
        let line = format!("${}", "Y".repeat(49));
        let view = View::new("T", std::slice::from_ref(&line)).selected(0);
        let grid = cells(&view);
        assert_eq!(grid[10][0].0, 'Y');
        assert_eq!(grid[10][1].0, 'Y');
        assert_eq!(grid[10][47].0, 'Y');
        assert!(overflow_cells(&view).is_empty());
    }

    // Reference: a 50-character title starts at `TextWindowX` and writes one
    // cell beyond the 49-column frame (`SRC/TXTWIND.PAS:102-106`).
    #[test]
    fn long_titles_overflow_the_frame() {
        let title = "T".repeat(50);
        let view = View::new(&title, &[]);
        let grid = cells(&view);
        assert_eq!(grid[1][0].0, 'T');
        assert_eq!(grid[1][1].0, 'T');
        assert_eq!(grid[1][48].0, 'T');
        let overflow = overflow_cells(&view);
        assert_eq!(overflow, vec![(1, GRID_WIDTH, 'T', 0x1E)]);
    }

    // Reference: `TextWindowDrawLine`'s viewingFile hints
    // (`SRC/TXTWIND.PAS:191-197`).
    #[test]
    fn viewing_file_hints_are_drawn() {
        let lines = vec!["one".to_string()];
        let grid = cells(&View::new("T", &lines).selected(0).viewing_file(true));
        let hint: String = grid[3 + 2][2..47]
            .iter()
            .map(|(character, _)| *character)
            .collect();
        assert!(hint.contains("to view text"));
        let hint: String = grid[3 + 3][2..47]
            .iter()
            .map(|(character, _)| *character)
            .collect();
        assert!(hint.contains("to print"));
    }

    // Reference: `TextWindowDrawOpen` reveals ten rows from the middle outward
    // with `Delay(25)` per step (`SRC/TXTWIND.PAS:116-122`); `TextWindowDrawClose`
    // marches `StrTop`/`StrBottom` inward over ten 18 ms steps (`for iy := 0 to
    // TextWindowHeight div 2`, `:135-143`).
    #[test]
    fn open_and_close_reveal_timings_match_the_reference() {
        assert_eq!(open_reveal(Duration::ZERO), Some((9, 9)));
        assert_eq!(open_reveal(Duration::from_millis(25)), Some((8, 10)));
        assert_eq!(open_reveal(Duration::from_millis(225)), Some((0, 18)));
        assert_eq!(open_reveal(Duration::from_millis(250)), None);

        assert_eq!(close_reveal(Duration::ZERO), Some((0, 18)));
        assert_eq!(close_reveal(Duration::from_millis(18)), Some((1, 17)));
        assert_eq!(close_reveal(Duration::from_millis(144)), Some((8, 10)));
        assert_eq!(close_reveal(Duration::from_millis(162)), Some((9, 9)));
        assert_eq!(close_reveal(Duration::from_millis(180)), None);

        // Verify moving `StrTop` (`╞═...═╡`) and `StrBottom` (`╞═...═╡`) appear
        // on the active outer rows at steps 0, 1, 8, and 9.
        let lines = vec!["Hello".to_string(), "World".to_string()];
        let view = View::new("Title", &lines);
        for (elapsed_ms, top, bottom) in [(0, 0, 18), (18, 1, 17), (144, 8, 10), (162, 9, 9)] {
            let reveal = close_reveal(Duration::from_millis(elapsed_ms));
            assert_eq!(reveal, Some((top, bottom)));
            let rendered = render_closing(&view, reveal);
            if top > 0 {
                assert_eq!(rendered.cells[top - 1][0].0, TRANSPARENT);
                assert_eq!(rendered.cells[bottom + 1][0].0, TRANSPARENT);
            }
            if top == bottom {
                // `StrBottom` is written after `StrTop` on the final middle row.
                assert_eq!(rendered.cells[top][1], (cp437_char(207), 0x0F));
                assert_eq!(rendered.cells[top][2], (cp437_char(205), 0x0F));
            } else {
                assert_eq!(rendered.cells[top][0], (cp437_char(198), 0x0F));
                assert_eq!(rendered.cells[top][1], (cp437_char(209), 0x0F));
                assert_eq!(rendered.cells[top][2], (cp437_char(205), 0x0F));
                assert_eq!(rendered.cells[bottom][0], (cp437_char(198), 0x0F));
                assert_eq!(rendered.cells[bottom][1], (cp437_char(207), 0x0F));
                assert_eq!(rendered.cells[bottom][2], (cp437_char(205), 0x0F));
            }
        }
    }

    // Reference: rows outside the current reveal phase are not drawn.
    #[test]
    fn cells_with_reveal_blank_unrevealed_rows() {
        let lines = vec!["one".to_string()];
        let view = View::new("Title", &lines);
        let full = cells_with_reveal(&view, None);
        assert_eq!(full[0][0].0, '╞');
        assert_eq!(full[18][0].0, '╞');

        let grid = cells_with_reveal(&view, Some((9, 9)));
        assert_eq!(grid[0][0].0, TRANSPARENT);
        assert_eq!(grid[18][0].0, TRANSPARENT);
    }

    // The animator opens a window over 250 ms, blocks input while it reveals,
    // then closes it over 180 ms.
    #[test]
    fn animator_opens_and_closes_a_window() {
        let mut animator = TextWindowAnimator::new();
        let view = || {
            OwnedView::new(
                "Title",
                vec!["one".to_string()],
                Some(0),
                Some(0),
                false,
                false,
            )
        };
        let start = Instant::now();

        let frame = animator.observe(Some(view()), start);
        assert_eq!(frame.reveal, Some((9, 9)));
        assert!(frame.blocking);
        assert!(animator.is_animating(start));

        let frame = animator.observe(Some(view()), start + Duration::from_millis(250));
        assert_eq!(frame.reveal, None);
        assert!(!frame.blocking);
        assert!(!animator.is_animating(start + Duration::from_millis(250)));

        let frame = animator.observe(None, start + Duration::from_millis(300));
        assert_eq!(frame.reveal, Some((0, 18)));
        assert!(frame.blocking);
        assert!(animator.is_animating(start + Duration::from_millis(300)));

        let frame = animator.observe(None, start + Duration::from_millis(480));
        assert!(frame.view.is_none());
        assert!(!animator.is_animating(start + Duration::from_millis(480)));
    }

    // F0. Reference: moving the cursor onto or off a `!` line
    // redraws the hint on the same `TextWindowSelect` window; it does not call
    // `TextWindowDrawOpen` again (`SRC/TXTWIND.PAS:273-367`). The title is
    // therefore not part of `same_window`.
    #[test]
    fn hint_change_does_not_restart_the_open_animation() {
        let mut animator = TextWindowAnimator::new();
        let base = || {
            OwnedView::new(
                "Title",
                vec!["!GO;go".to_string()],
                Some(0),
                Some(0),
                false,
                false,
            )
        };
        let hinted = || {
            OwnedView::new(
                "\u{00AB}Press ENTER to select this\u{00BB}",
                vec!["!GO;go".to_string()],
                Some(0),
                Some(0),
                false,
                false,
            )
        };
        let start = Instant::now();

        let frame = animator.observe(Some(base()), start);
        assert_eq!(frame.reveal, Some((9, 9)));

        let frame = animator.observe(Some(base()), start + Duration::from_millis(250));
        assert_eq!(frame.reveal, None);

        let frame = animator.observe(Some(hinted()), start + Duration::from_millis(310));
        assert_eq!(
            frame.reveal, None,
            "the hint belongs to the same window; DOS does not redraw the frame"
        );

        // A genuinely new window (different first line) closes the old window
        // before opening the new one (`SRC/OOP.PAS:842-845`).
        let other = || {
            OwnedView::new(
                "Other",
                vec!["different".to_string()],
                Some(0),
                Some(0),
                false,
                false,
            )
        };
        let frame = animator.observe(Some(other()), start + Duration::from_millis(320));
        assert_eq!(
            frame.reveal,
            Some((0, 18)),
            "a new window content first runs TextWindowDrawClose"
        );
        assert_eq!(frame.phase, Some(RevealPhase::Close));
        assert_eq!(
            frame.view.as_ref().map(|view| view.title.as_str()),
            Some("\u{00AB}Press ENTER to select this\u{00BB}"),
            "the close animation keeps the title last drawn"
        );
    }

    // F13. Reference: a link's `goto StartParsing` runs after
    // `TextWindowDrawClose`/`TextWindowFree` (`SRC/OOP.PAS:842-845`), so the old
    // window closes before the link's new `TextWindowDrawOpen`.
    #[test]
    fn a_link_closes_the_old_window_before_opening_the_new_one() {
        let mut animator = TextWindowAnimator::new();
        let first = || {
            OwnedView::new(
                "First",
                vec!["one".to_string()],
                Some(0),
                Some(0),
                false,
                false,
            )
        };
        let second = || {
            OwnedView::new(
                "Second",
                vec!["two".to_string()],
                Some(0),
                Some(0),
                false,
                false,
            )
        };
        let start = Instant::now();
        assert_eq!(animator.observe(Some(first()), start).reveal, Some((9, 9)));
        assert_eq!(
            animator
                .observe(Some(first()), start + Duration::from_millis(250))
                .reveal,
            None
        );

        // The engine replaces the window in the same frame.
        let frame = animator.observe(Some(second()), start + Duration::from_millis(260));
        assert_eq!(frame.phase, Some(RevealPhase::Close));
        assert_eq!(frame.reveal, Some((0, 18)));
        assert_eq!(frame.view.as_ref().unwrap().title, "First");
        assert!(animator.is_animating(start + Duration::from_millis(260)));

        // 140 ms into the 180 ms close (step 7 = 126..144 ms), the old window is still on screen.
        let frame = animator.observe(Some(second()), start + Duration::from_millis(400));
        assert_eq!(frame.phase, Some(RevealPhase::Close));
        assert_eq!(frame.reveal, Some((7, 11)));
        assert_eq!(frame.view.as_ref().unwrap().title, "First");

        // Once the close finishes, the new window opens from a blank frame.
        let frame = animator.observe(Some(second()), start + Duration::from_millis(450));
        assert_eq!(frame.phase, Some(RevealPhase::Open));
        assert_eq!(frame.reveal, Some((9, 9)));
        assert_eq!(frame.view.as_ref().unwrap().title, "Second");
    }

    // Reference: a `!-FILE` link calls `TextWindowFree`/`TextWindowOpenFile`
    // and then `TextWindowDraw` without `DrawClose`/`DrawOpen`
    // (`SRC/TXTWIND.PAS:300-312`), so the viewer contents change in place.
    #[test]
    fn a_file_link_replaces_the_window_without_an_animation() {
        let mut animator = TextWindowAnimator::new();
        let first = || {
            OwnedView::new(
                "First",
                vec!["one".to_string()],
                Some(0),
                Some(0),
                true,
                false,
            )
        };
        let second = || {
            OwnedView::new(
                "Second",
                vec!["two".to_string()],
                Some(0),
                Some(0),
                true,
                false,
            )
        };
        let start = Instant::now();
        assert_eq!(animator.observe(Some(first()), start).reveal, Some((9, 9)));
        assert_eq!(
            animator
                .observe(Some(first()), start + Duration::from_millis(250))
                .reveal,
            None
        );

        animator.replace_in_place();
        let frame = animator.observe(Some(second()), start + Duration::from_millis(260));
        assert_eq!(frame.phase, None);
        assert_eq!(frame.reveal, None);
        assert_eq!(frame.view.as_ref().unwrap().title, "Second");
        assert!(!animator.is_animating(start + Duration::from_millis(260)));
    }

    // F1. Reference: `TextWindowDrawOpen` copies the saved rows
    // and grows a blank bordered frame (`TextWindowStrText`/`StrTop`/
    // `StrBottom`) over ten 25 ms steps; the separator, title, and content lines
    // are drawn only after it returns (`SRC/TXTWIND.PAS:108-127`, `285`).
    #[test]
    fn open_animation_shows_a_blank_frame_in_dos() {
        let lines = vec!["CONTENT".to_string(), "second".to_string()];
        let view = View::new("T", &lines).selected(1);
        let grid = cells_with_reveal(&view, Some((9, 9)));
        let row: String = grid[9][2..47]
            .iter()
            .map(|(character, _)| *character)
            .collect();
        assert!(
            !row.contains("CONTENT"),
            "DOS writes TextWindowStrTop/StrText during the reveal; content appears after DrawOpen"
        );
        // The single revealed row is `TextWindowStrBottom` (written after
        // `StrTop` at the same row, `SRC/TXTWIND.PAS:116-122`).
        assert_eq!(grid[9][0].0, '╞');
        assert_eq!(grid[9][GRID_WIDTH - 2].0, '╧');
        assert_eq!(grid[9][GRID_WIDTH - 1].0, '╡');
        assert_eq!(grid[9][2].0, '═');
        // The title and separator are not drawn while the frame grows; those
        // rows still show the saved board (`SRC/TXTWIND.PAS:114`).
        assert_eq!(grid[1][0].0, TRANSPARENT);
        assert_eq!(grid[2][0].0, TRANSPARENT);
    }

    // Reference: `TextWindowDrawClose` marches `StrTop`/`StrBottom` inward
    // while keeping interior content visible until `VideoMove` restores each
    // row (`SRC/TXTWIND.PAS:129-145`).
    #[test]
    fn close_animation_keeps_the_window_content() {
        let lines = vec!["CONTENT".to_string()];
        let view = View::new("Title", &lines).selected(0);
        // Step 0 (`(0, 18)`): title at row 1 and content at row 10 are visible.
        let step0 = render_closing(&view, Some((0, 18)));
        assert_eq!(step0.cells[1][22].0, 'T');

        // Step 1 (`(1, 17)`): rows 0/18 are restored, `StrTop`/`StrBottom` moved
        // to rows 1/17, and interior content at row 10 stays visible.
        let rendered = render_closing(&view, Some((1, 17)));
        assert_eq!(rendered.cells[0][0].0, TRANSPARENT);
        assert_eq!(rendered.cells[18][0].0, TRANSPARENT);
        assert_eq!(rendered.cells[1][0].0, '╞');
        assert_eq!(rendered.cells[17][0].0, '╞');
        let row: String = rendered.cells[10][2..47]
            .iter()
            .map(|(character, _)| *character)
            .collect();
        assert!(row.contains("CONTENT"));
    }

    // Reference: `PopupPromptString` writes `TextWindowStrTop`/`StrText`/
    // `StrSep`/`StrText`/`StrText`/`StrBottom` at `(3, 18)` with `$4F`,
    // centers the question on row 19, and calls
    // `PromptString(10, 22, $4F, $4E, TextWindowWidth - 16, ...)`
    // (`SRC/GAME.PAS:1059-1067`, `559-575`).
    #[test]
    fn popup_prompt_uses_the_reference_layout_and_colors() {
        let question = "Congratulations!  Enter your name:";
        let grid = popup_cells(question, "");
        assert_eq!(grid.len(), POPUP_ROWS);
        assert_eq!(grid[0].len(), GRID_WIDTH);
        assert_eq!(grid[0][0], ('╞', 0x4F));
        assert_eq!(grid[0][1], ('╤', 0x4F));
        assert_eq!(grid[0][47], ('╤', 0x4F));
        assert_eq!(grid[0][48], ('╡', 0x4F));

        assert_eq!(grid[1][0], (' ', 0x4F));
        assert_eq!(grid[1][1], ('│', 0x4F));
        // `4 + (50 - 34) div 2 = 12`; the popup origin is column 3, so the
        // question starts at relative column 9 and ends at 42.
        assert_eq!(grid[1][9], ('C', 0x4F));
        assert_eq!(grid[1][42], (':', 0x4F));
        assert_eq!(grid[1][47], ('│', 0x4F));
        assert_eq!(grid[1][48], (' ', 0x4F));

        assert_eq!(grid[2][0], (' ', 0x4F));
        assert_eq!(grid[2][1], ('╞', 0x4F));
        assert_eq!(grid[2][47], ('╡', 0x4F));

        // The arrow row uses `$4F`; the cursor is `#31` at column 10.
        assert_eq!(grid[3][7], (cp437_char(31), 0x4F));
        assert_eq!(grid[3][8], (' ', 0x4F));
        // The input row uses `$4E` for the 34-cell prompt width.
        assert_eq!(grid[4][7], (' ', 0x4E));
        assert_eq!(grid[4][40], (' ', 0x4E));
        assert_eq!(grid[4][41], (' ', 0x4F));

        assert_eq!(grid[5][0], ('╞', 0x4F));
        assert_eq!(grid[5][1], ('╧', 0x4F));
        assert_eq!(grid[5][47], ('╧', 0x4F));
        assert_eq!(grid[5][48], ('╡', 0x4F));

        let grid = popup_cells(question, "ACE");
        assert_eq!(grid[3][10], (cp437_char(31), 0x4F));
        assert_eq!(grid[4][7], ('A', 0x4E));
        assert_eq!(grid[4][8], ('C', 0x4E));
        assert_eq!(grid[4][9], ('E', 0x4E));
    }
}
