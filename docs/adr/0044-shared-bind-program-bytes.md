# 0044 — Shared `#BIND` program bytes and save links

- Status: Accepted (implemented 2026-11-10)
- Date: 2026-11-10
- Owners: zzt-port contributors

## Context

The reference stores an object's program in the stat record's `Data` pointer.
`#BIND` frees the binder's data and adopts the target stat's `Data`/`DataLen`
pointer (`SRC/OOP.PAS:791-799`), so the binder and target share one byte buffer.
`#ZAP` and `#RESTORE` write through `Board.Stats[labelStatId].Data`
(`SRC/OOP.PAS:702-724`), which makes a label change on one sharer visible to
every other sharer. `RemoveStat` avoids freeing a buffer that another stat still
points at (`SRC/GAME.PAS:927-939`). `BoardClose` detects the shared pointer and
writes the later stat's `DataLen` as a negative index to the earlier stat
(`SRC/GAME.PAS:192-208`).

The port already parsed and wrote negative `DataLen` links (`Stat::shared_from`)
and had `#BIND` copy the target's program, labels, and name into independent
bytes (`src/oop/interpreter.rs::Executor::bind`). It therefore lost the shared
mutation behavior after `#BIND` and wrote independent bytes instead of a
negative link. DIV-121 records both differences.

## Decision

Add a runtime `program_group: u64` to `Object`. Objects in the same group hold
identical `program`/`labels` copies and represent one reference `Data` pointer:

- `Object::new`/`Object::placeholder` start a fresh group.
- `#BIND` copies the target's program, labels, and name and joins the target's
  group (`SRC/OOP.PAS:791-799`). Rebinding leaves the old group's other members
  untouched.
- `#ZAP`/`#RESTORE` apply the byte and label-state change to every live member
  of the affected group (`SRC/OOP.PAS:702-724`). `#BECOME`/`#DIE` detach the
  replaced stat into a fresh group because the replacement uses
  `StatTemplateDefault` and no data (`SRC/GAME.PAS:898-920`).
- Loading assigns groups from `Stat::shared_from`, so a file's negative
  `DataLen` links become runtime sharing.
- `sync_runtime_programs` writes each live object's bytes into its stat and
  chooses the earliest index in each group as the byte owner; later members get
  `shared_from` set to the largest earlier member of the group, not the owner.
  `BoardClose`'s dedup scan (`SRC/GAME.PAS:192-198`) walks every earlier stat
  with no `break`, so the last match wins: three sharers save as `-1,-2`, not
  `-1,-1`. The P2.1 fix replaced the original first-owner link. The scan runs
  only when `DataLen > 0` (`194-199`), so an empty group member (for example
  after `#BIND ALL` targets an empty stat, `SRC/OOP.PAS:225-227`, `791-799`)
  keeps `DataLen 0` and is not linked (P2.3).

The port keeps identical copies rather than `Rc<RefCell<...>>` because the
engine clones the object vector after each OOP pass and exposes `Object.program`
as a plain byte vector to tests and engine helpers. Group propagation keeps the
ownership model unchanged and confines sharing semantics to the interpreter and
save path.

## Consequences

- DIV-121 is `CLOSED`, pinned by interpreter tests for bind/zap sharing and
  group detachment and by an engine test for the negative `DataLen` link and
  reload.
- Saved `.ZZT`/`.SAV` files record bind-created sharing in the reference's
  index order, including the largest earlier sharer (`-1,-2`) for groups of
  three or more, so file bytes and post-load sharing match. P2.1 pins both the
  two-sharer control and the three-sharer case.
- Stat removal keeps the surviving members of a shared group linked in the same
  largest-earlier order (`shared_data_group`/`relink_shared_group`), so removing
  the middle of a `[data, -1, -2]` chain saves `[data, -1]` instead of
  detaching the last sharer (P2.2, O4-2).
- Empty shared data is never written as a negative link: `sync_runtime_programs`
  skips members whose program bytes are empty, matching `BoardClose`'s
  `DataLen > 0` guard (P2.3, O4-8), pinned by
  `engine::tests::snapshots::an_empty_bound_group_member_saves_with_zero_length_in_dos`.
- `#ZAP`/`#RESTORE` on a bound object now affects the target, matching official
  worlds that bind and then zap/restore.
- `Object` gains a public `program_group` field. `Object::new` assigns a fresh
  group from a process-wide atomic counter; the value is runtime-only and is
  not serialized.
- Residual: when a save compacts a dead stat that was a group's earliest member,
  `world::compact_stat` clears links that pointed at the removed owner. Runtime
  sharing among the surviving members still holds until the save, but the saved
  file stores them as independent copies. This narrows, but does not fully
  eliminate, the owner-removal save-layout difference; it is recorded in the
  DIV-121 target.
- DIV-124's safe stat-ID bounds and DIV-125's dead-slot skip remain unchanged.
