#!/usr/bin/env python3
"""Copy the Reconstruction sources and add the VG-001 oracle hooks.

This script never edits `reference/`. It reads the vendored sources, writes a
generated copy under `extras/differential/build/src`, and applies the small
test-only patches described in `extras/differential/README.md`.
"""

from __future__ import annotations

import argparse
import shutil
from pathlib import Path


def patch_gamevars(path: Path) -> None:
    text = path.read_text(encoding="latin-1")
    marker = "implementation"
    if marker not in text:
        raise SystemExit(f"{path}: missing implementation marker")

    # Turbo Pascal records are packed; FPC's default alignment would shift the
    # on-disk WorldInfo/TStat fields. Force byte packing for the file format.
    interface = "\ninterface\n"
    if interface not in text:
        raise SystemExit(f"{path}: interface marker not found")
    text = text.replace(interface, interface + "{$PACKRECORDS 1}\n", 1)

    # The DOS reference reads `ElementDefs[Element]` for out-of-range text IDs
    # (above `MAX_ELEMENT = 53`) and relies on adjacent memory being benign.
    # FPC's build crashes on the same access, so extend the generated array to
    # 0..255; the extra entries stay zero-initialized, which gives the oracle
    # the same safe fallback the port uses (no draw proc, not visible in dark).
    element_defs = "ElementDefs: array[0 .. MAX_ELEMENT] of TElementDef;"
    if element_defs not in text:
        raise SystemExit(f"{path}: ElementDefs declaration anchor not found")
    text = text.replace(
        element_defs,
        "ElementDefs: array[0 .. 255] of TElementDef;",
        1,
    )

    hooks = """\nvar
\tOracleMode: boolean;
\tOracleStepMode: boolean;
\tOracleFirstCall: boolean;
\tOraclePrimed: boolean;
\tOracleStartTick: integer;
\tOracleSeed: longint;
{ Text-window close support: the oracle exits the cycle when a window opens
  (`TXTWIND.PAS` hook) and resumes the interrupted stat loop when the injected
  Esc closes it (`SRC/TXTWIND.PAS:362-366`, `SRC/GAME.PAS:1570-1591`). }
\tOracleResumePending: boolean;
\tOracleResumeCycle: boolean;
\tOracleResumeStat: integer;

{ TP7-compatible Random. FPC 3.2.2's System.Random defaults to Xoshiro128,
  not the Turbo Pascal LCG the reference was built with; the RTL cannot be
  rebuilt with FPC_USE_SIMPLE_RANDOM here, so shadow the System identifiers for
  every unit that uses GameVars. SOUNDS.PAS does not use GameVars, but its
  startup drum-table Random calls run before the trace seed is applied and
  sound is diagnostic only (DIV-030/DIV-044). }
var
\tRandSeed: longint;
function Random(Range: integer): integer;

"""
    text = text.replace(marker, hooks + marker, 1)

    rng_impl = """implementation

function Random(Range: integer): integer;
\tvar
\t\ts: cardinal;
\tbegin
\t\ts := cardinal(RandSeed) * 134775813 + 1;
\t\tRandSeed := longint(s);
\t\tif Range <= 0 then
\t\t\tRandom := 0
\t\telse
\t\t\tRandom := integer((int64(s) * int64(Range)) shr 32);
\tend;

"""
    if text.count(marker) != 1:
        raise SystemExit(f"{path}: expected one implementation marker")
    text = text.replace(marker, rng_impl, 1)
    path.write_text(text, encoding="latin-1")


