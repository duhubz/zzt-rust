# 0040 — ZZT-OOP `OopWord` clobber and raw tile-name matching

- Status: Accepted (implemented 2026-11-10)
- Date: 2026-11-10
- Owners: zzt-port contributors

## Context

The Milestone 35 audit recorded two ZZT-OOP behavior differences that the
follow-up session was approved to fix (DIV-143 and DIV-145). Both change
observable ZZT-OOP behavior, so they need an ADR before implementation.

- `OopIterateStat` writes the global `OopWord` as it scans object names
  (`SRC/OOP.PAS:217-260`). `#ZAP`/`#RESTORE` then call `OopFindLabel` with
  `OopWord` on every loop iteration (`SRC/OOP.PAS:702-724`). For an
  `object:label` target, the first successful lookup leaves `OopWord` holding
  the matched object's name, so the next iteration searches for that name
  instead of the original target. The port kept the original label for every
  iteration, so it could zap or restore more matches than the reference.
- `OopParseTile` compares the raw `OopWord` (which `OopReadWord` lets keep `:`
  and `_`) against `OopStringToWord(ElementDefs[i].Name)` / `ColorNames[i]`
  (`SRC/OOP.PAS:350-375`). The right side is normalized (punctuation dropped);
  the left side is not. The port normalized both sides, so it accepted
  `SLIDER_NS`, `SLIDER:NS`, and `:` for `SLIDERNS`/`E_BOARD_EDGE`.

## Decisions

### 1. Model the global `OopWord` clobber inside `#ZAP`/`#RESTORE` (DIV-143)

`Executor::find_label` returns both the match position and the value the
reference's global `OopWord` holds after `OopFindLabel`:

- a no-colon target (source-stat lookup) does not call `OopIterateStat`, so
  `OopWord` stays the original label;
- `ALL`, `OTHERS`, and `SELF` lookups do not read object names, so `OopWord`
  stays the original label;
- a named `object:label` lookup calls `OopIterateStat`, which reads the matched
  object's `@` name into `OopWord`; that name is returned.

`#ZAP` and `#RESTORE` use the returned value for the next loop iteration, and
`#RESTORE` also uses it for its inner `\r'<word>\r` scan. The port does not add a
general mutable `OopWord` field: every other command reads its own word before
using it, so the clobber is only observable in these loops. `#SEND` ignores the
returned word, matching its reference behavior.

### 2. Compare the raw left-side word for tile names (DIV-145)

`element_id`/`color_value` compare the already-uppercased `OopWord`
case-insensitively but do not strip punctuation from the left side. The right
side is still normalized with `normalize_tile_name` (the port of
`OopStringToWord`). As a result:

- `SPINNINGGUN`, `SLIDERNS`, `RED`, and the other documented names match;
- `SLIDER_NS`, `SLIDER:NS`, and `:` do not;
- the empty word still selects `E_BOARD_EDGE` because the reference's
  `ElementDefs[1].Name` is empty and `OopStringToWord('') = ''`.

Malformed tile parses keep the existing typed errors (`Bad #BECOME`,
`Bad #PUT`, `Bad #CHANGE`).

## Consequences

- DIV-143 and DIV-145 move to `CLOSED`, pinned by the new interpreter tests and
  the updated tokenizer test. The engine-side DIV-141/DIV-142/DIV-144 fixes are
  recorded in the same follow-up but do not change ZZT-OOP behavior.
- Programs that relied on the port's permissive spellings or on zapping every
  same-named object now behave like the reference. Worlds that used the
  reference-valid spellings are unaffected.
- `OopIterateStat` still uses retained names for runtime-dead slots (DIV-125),
  and `#BIND` still copies rather than shares programs (DIV-121). Those remain
  separately recorded divergences.
- The reference's 20-character `OopWord` cap and reader limits are unchanged
  (DIV-123).
