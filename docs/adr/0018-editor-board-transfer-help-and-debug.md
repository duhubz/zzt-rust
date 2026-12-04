# 0018 — Editor board transfer, help-file editing, and debug prompt

- Status: accepted
- Date: 2026-11-04
- Owners: zzt-port contributors

## Context
The editor implements painting, board management, stats, and text windows, but
three reference commands are still missing: `.BRD` board transfer
(`EditorTransferBoard`, `SRC/EDITOR.PAS:528-586`, `T`), `.HLP` editing
(`EditorEditHelpFile`, `EDITOR.PAS:1021-1037`, `!`), and the debug prompt
(`GameDebugPrompt`, `SRC/GAME.PAS:1354-1409`, `?`). The editor's text window is
currently tied to stat programs, so a second target is needed for standalone
text files.

## Decision
- Expose `world::parse_board_bytes`/`serialize_board_bytes` as thin wrappers
  around the existing board record parser/writer. A `.BRD` is a two-byte
  little-endian length plus one board record (`BoardClose`, `GAME.PAS:152-214`).
- Implement `Editor::export_board`/`import_board`:
  - `T` shows `Transfer board:` with `Import Export` starting on `Export`
    (`EDITOR.PAS:534-535`), then an eight-character alphanumeric prompt with
    the `.BRD` extension.
  - Import replaces the current board and clears all four neighbors
    (`EDITOR.PAS:558-561`).
  - Names resolve case-insensitively; export resolves an existing case variant
    before writing and uses `fsutil::write_atomic` (`SRC/EDITOR.PAS:567-568`).
  - `SavedBoardFileName` takes the prompt result before validation, matching
    `SidebarPromptString`'s `var` filename (`SRC/GAME.PAS:631-645`): a failed
    transfer or an empty Enter still remembers the typed name, while Esc
    restores the old buffer.
  - Import reads only the two-byte length plus that many record bytes
    (`EDITOR.PAS:546-550`) and rejects over-cap stat counts
    (`MAX_STAT`, `GAMEVARS.PAS:30`).
  - A malformed length or record returns `EditorError::InvalidBoardFile` and
    leaves the board untouched. This is a deliberate safety divergence: the
    reference blanks the board on an I/O error (`EDITOR.PAS:553-556`).
  - Import sets `was_modified` so quitting prompts to save the imported board;
    the reference does not set `wasModified` in `EditorTransferBoard`
    (`EDITOR.PAS:528-586`).
- Implement `Editor::read_help_file`/`write_help_file`:
  - `!` prompts `File to edit`, opens `<name>.HLP` (case-insensitively) in the
    editable text window, and saves on Escape (`EDITOR.PAS:1021-1037`).
  - A missing file opens empty so the command can create one.
  - Reads accept CRLF, LF, and lone CR; writes use CRLF, matching DOS
    `TextWindowSaveFile` (`TXTWIND.PAS:518-617`).
- Generalize the UI text editor with a `TextTarget` enum (`Stat` or
  `HelpFile`) instead of a bare stat ID.
- Implement `Editor::debug_command` for the editor `?` prompt:
  - upper-case input, `+`/`-` set/clear a world flag (`OOP.PAS:314-332`);
  - `HEALTH`, `AMMO`, `KEYS`, `TORCHES`, `TIME`, `GEMS`, `DARK`, and `ZAP`
    follow `GAME.PAS:1382-1403`;
  - `DARK` is set or cleared by the prefix, not toggled; `ZAP` removes stats
    and clears the four tiles around stat 0.
  - The editor keeps a `DebugEnabled` flag with the reference semantics
    (`ZZT.PAS:167`, `GAME.PAS:1380`): it starts false, is updated by `?`
    (including Esc with an empty buffer), and survives loads/new worlds within
    one editor session. A new `Editor` (menu handoff or `--edit`) starts false;
    the reference keeps the value process-global. Setting `DEBUG` allows the
    `L` load of saved games and `SECRET` worlds (`EDITOR.PAS:736-749`); a world
    file's `DEBUG` flag alone does not enable the gate, and the initial
    `Editor::open` refusal stays unconditional (`EDITOR.PAS:621-624`).
- Resolve `.BRD` transfer files and `!`-edited `.HLP` files from the process
  working directory, matching the reference's DOS current directory
  (`EDITOR.PAS:540`, `567`, `1021-1037`). `Editor::working_directory` is a
  test/embedding override (DIV-210, closed 2026-12-02).
- Keep debug writes out of `was_modified`, matching the reference editor loop.
- Defer editor high-score editing: the reference has no editor command for it
  (`HighScoresDisplay`/`HighScoresAdd` are only called from `GAME.PAS:1598`,
  `1668`). Defer the in-game `?` prompt to a later game-flow milestone.

## Consequences
- Boards can move between worlds through the reference `.BRD` format, and the
  world file format is unchanged.
- Help files can be created and edited in the terminal editor with DOS line
  endings.
- The debug prompt exposes the reference flags and cheats without a separate
  developer build.
- A malformed `.BRD` cannot destroy the board being edited.
- No `.ZZT`/`.SAV`/`.HI` format change and no ZZT-OOP behavior change.

## Alternatives considered
- Reuse the stat text editor for `.HLP` by storing a fake stat — rejected
  because help files are not world data and would leak into the save path.
- Always append `.BRD`/`.HLP` even when the typed name carries the extension —
  rejected as a small tolerance; the reference prompt cannot type `.`.
- Mirror the reference's blank-board recovery on import errors — rejected
  because losing the edited board on a typo is worse than reporting the error.
- Toggle `DARK` on every call — rejected; the reference sets it from the
  `+`/`-` prefix (`GAME.PAS:1394-1396`).

## Amendment — 2026-12-02 (session carry, T7-2/DIV-069/DIV-070)

The editor's `DebugEnabled` and `SavedBoardFileName` are no longer reset by each
new `Editor`. P3.1 (ADR 0064) moved both into the process-global `SessionState`,
so the editor `L` load keeps the debug gate across the TUI/editor handoff and
the typed `.BRD` name survives a re-entry (T7-2). The editor `Debug: ...`
message was removed by P7.7 (DIV-070), so `?` only applies the command and
leaves the sidebar state as the reference does. The `.BRD`/`.HLP` location is
no longer a convenience divergence: the 2026-12-02 audit follow-up (DIV-210)
resolves transfer/edited help files from the working directory like DOS, using
`Editor::working_directory` only as a test override; T7-1's
remembered-name-on-failure behavior is DIV-208.