def patch_input(path: Path) -> None:
    text = path.read_text(encoding="latin-1")
    marker = "implementation"
    if marker not in text:
        raise SystemExit(f"{path}: missing implementation marker")
    hooks = """\nvar
\tOracleUseInputQueue: boolean;
\tOracleInputKey: byte;
\tOracleDeltaX, OracleDeltaY: integer;
\tOracleShift: boolean;

"""
    text = text.replace(marker, hooks + marker, 1)

    # Win32 has no DOS joystick port; the oracle drives input through the queue.
    port_assign = "\t\tPort[PORT_JOYSTICK] := 0;"
    if port_assign not in text:
        raise SystemExit(f"{path}: joystick write anchor not found")
    text = text.replace(
        port_assign,
        "\t\t{ Port stub: no joystick port on Win32 }",
        1,
    )
    if "Port[PORT_JOYSTICK]" not in text:
        raise SystemExit(f"{path}: joystick read anchor not found")
    # `$30` means "no button pressed" and also terminates the coordinate loop.
    text = text.replace("Port[PORT_JOYSTICK]", "$30")

    begin = "procedure InputUpdate;\n\tvar\n\t\tjoyXraw, joyYraw: integer;\n\t\tjoyX, joyY: integer;\n\t\tregs: Registers;\n\tbegin\n"
    injected = """\t\tif OracleUseInputQueue then begin
\t\t\tInputKeyPressed := Chr(OracleInputKey);
\t\t\tInputDeltaX := OracleDeltaX;
\t\t\tInputDeltaY := OracleDeltaY;
\t\t\tInputShiftPressed := OracleShift;
\t\t\tInputJoystickMoved := false;
\t\t\texit;
\t\tend;
"""
    if begin not in text:
        raise SystemExit(f"{path}: InputUpdate body anchor not found")
    text = text.replace(begin, begin + injected, 1)
    path.write_text(text, encoding="latin-1")


def patch_video(path: Path) -> None:
    text = path.read_text(encoding="latin-1")

    # Export a plain screen buffer; Win32 has no B800 text segment and FPC does
    # not accept the Turbo Pascal inline assembler used by the reference.
    marker = "\t\tVideoCursorVisible: boolean;\n"
    if marker not in text:
        raise SystemExit(f"{path}: VideoCursorVisible marker not found")
    text = text.replace(
        marker,
        marker + "\t\tVideoScreen: array[0..3999] of byte;\n",
        1,
    )

    start = text.find("{$F+}")
    if start < 0:
        raise SystemExit(f"{path}: VideoWriteText anchor not found")
    for name in (
        "VideoWriteTextCO80",
        "VideoWriteTextCO40",
        "VideoWriteTextBW80",
        "VideoWriteTextBW40",
    ):
        if f"procedure {name}(x, y, color: byte; text: TVideoLine);" not in text:
            raise SystemExit(f"{path}: {name} anchor not found")
    if "procedure VideoMove(x, y, chars: integer; data: pointer; toVideo: boolean);" not in text:
        raise SystemExit(f"{path}: VideoMove anchor not found")

    replacement = """procedure VideoWriteScreen(x, y, color: byte; text: TVideoLine; columns: integer);
\tvar
\t\ti, offset: integer;
\tbegin
\t\toffset := (y * columns + x) * 2;
\t\tfor i := 1 to Length(text) do begin
\t\t\tif (offset >= 0) and (offset + 1 < 4000) then begin
\t\t\t\tVideoScreen[offset] := Ord(text[i]);
\t\t\t\tVideoScreen[offset + 1] := color;
\t\t\tend;
\t\t\tInc(offset, 2);
\t\tend;
\tend;

procedure VideoWriteTextCO80(x, y, color: byte; text: TVideoLine);
\tbegin
\t\tVideoWriteScreen(x, y, color, text, 80);
\tend;

procedure VideoWriteTextCO40(x, y, color: byte; text: TVideoLine);
\tbegin
\t\tVideoWriteScreen(x, y, color, text, 40);
\tend;

procedure VideoWriteTextBW80(x, y, color: byte; text: TVideoLine);
\tbegin
\t\tVideoWriteScreen(x, y, color, text, 80);
\tend;

procedure VideoWriteTextBW40(x, y, color: byte; text: TVideoLine);
\tbegin
\t\tVideoWriteScreen(x, y, color, text, 40);
\tend;

function VideoConfigure: boolean;
\tbegin
\t\tVideoConfigure := true;
\tend;

procedure VideoInstall(columns, borderColor: integer);
\tbegin
\t\tVideoColumns := columns;
\t\tVideoBorderColor := borderColor;
\t\tVideoMonochrome := false;
\t\tif columns = 80 then
\t\t\tVideoWriteText := VideoWriteTextCO80
\t\telse
\t\t\tVideoWriteText := VideoWriteTextCO40;
\t\tFillChar(VideoScreen, SizeOf(VideoScreen), 0);
\tend;

procedure VideoUninstall;
\tbegin
\tend;

procedure VideoSetCursorShape(value: integer);
\tbegin
\tend;

procedure VideoShowCursor;
\tbegin
\t\tVideoCursorVisible := true;
\tend;

procedure VideoHideCursor;
\tbegin
\t\tVideoCursorVisible := false;
\tend;

procedure VideoSetBorderColor(value: integer);
\tbegin
\t\tVideoBorderColor := value;
\tend;

procedure VideoMove(x, y, chars: integer; data: pointer; toVideo: boolean);
\tvar
\t\toffset: integer;
\tbegin
\t\toffset := (y * VideoColumns + x) * 2;
\t\tif toVideo then
\t\t\tMove(data^, VideoScreen[offset], chars * 2)
\t\telse
\t\t\tMove(VideoScreen[offset], data^, chars * 2);
\tend;

begin
\tVideoBorderColor := 0;
\tVideoColumns := 80;
\tVideoWriteText := VideoWriteTextBW80;
\tVideoTextSegment := 0;
\tVideoMonochrome := false;
\tVideoTextPointer := Addr(VideoScreen);
\tVideoCursorVisible := true;
end.
"""
    text = text[:start] + replacement
    path.write_text(text, encoding="latin-1")


