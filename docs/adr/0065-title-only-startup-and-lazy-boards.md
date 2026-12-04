# 0065 - Title-only startup, lazy board decode, and `WorldCreate` fallback

- Status: accepted
- Date: 2026-11-30
- Owners: zzt-port contributors

## Context

The reference startup calls `WorldLoad(..., true)` (`SRC/GAME.PAS:1493`). The
title-only path sets `BoardCount := 0`, `CurrentBoard := 0`, and `IsSave := true`
(`737-741`), then block-reads every board's raw bytes while decoding only
`BoardOpen(CurrentBoard)` (`743-752`). The first `P` reloads the full world
because `IsSave` is set (`1636-1638`), so title-board `#set`/`#give` effects do
not leak into play or saves.

A missing startup world calls `WorldCreate` (`1493`; `278-330`), whose empty
board displays " Untitled " (`SRC/EDITOR.PAS:181-184`). An out-of-range
`CurrentBoard` is forced to 0 before `BoardOpen` (`737-740`).

The port currently loads and decodes every board up front (ADR 0041 Option A),
rejects a world if any unvisited board is malformed (S3-1), returns
`WorldNotFound` when the startup world is missing (C6), and lets title-board
mutations reach play/saves (C3/S3-2).

## Decision

- `World` retains every board's raw bytes and a per-board decode result.
  `parse_world` succeeds when a board fails to decode: the board is stored as
  a raw placeholder with its name and error, and the error is surfaced only
  when that board is opened.
- The engine opens/decodes only the current board. Startup uses a title-only
  load (board 0 only, `IsSave = true`, `CurrentBoard = 0`); `P` reloads the
  full world.
- A missing startup world falls back to a blank `WorldCreate` world; `--edit`
  follows the same path.
- An out-of-range `CurrentBoard` is forced to 0.
- The editor decodes the boards it needs and reports a corrupt board instead
  of failing the whole world load.
- Serialization writes the original raw bytes for a board that was not decoded
  (or failed to decode), so a corrupt unvisited board survives a save.

ADR 0041's Option A full-load startup is superseded. The `.ZZT`/`.SAV` byte
layout is unchanged.

## Consequences

- C3/S3-2, C6, S3-1, and S3-11 are fixed; P2.7 (lazy board decode) and Phase 3
  (title-only startup) become possible.
- The startup loading-indicator frame count changes; the port's progress-aware
  loader may still differ from the reference's one-frame title-only load.
- `World` gains raw-board/error fields (a port-side model addition, not a file
  format change); `Engine` carries the same per-board state.
- A corrupt reachable board is refused safely when opened; the reference's
  behavior there is undefined.
- `--edit` and `--configure` remain port-only CLI extensions.

## Alternatives considered

- **Keep eager full decoding.** Rejected: one corrupt unvisited board rejects
  the whole world, unlike DOS.
- **Fail the load on a corrupt board.** Rejected: DOS loads the world and only
  touches the board when entered.
- **Silently substitute a blank board.** Rejected: it would lose the original
  bytes on save; the raw-byte placeholder preserves them.

## Amendment 2026-12-02

The first `P` after the title-only load reloads the full world, and
`WorldLoad` opens the current board (`SRC/GAME.PAS:752`, `1636-1638`). The
reference then calls `BoardChange(ReturnBoardId)` before `BoardEnter`
(`1643-1644`). That writes `E_PLAYER` with the player color under stat 0 and
closes and reopens the board (`270-276`). The port's reload path built the
engine and called `begin_play` without that step, so a stored non-player stat-0
tile, or a player tile with a different color, survived into play. The reload
now calls `Engine::board_change_to_current` before `begin_play`. This was
RUNTIME-CONFIRMED with ZZT.EXE 3.2 in DOSBox 0.74: on the N1 world, the DOS save
holds an empty square where the stored element 2 sat, and the port now matches
every stat, every tile and the board info of that save
(`src/tui/tests.rs::p_reload_resets_the_stat_zero_tile_to_a_player`).
