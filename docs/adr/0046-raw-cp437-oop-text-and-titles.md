# 0046 — Raw CP437 OOP text and untrimmed `@` titles

- Status: Accepted (implemented 2026-11-10)
- Date: 2026-11-10
- Owners: zzt-port contributors

## Context

The reference keeps OOP text as raw bytes. `OopReadLineToEnd` appends each
`OopChar` until NUL/CR and returns a Pascal `string` (`SRC/OOP.PAS:474-485`).
`OopExecute` appends a text line from the raw first byte plus
`OopReadLineToEnd` (`SRC/OOP.PAS:819-822`). For a multi-line window it reads the
`@` line raw from position 0 and uses it as the title when non-empty
(`SRC/OOP.PAS:831-841`), preserving leading and trailing padding.
`TextWindowDrawLine` writes those raw bytes to the DOS screen, which interprets
them as CP437 (`SRC/TXTWIND.PAS:147-199`).

The port decoded program text with `String::from_utf8_lossy` and `ch as char`
(Latin-1), and `Program::parse` trimmed `@` titles. High bytes therefore rendered
as Latin-1 code points instead of CP437 glyphs, and padded titles lost their
spaces. DIV-119 records the difference.

## Decision

- Add a neutral `src/cp437.rs` module that owns the CP437 table and
  `cp437_char`/`decode_cp437`/`encode_cp437`. `src/tui/cp437.rs` re-exports the
  existing `cp437_char`/`encode_cp437` paths so the TUI, editor, and `zztdat`
  call sites stay unchanged.
- Keep OOP program bytes byte-preserving internally. `Program::parse` uses
  `cp437::raw_string` (one byte per Latin-1 code point) instead of lossy UTF-8,
  and `Executor::run`/`read_line_to_end` continue to append `ch as char`.
  `Program.source` remains the exact raw bytes.
- Stop trimming `@` titles. The parsed `Object::name` keeps leading/trailing
  spaces and high bytes; `Program::parse` only records it from the first line,
  matching the reference's position-0 read.
- Decode to CP437 only at the display/window boundary:
  - `EngineHost::show_text` decodes the title and every line before constructing
    the engine `TextWindow`.
  - `EngineHost::message` decodes a single-line OOP message before
    `DisplayMessage`.
  - `Engine::display_message` stores `Board.Info.Message` as CP437 bytes through
    `PascalString::assign_bytes`; `Engine::message_state` decodes it when drawn.
- Keep the existing empty-title defaults: `Interaction` for objects and `Scroll`
  for scrolls. A title containing only spaces is non-empty and is preserved.
- The editor's byte-oriented text path remains byte-oriented; it already decodes
  CP437 for display.

## Consequences

- DIV-119 is `CLOSED`, pinned by
  `tests/milestone31.rs::oop_text_decodes_cp437_and_preserves_padded_titles`,
  `tests/milestone31.rs::empty_oop_titles_keep_interaction_and_scroll_defaults`,
  `tests/milestone31.rs::high_byte_oop_text_survives_a_sav_round_trip`,
  `oop::parser::tests::object_name_keeps_padding_and_raw_high_bytes`, and
  `cp437::tests::raw_bytes_decode_to_cp437_only_at_the_display_boundary`.
- Public `Program`/`Statement` strings now hold byte-preserving Latin-1 code
  points rather than lossy UTF-8. Consumers that display them must call
  `cp437::decode_raw`; the engine and TUI already do.
- `.ZZT`/`.SAV` program bytes and `DataPos` are unchanged; CP437 decoding is
  display-only. `Board.Info.Message` stays raw CP437 bytes in files and is
  decoded for the message row.
- The CP437 table moved out of the TUI so `src/oop`/`src/engine` do not depend on
  the terminal layer.