def patch_sounds(path: Path) -> None:
    text = path.read_text(encoding="latin-1")
    marker = "implementation"
    hooks = """\nvar
\tOracleFastTime: boolean;

"""
    text = text.replace(marker, hooks + marker, 1)

    anchor = """function SoundHasTimeElapsed(var counter: integer; duration: integer): boolean;
\tvar
\t\thour, minute, sec, hSec: word;
\t\thSecsDiff: word;
\t\thSecsTotal: integer;
\tbegin
"""
    injected = """\t\tif OracleFastTime then begin
\t\t\tSoundHasTimeElapsed := true;
\t\t\tcounter := counter + duration;
\t\t\texit;
\t\tend;

"""
    if anchor not in text:
        raise SystemExit(f"{path}: SoundHasTimeElapsed anchor not found")
    text = text.replace(anchor, anchor + injected, 1)

    # The reference lists '3' as a triplet duration and also inside '0'..'9'
    # (the drum-note range). FPC rejects the duplicate label; keep the port's
    # established precedence, where '3' divides the duration
    # (`src/sound.rs` `SoundPattern::parse` and its `"3c"` test,
    # `SRC/SOUNDS.PAS:269-270`). This is an oracle-only disambiguation.
    digits = "\t\t\t\t'0'..'9': begin"
    if digits not in text:
        raise SystemExit(f"{path}: drum digit case anchor not found")
    text = text.replace(digits, "\t\t\t\t'0'..'2', '4'..'9': begin", 1)
    path.write_text(text, encoding="latin-1")


