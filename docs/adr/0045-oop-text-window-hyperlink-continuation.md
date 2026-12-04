# 0045 — OOP text-window hyperlink same-pass continuation

- Status: Accepted (implemented 2026-11-10)
- Date: 2026-11-10
- Owners: zzt-port contributors

## Context

After a multi-line OOP text window closes, the reference checks
`Length(textWindow.Hyperlink) <> 0` and calls
`OopSend(statId, textWindow.Hyperlink, false)`. When the source stat receives
the label, `OopSend` writes that stat's `DataPos`; the caller then does
`goto StartParsing` (`SRC/OOP.PAS:831-849`, especially `847-849`). The label
therefore runs in the same `OopExecute` pass, starting at the position
`OopSend` wrote. `StartParsing` resets the local text-window state, stop flags,
and instruction count, but not the `position` variable (`SRC/OOP.PAS:545-552`).

The port sent the label through `Interpreter::send` and returned; the label ran
on the source stat's next tick. DIV-120 records the difference. Four official
worlds use hyperlinks (TOWN, CAVES, CITY, and DEMO), and CAVES' `!DOYES;Yes`
label is the clearest real-world case.

## Decision

`Engine::send_text_window_link` now:

1. Takes and closes the open text window.
2. Sends the selected label to the window's source stat with the reference
   positive-stat/self-lock semantics (`SRC/OOP.PAS:487-515`).
3. Returns whether the source stat received the label.
4. When it did, runs one `Interpreter::execute` pass for the source stat using
   the position `OopSend` wrote. This is the `StartParsing` continuation: the
   pass has fresh local text-window, stop, and instruction-count state, while
   the stat position is retained.
5. Applies the post-`OopExecute` `StepX`/`StepY` move, because
   `ElementObjectTick` does that after the whole pass, including a continuation
   (`SRC/ELEMENTS.PAS:940-945`).
6. Reconciles moved/replaced/removed objects and syncs stat fields as a normal
   object tick does.

A non-self send (`TARGET:GO`) returns false, so no continuation runs; the target
executes the label on its next tick. This matches `OopSend`'s return value: it is
true only when `iStat = statId`.

## Recursion bound

One continuation pass runs per `send_text_window_link` call. The reference's
`TextWindowSelect` is blocking and interactive: if the continuation opens another
window, the next hyperlink selection is another user action, which the port models
as another call. Within a pass, the interpreter keeps its existing 32-instruction
guard, which bounds `#SEND`/`#RESTART` loops. No unbounded recursion is possible
from the engine API.

## Consequences

- DIV-120 is `CLOSED`, pinned by
  `tests/milestone31.rs::caves_style_self_hyperlink_runs_the_label_in_the_same_pass`,
  `tests/milestone31.rs::oop_text_window_formats_selects_and_sends_a_self_label`,
  and the non-self assertions in
  `tests/milestone31.rs::oop_text_window_sends_an_object_label` and
  `oop_text_window_sent_label_runs_conditional_target_program`.
- The TUI no longer closes the window before sending; the send path owns the
  close so a successful self-send can continue immediately.
- A continuation that opens another text window returns to the TUI for the next
  user selection, so nested interactive windows remain one call per selection.
- Residual: a continuation label's `#WALK`/`#GO` step is applied in the send
  call, matching the reference's post-`OopExecute` `ElementObjectTick` step. If
  the continuation opens another window, the port applies the step while that
  window is displayed; this follows the port's existing window-open tick
  behavior, where the asynchronous tick returns before the reference's blocking
  `TextWindowSelect` would have. The retained step still applies on the next tick
  as in the reference.

## Amendment 2026-12-01 (fix-plan P6.4)

A link continuation that removes an earlier stat shifts the executing slot.
Superseded 2026-12-02: P6.4 restored the shifted object's pre-continuation
`DataPos`/step so it ticked in the resumed cycle. DOS does not do this. The
`with Board.Stats[statId]` record and `var position` alias continue on the
shifted stat (`SRC/OOP.PAS:517-552`, `SRC/GAME.PAS:942-943`), so the rest of the
continuation, including its `#END`, runs against the shifted stat's record. The
port now keeps that result. RUNTIME-CONFIRMED with ZZT.EXE 3.2 in DOSBox 0.74:
the shifted walker is left at (20,6) with `DataPos` -1 and never walks
(`tests/round1_quirks.rs::a_link_removing_an_earlier_stat_ends_the_shifted_walker`).

The window's `InputUpdate` clears the pre-window delta and key
(`SRC/TXTWIND.PAS:287-290`; N2). When the interrupted cycle resumes, the
closing key's delta/key are merged in, so Shift+Left/Right accepting a scroll
steps the player (`SRC/ELEMENTS.PAS:1393-1400`; N5). A stat-0 touch that opened
a window before the tick sets `touch_window_pending`, so the same tick runs
after close (`SRC/ELEMENTS.PAS:1391-1493`; N3). Modal keys opened inside
`ElementPlayerTick` no longer block the whole cycle (`N4`).
