# 0012 — World editor module and `--edit` launch path

- Status: accepted
- Date: 2026-11-04
- Owners: zzt-port contributors

## Context
Milestones 1–8 delivered the world parser/writer, the ZZT-OOP interpreter, the
player engine, and the terminal game frontend. Milestone 9 adds a world editor
that opens an existing `.ZZT` world, edits boards, tiles, board metadata, and
stats (including ZZT-OOP programs and scroll text), and saves a compatible
`.ZZT`. The reference editor is `SRC/EDITOR.PAS`; its board mutations live in
`SRC/GAME.PAS` (`AddStat`, `RemoveStat`, `MoveStat`,
`BoardPrepareTileForPlacement`, `BoardCreate`, `WorldCreate`), and its prompts
and text windows live in `SRC/GAME.PAS` and `SRC/TXTWIND.PAS`.

## Decision
- Add `src/editor/` with an `Editor` state machine that operates directly on
  `world::World`/`Board`/`Stat`. The editor never constructs or ticks an
  `Engine`, keeping the game runtime and editor independent.
- Keep gameplay metadata in `engine::elements`; add editor-only metadata
  (category, shortcut, name, category heading, parameter names) in
  `src/editor/elements.rs`. Validate it against `InitElementDefs` in tests.
- Implement board mutation as free functions matching the reference indexing:
  `AddStat` appends, `RemoveStat` shifts later stats down and adjusts
  `Follower`/`Leader`, `MoveStat` swaps `Under`, and
  `BoardPrepareTileForPlacement` refuses stat 0 and clears non-top tiles.
- Represent editor stat settings as runtime-only state (`P1 = 4`, `P2 = 4`,
  `P3 = 0`, `StepX = 0`, `StepY = -1`, with object/bear overrides). They are not
  saved in `.ZZT`.
- Detach shared stat data when its text is edited and adjust `shared_from`
  targets on stat removal so `serialize_world`'s shared-data invariant holds.
  New or edited stat data zeroes the opaque DOS data-pointer bytes; unmodified
  stats keep their `data_pointer`, `unk1`, and `unk2` bytes for byte-identical
  round-trips.
- Add editor prompts, a selectable list, a stat editor, and an editable text
  window as reusable state machines. The text window uses CR-separated data,
  the reference 50-column window, and the 42-character line limit.
- Launch the editor with `zzt-port --edit <world.zzt>`; keep the existing
  `zzt-port <world.zzt>` game path unchanged. Add a usage message for missing or
  unknown arguments.
- Refuse saved games (`World.Info.IsSave`) and worlds with the `SECRET` flag.
  `--edit` starts a new empty world with a notice; `L` refuses without changing
  the current world.
- Save through `serialize_world`, preserve `.ZZT` compatibility, and set
  `World.Info.Name` to the file stem. A successful save clears `was_modified`.
  Unmodified canonical worlds remain byte-identical because the world name
  assignment preserves Pascal-string padding bytes.
- No new dependencies and no `.ZZT` format or ZZT-OOP behavior change.

## Consequences
- The editor shares the world model with the game and can be tested without a
  terminal: mutation, prompts, text windows, board creation, and save/load are
  unit or integration tests.
- The editor uses reference key bindings and sidebar layout, including the
  pattern strip (`E_SOLID`, `E_NORMAL`, `E_BREAKABLE`, `E_EMPTY`, `E_LINE`),
  color strip `9..15`, `#197` cursor, and `Drawing on|off|Text entry` mode line.
- `RemoveStat` deliberately differs from the engine runtime's stable-index
  removal; the editor matches the file-format indexing required by `.ZZT`.
- Deferred: `.BRD` transfer, `.HLP` editing, high scores, the debug prompt,
  runtime-state save, in-game editor toggles, file-list pickers, mouse/joystick/
  sound/animations, undo/redo, and differential testing.

## Alternatives considered
- Reuse the engine runtime for editing — rejected because engine stat removal
  keeps stable indices and runtime objects, while the editor must shift stats
  and adjust `Follower`/`Leader` to match the saved format.
- Put editor metadata in `engine::elements` — rejected because the editor-only
  fields would blur gameplay metadata and make drift harder to test.
- Mutate shared stat data in place — rejected because the writer requires shared
  stats to match their target; detaching edited data keeps the invariant clear.
- Launch the editor from an in-game menu — deferred because the milestone scope
  calls for an independent `--edit` path first.