def patch_txtwind(path: Path) -> None:
    text = path.read_text(encoding="latin-1")

    # The oracle-mode text window must freeze the gameplay cycle the same way
    # the terminal frontend does: `TextWindowSelect` blocks until the window is
    # closed (`SRC/TXTWIND.PAS`), and the port's replay skips ticks while a
    # window is open. Exiting the cycle here keeps the remaining stats from
    # ticking before the trace checkpoint.
    uses_anchor = "uses Crt, Input, Printer;"
    if uses_anchor not in text:
        raise SystemExit(f"{path}: implementation uses anchor not found")
    text = text.replace(uses_anchor, "uses Crt, Input, Printer, GameVars;", 1)

    marker = "implementation"
    hooks = """\nvar
\tOracleMode: boolean;
\tOracleTextWindowActive: boolean;
\tOracleTextWindowScreen: array[0..3999] of byte;
\tOraclePreWindowScreen: array[0..3999] of byte;

"""
    text = text.replace(marker, hooks + marker, 1)

    select_anchor = "\t\t\tTextWindowDraw(state, false, viewingFile);\n\t\t\trepeat\n"
    select_replacement = """\t\t\tTextWindowDraw(state, false, viewingFile);
\t\t\tif OracleMode then begin
\t\t\t\tMove(VideoScreen, OracleTextWindowScreen, SizeOf(VideoScreen));
\t\t\t\tOracleTextWindowActive := true;
\t\t\t\tOracleResumePending := true;
\t\t\t\t{ `TextWindowSelect` calls `InputUpdate` and consumes the key that
\t\t\t\t  closes the window, so the movement delta is clear when
\t\t\t\t  `ElementScrollTouch` returns (`SRC/TXTWIND.PAS:287-290`,
\t\t\t\t  `SRC/ELEMENTS.PAS:1387-1404`, DIV-161). Clear it here because the
\t\t\t\t  oracle exits the window before its input loop runs. }
\t\t\t\tInputDeltaX := 0;
\t\t\t\tInputDeltaY := 0;
\t\t\t\tInputKeyPressed := #0;
\t\t\t\tInputShiftPressed := false;
\t\t\t\tGamePlayExitRequested := true;
\t\t\t\texit;
\t\t\tend;
\t\t\trepeat
"""
    if select_anchor not in text:
        raise SystemExit(f"{path}: TextWindowSelect anchor not found")
    text = text.replace(select_anchor, select_replacement, 1)

    # Capture the board behind the window before the open animation. The close
    # path in `oracle.pas` restores this screen, mirroring
    # `TextWindowDrawClose`'s `ScreenCopy` (`SRC/TXTWIND.PAS:113-114`,
    # `129-145`), without re-running draw procs that mutate tile colors.
    draw_open_anchor = (
        "procedure TextWindowDrawOpen(var state: TTextWindowState);\n"
        "\tvar\n"
        "\t\tix, iy: integer;\n"
        "\tbegin\n"
    )
    draw_open_replacement = (
        draw_open_anchor
        + "\t\tif OracleMode then Move(VideoScreen, OraclePreWindowScreen, SizeOf(VideoScreen));\n"
    )
    if draw_open_anchor not in text:
        raise SystemExit(f"{path}: TextWindowDrawOpen anchor not found")
    text = text.replace(draw_open_anchor, draw_open_replacement, 1)

    close_anchor = (
        "procedure TextWindowDrawClose(var state: TTextWindowState);\n"
        "\tvar\n"
        "\t\tix, iy: integer;\n"
        "\t\tunk1, unk2: integer;\n"
        "\tbegin\n"
    )
    close_replacement = close_anchor + "\t\tif OracleMode then exit;\n"
    if close_anchor not in text:
        raise SystemExit(f"{path}: TextWindowDrawClose anchor not found")
    # Oracle mode skips the close animation; `oracle.pas` restores the captured
    # pre-window screen and resumes the interrupted cycle when the injected Esc
    # closes the window.
    text = text.replace(close_anchor, close_replacement, 1)

    # Win32 `Ptr(Seg(...), Ofs(...))` returns a near pointer, which FPC will not
    # assign to `^string`. Point at the ShortString data directly instead.
    line_decl = "line: ^string;"
    if line_decl not in text:
        raise SystemExit(f"{path}: line pointer declaration anchor not found")
    text = text.replace(line_decl, "line: PChar;", 1)
    line_ptr = "line := Ptr(Seg(Lines[LineCount]^), Ofs(Lines[LineCount]^) + 1);"
    if line_ptr not in text:
        raise SystemExit(f"{path}: line pointer anchor not found")
    text = text.replace(line_ptr, "line := @Lines[LineCount]^[1];", 1)
    path.write_text(text, encoding="latin-1")


def patch_oop(path: Path) -> None:
    text = path.read_text(encoding="latin-1")

    # Win32 `Ptr(Seg(...), Ofs(...))` produces a far pointer that cannot be
    # dereferenced here. `Data` already holds the raw program bytes.
    anchor = "Move(Ptr(Seg(Data^), Ofs(Data^) + position)^, OopChar, 1);"
    if anchor not in text:
        raise SystemExit(f"{path}: OopReadChar anchor not found")
    text = text.replace(
        anchor,
        "Move(Pointer(PtrUInt(Data) + PtrUInt(position))^, OopChar, 1);",
        1,
    )

    # Turbo Pascal evaluates `OopChar + OopReadLineToEnd(...)` left to right,
    # so the first character is captured before the call overwrites OopChar.
    # FPC evaluates right to left; capture OopChar explicitly.
    line_anchor = "textLine := OopChar + OopReadLineToEnd(statId, position);"
    if line_anchor not in text:
        raise SystemExit(f"{path}: text line anchor not found")
    text = text.replace(
        line_anchor,
        "textLine := OopChar;\n\t\t\t\t\ttextLine := textLine + OopReadLineToEnd(statId, position);",
        1,
    )
    path.write_text(text, encoding="latin-1")


def patch_game(path: Path) -> None:
    text = path.read_text(encoding="latin-1")

    tick_anchor = "\t\tCurrentTick := Random(100);\n"
    tick_replacement = """\t\tif OracleMode then begin
\t\t\tif OracleFirstCall then CurrentTick := OracleStartTick;
\t\t\tOracleFirstCall := false;
\t\tend else
\t\t\tCurrentTick := Random(100);
"""
    count = text.count(tick_anchor)
    if count == 0:
        raise SystemExit(f"{path}: CurrentTick anchor not found")
    text = text.replace(tick_anchor, tick_replacement, 1)

    cycle_anchor = """\t\t\t\t\tCurrentStatTicked := 0;

\t\t\t\t\tInputUpdate;
\t\t\t\tend;
"""
    cycle_replacement = """\t\t\t\t\tCurrentStatTicked := 0;

\t\t\t\t\tInputUpdate;
\t\t\t\t\tif OracleStepMode then GamePlayExitRequested := true;
\t\t\t\tend;
"""
    if cycle_anchor not in text:
        raise SystemExit(f"{path}: cycle anchor not found")
    text = text.replace(cycle_anchor, cycle_replacement, 1)

    # One `GamePlayLoop` call should run one full stat cycle after the initial
    # prime call, not reset the cursor to "all stats ticked" every time.
    stat_anchor = "\t\tCurrentStatTicked := Board.StatCount + 1;\n"
    stat_replacement = """\t\tif OracleMode and TxtWind.OracleTextWindowActive then begin
\t\t\tif OracleResumePending then begin
\t\t\t\tOracleResumeStat := CurrentStatTicked;
\t\t\t\tOracleResumePending := false;
\t\t\tend;
\t\t\tCurrentStatTicked := Board.StatCount + 1;
\t\t\tGamePlayExitRequested := true;
\t\tend else if OracleMode and OracleResumeCycle then begin
\t\t\t{ The window closed on this tick; `TextWindowSelect` returns to the
\t\t\t  tick proc and the reference finishes the interrupted stat loop
\t\t\t  before advancing `CurrentTick` (`SRC/TXTWIND.PAS:362-366`,
\t\t\t  `SRC/GAME.PAS:1570-1591`). }
\t\t\tCurrentStatTicked := OracleResumeStat;
\t\t\tOracleResumeCycle := false;
\t\tend else if OracleMode and OraclePrimed then
\t\t\tCurrentStatTicked := 0
\t\telse
\t\t\tCurrentStatTicked := Board.StatCount + 1;
\t\tif OracleMode then OraclePrimed := true;
"""
    if stat_anchor not in text:
        raise SystemExit(f"{path}: CurrentStatTicked anchor not found")
    text = text.replace(stat_anchor, stat_replacement, 1)

    paused_anchor = "\t\t\tend else begin { not GamePaused }\n"
    paused_replacement = (
        "\t\t\tif OracleStepMode and GamePaused then GamePlayExitRequested := true;\n"
        + paused_anchor
    )
    if paused_anchor not in text:
        raise SystemExit(f"{path}: paused branch anchor not found")
    text = text.replace(paused_anchor, paused_replacement, 1)

    # `GamePlayLoop` resets the player tile to `ElementDefs[E_PLAYER].Color`
    # after the loop exits (`SRC/GAME.PAS:1604-1605`). The oracle exits the loop
    # after every cycle (step mode), but the port's `Engine::tick` models one
    # cycle and keeps the in-loop tile color (for example the `$7F` damage
    # flash, `SRC/GAME.PAS:1175`). Skip the post-loop reset in oracle mode so the
    # state dump reflects the cycle-end tile, not the loop-exit tile. This is a
    # harness alignment, not a port change (`docs/spec/phase-b.md`).
    reset_anchor = (
        "\t\tBoard.Tiles[Board.Stats[0].X][Board.Stats[0].Y].Element := E_PLAYER;\n"
        "\t\tBoard.Tiles[Board.Stats[0].X][Board.Stats[0].Y].Color := ElementDefs[E_PLAYER].Color;\n"
        "\n"
        "\t\tSoundBlockQueueing := false;\n"
    )
    reset_replacement = (
        "\t\tif not OracleMode then begin\n"
        "\t\t\tBoard.Tiles[Board.Stats[0].X][Board.Stats[0].Y].Element := E_PLAYER;\n"
        "\t\t\tBoard.Tiles[Board.Stats[0].X][Board.Stats[0].Y].Color := ElementDefs[E_PLAYER].Color;\n"
        "\t\tend;\n"
        "\n"
        "\t\tSoundBlockQueueing := false;\n"
    )
    if reset_anchor not in text:
        raise SystemExit(f"{path}: post-loop player reset anchor not found")
    text = text.replace(reset_anchor, reset_replacement, 1)

    # `GamePlayLoop` reapplies `TickTimeDuration := TickSpeed * 2` on every
    # call (`SRC/GAME.PAS:1511`). The port applies the speed once in
    # `Engine::set_tick_speed` and keeps a zero duration after a game over
    # (`src/engine/mod.rs:4262`). The oracle sets the startup value explicitly,
    # so skip the per-cycle reset in oracle mode.
    speed_anchor = "\t\tTickTimeDuration := TickSpeed * 2;\n"
    speed_replacement = "\t\tif not OracleMode then TickTimeDuration := TickSpeed * 2;\n"
    if speed_anchor not in text:
        raise SystemExit(f"{path}: TickTimeDuration anchor not found")
    text = text.replace(speed_anchor, speed_replacement, 1)

    # Win32 has no DOS near pointers or MemAvail; the oracle only needs the
    # board pointer arithmetic and the debug readout to compile.
    advance_anchor = "address := Ptr(Seg(address^), Ofs(address^) + count);"
    if advance_anchor not in text:
        raise SystemExit(f"{path}: AdvancePointer anchor not found")
    text = text.replace(
        advance_anchor,
        "address := Pointer(PtrUInt(address) + PtrUInt(count));",
        1,
    )

    mem_anchor = "Str(MemAvail, numStr);"
    if mem_anchor not in text:
        raise SystemExit(f"{path}: MemAvail anchor not found")
    text = text.replace(mem_anchor, "Str(0, numStr);", 1)

    strptr_anchor = "strPtr := Ptr(Seg(s), Ofs(s) + 1);"
    if strptr_anchor not in text:
        raise SystemExit(f"{path}: strPtr anchor not found")
    text = text.replace(strptr_anchor, "strPtr := @s[1];", 1)
    path.write_text(text, encoding="latin-1")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="reference/reconstruction-of-zzt/SRC")
    parser.add_argument("destination", type=Path, help="generated build src directory")
    args = parser.parse_args()

    source = args.source.resolve()
    destination = args.destination.resolve()
    if not source.is_dir():
        raise SystemExit(f"source directory not found: {source}")
    destination.mkdir(parents=True, exist_ok=True)

    for path in source.glob("*.PAS"):
        shutil.copy2(path, destination / path.name)

    patch_gamevars(destination / "GAMEVARS.PAS")
    patch_input(destination / "INPUT.PAS")
    patch_video(destination / "VIDEO.PAS")
    patch_sounds(destination / "SOUNDS.PAS")
    patch_txtwind(destination / "TXTWIND.PAS")
    patch_oop(destination / "OOP.PAS")
    patch_game(destination / "GAME.PAS")

    oracle = Path(__file__).with_name("oracle.pas")
    shutil.copy2(oracle, destination / "ORACLE.PAS")

    print(f"instrumented sources written to {destination}")


if __name__ == "__main__":
    main()
