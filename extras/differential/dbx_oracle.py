#!/usr/bin/env python3
"""Deterministic ZZT.EXE 3.2 oracle driver built on lokkju's remote-debug
DOSBox-X fork and the `dbxdebug` Python package.

Why this exists
---------------
`extras/differential/dos_oracle.py` drives stock DOSBox-X through the MCP
control channel. On the 2026.10.01 Windows build that channel crashes on
`BREAK`, so it can only capture `B800:0000` while the guest runs: it cannot
pin the RNG, stop at a code address, or read `Board`/`World` memory. This
driver adds those:

  * break at a `segment:offset` (translated to a linear address) and step one
    game cycle at a time;
  * pin `RandSeed` / `CurrentTick` so RNG-heavy worlds become reproducible;
  * read arbitrary `DS` memory (`Board`, `World`, stats) in one `read_bulk`;
  * run headless (SDL dummy video/audio), so a corpus is unattended.

It is optional and local-only. The committed test suite does not need it.

Prerequisites (all local, never committed)
------------------------------------------
1. `lokkju/dosbox-x-remotedebug` (branch `remotedebug`), built with the
   `gdbserver`/`qmpserver` remote-debug subsystem. Point `DBXDEBUG_DOSBOX` at
   the binary.
2. `dbxdebug` from git (PyPI 0.2.1 lacks `DosboxSession`):
       python3 -m venv .venv && .venv/bin/pip install \
           "git+https://github.com/lokkju/dbxdebug.git"
3. Freeware ZZT 3.2 (`ZZT.EXE`, `ZZT.DAT`). `extras/dos-save-check/setup.sh`
   downloads the exact 3.2 build; this driver defaults to that directory.

Usage
-----
    python3 extras/differential/dbx_oracle.py doctor
    python3 extras/differential/dbx_oracle.py calibrate WORK.ZZT --out dumps/dbx/cal
    python3 extras/differential/dbx_oracle.py run WORK.ZZT --script probe.script \
        --addresses extras/differential/dbxconfig/addresses.json --out dumps/dbx/probe
    python3 extras/differential/dbx_oracle.py compare dumps/dbx/probe/a.bin port.bin
    python3 extras/differential/dbx_oracle.py selftest

`calibrate` is the one step that cannot be guessed: `ZZT.EXE` ships no symbol
map, so the per-cycle breakpoint address and the `DS` offsets of `RandSeed`,
`CurrentTick`, `Board`, and `World` must be measured once against the real
binary. `calibrate` dumps the registers, the 64 KB data segment, and the text
screen at a stable point so those offsets can be identified; fill them into
`dbxconfig/addresses.json` (see `addresses.example.json`).

Probe script (`run --script`)
-----------------------------
    # one command per line, `#` comments allowed
    key right          # press a key while the guest is stopped
    wait 4             # continue through 4 cycle breakpoints
    capture before     # write <out>/before.bin and .txt
    pin 12345 200      # write RandSeed / CurrentTick through DS offsets
    wait 1
    capture after
"""

from __future__ import annotations

import argparse
import json
import struct
import sys
import time
from dataclasses import dataclass, field
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
DEFAULT_ZZT_DIR = REPO_ROOT / "extras" / "dos-save-check" / "work" / "zzt"
DEFAULT_DUMPS = REPO_ROOT / "extras" / "differential" / "dumps" / "dbx"
DEFAULT_ADDRESSES = REPO_ROOT / "extras" / "differential" / "dbxconfig" / "addresses.json"

SCREEN_LINEAR = 0xB8000
SCREEN_BYTES = 80 * 25 * 2  # 4000

# BIOS Data Area keyboard state (`0040:0017` shift flags, `0040:001A` head,
# `0040:001C` tail, `0040:001E..003D` 16 two-byte (ascii, scancode) entries).
BDA_LINEAR = 0x0400
BDA_KBD_SHIFT = BDA_LINEAR + 0x17
BDA_KBD_HEAD = BDA_LINEAR + 0x1A
BDA_KBD_TAIL = BDA_LINEAR + 0x1C

# Friendly key names -> QEMU qcodes. `dbxdebug`'s `key_press` takes a qcode.
_KEY_QCODES = {
    "right": "right",
    "left": "left",
    "up": "up",
    "down": "down",
    "enter": "ret",
    "return": "ret",
    "escape": "esc",
    "esc": "esc",
    "space": "spc",
    "tab": "tab",
    "backspace": "backspace",
}

# Friendly key names -> BIOS (ascii, scancode) pairs for injection into
# `0040:001E` while the guest CPU is halted at a GDB breakpoint.
_KEY_BIOS = {
    "right": (0x00, 0x4D),
    "left": (0x00, 0x4B),
    "up": (0x00, 0x48),
    "down": (0x00, 0x50),
    "enter": (0x0D, 0x1C),
    "return": (0x0D, 0x1C),
    "escape": (0x1B, 0x01),
    "esc": (0x1B, 0x01),
    "space": (0x20, 0x39),
    "tab": (0x09, 0x0F),
    "backspace": (0x08, 0x0E),
    "f1": (0x00, 0x3B),
    "f2": (0x00, 0x3C),
    "f3": (0x00, 0x3D),
    "f4": (0x00, 0x3E),
}

_CHAR_SCANCODES = {
    "a": 0x1E, "b": 0x30, "c": 0x2E, "d": 0x20, "e": 0x12, "f": 0x21,
    "g": 0x22, "h": 0x23, "i": 0x17, "j": 0x24, "k": 0x25, "l": 0x26,
    "m": 0x32, "n": 0x31, "o": 0x18, "p": 0x19, "q": 0x10, "r": 0x13,
    "s": 0x1F, "t": 0x14, "u": 0x16, "v": 0x2F, "w": 0x11, "x": 0x2D,
    "y": 0x15, "z": 0x2C,
    "1": 0x02, "2": 0x03, "3": 0x04, "4": 0x05, "5": 0x06,
    "6": 0x07, "7": 0x08, "8": 0x09, "9": 0x0A, "0": 0x0B,
    "?": 0x35, "!": 0x02, " ": 0x39, "+": 0x0D, "-": 0x0C,
}


# ---------------------------------------------------------------------------
# Pure helpers (no dbxdebug, no emulator). Covered by `selftest`.
# ---------------------------------------------------------------------------


def key_qcode(name: str) -> str:
    """Map a script key name to a QEMU qcode."""
    lowered = name.strip().lower()
    if lowered in _KEY_QCODES:
        return _KEY_QCODES[lowered]
    if len(name.strip()) == 1:
        return name.strip().lower()
    raise ValueError(f"unknown key name: {name!r}")


def key_bios(name: str) -> tuple[int, int]:
    """Map a script key name to a BIOS `(ascii, scancode)` pair."""
    raw = name.strip()
    lowered = raw.lower()
    if lowered.startswith("shift+"):
        lowered = lowered[6:]
        raw = raw[6:]
    if lowered in _KEY_BIOS:
        return _KEY_BIOS[lowered]
    if len(raw) == 1 and ord(raw) < 0x80:
        return (ord(raw), _CHAR_SCANCODES.get(lowered, 0x00))
    raise ValueError(f"unknown BIOS key name: {name!r}")


def key_is_shifted(name: str) -> bool:
    return name.strip().lower().startswith("shift+")


def bios_next_tail(tail: int) -> int:
    """Advance the BIOS keyboard ring tail (`0x1E..=0x3C`, step 2)."""
    if not (0x1E <= tail <= 0x3C) or (tail & 1):
        raise ValueError(f"unexpected BIOS keyboard tail {tail:#06x}")
    return 0x1E + ((tail - 0x1E + 2) % 32)


def normalize_screen(data: bytes) -> bytes:
    """Apply the `tests/harness/dos.rs` normalization to a 4000-byte dump.

    CP437 NUL (0x00) and no-break space (0xFF) become a space, and the DOS
    blink/high-intensity bit (0x80) is masked off the attribute byte.
    """
    if len(data) != SCREEN_BYTES:
        raise ValueError(f"expected {SCREEN_BYTES} bytes, got {len(data)}")
    out = bytearray(data)
    for i in range(0, len(out), 2):
        if out[i] in (0x00, 0xFF):
            out[i] = 0x20
        out[i + 1] &= 0x7F
    return bytes(out)


@dataclass
class ScreenDiff:
    mismatches: list[tuple[int, int, int, int, int, int]] = field(default_factory=list)
    compared: int = 0

    @property
    def ok(self) -> bool:
        return not self.mismatches


def compare_screens(dos: bytes, port: bytes, skip: set[tuple[int, int]] | None = None) -> ScreenDiff:
    """Diff two 80x25 dumps with the DOS-harness normalization."""
    skip = skip or set()
    a = normalize_screen(dos)
    b = normalize_screen(port)
    result = ScreenDiff()
    for y in range(25):
        for x in range(80):
            offset = (y * 80 + x) * 2
            if (x, y) in skip:
                continue
            result.compared += 1
            if a[offset : offset + 2] != b[offset : offset + 2]:
                result.mismatches.append(
                    (x, y, b[offset], b[offset + 1], a[offset], a[offset + 1])
                )
    return result


def parse_script(text: str) -> list[tuple[str, list[str]]]:
    """Parse a probe script (see the module docstring for the grammar)."""
    steps: list[tuple[str, list[str]]] = []
    for raw in text.splitlines():
        line = raw.split("#", 1)[0].strip()
        if not line:
            continue
        parts = line.split()
        command, args = parts[0].lower(), parts[1:]
        if command == "wait":
            if len(args) != 1 or not args[0].isdigit():
                raise ValueError(f"bad wait: {line!r}")
        elif command == "wait_pause":
            if args:
                raise ValueError(f"bad wait_pause: {line!r}")
        elif command == "wait_window":
            if args:
                raise ValueError(f"bad wait_window: {line!r}")
        elif command == "key":
            if len(args) != 1:
                raise ValueError(f"bad key: {line!r}")
            key_bios(args[0])  # validate early
        elif command == "capture":
            if len(args) != 1:
                raise ValueError(f"bad capture: {line!r}")
        elif command == "pin":
            if len(args) != 2:
                raise ValueError(f"bad pin: {line!r}")
            int(args[0], 0)
            int(args[1], 0)
        else:
            raise ValueError(f"unknown script command: {command!r}")
        steps.append((command, args))
    return steps


def format_screen_diff(diff: ScreenDiff, limit: int = 40) -> str:
    lines = [f"{len(diff.mismatches)} mismatched cell(s) of {diff.compared} compared"]
    for x, y, pc, pa, dc, da in diff.mismatches[:limit]:
        lines.append(f"  ({x:2},{y:2}) port=({pc:02X},{pa:02X}) dos=({dc:02X},{da:02X})")
    if len(diff.mismatches) > limit:
        lines.append(f"  ... {len(diff.mismatches) - limit} more")
    return "\n".join(lines)


# ---------------------------------------------------------------------------
# dbxdebug adapter (imported lazily so `doctor`/`selftest`/`compare` work
# without it installed).
# ---------------------------------------------------------------------------


def _dbx():
    try:
        from dbxdebug import DosboxSession
        from dbxdebug.paths import find_dosbox_x
        from dbxdebug.addressing import linear
    except Exception as exc:  # pragma: no cover - depends on install
        raise SystemExit(
            "dbxdebug is not installed. Install it from git:\n"
            "  python3 -m venv .venv && .venv/bin/pip install "
            '"git+https://github.com/lokkju/dbxdebug.git"\n'
            f"(import error: {exc})"
        )
    return {
        "DosboxSession": DosboxSession,
        "find_dosbox_x": find_dosbox_x,
        "linear": linear,
    }


def _find_dosbox() -> str | None:
    try:
        from dbxdebug.paths import find_dosbox_x
    except Exception:
        return None
    path = find_dosbox_x()
    return str(path) if path else None


def _screen_bytes(session) -> bytes:
    data = session.read_bulk(SCREEN_LINEAR, SCREEN_BYTES)
    if len(data) != SCREEN_BYTES:
        raise RuntimeError(f"short screen read: {len(data)} bytes")
    return data


def _screen_text(data: bytes) -> str:
    return "\n".join(
        "".join(chr(data[(y * 80 + x) * 2]) for x in range(80)).rstrip()
        for y in range(25)
    )


def _write_capture(out_dir: Path, name: str, data: bytes) -> None:
    out_dir.mkdir(parents=True, exist_ok=True)
    (out_dir / f"{name}.bin").write_bytes(data)
    (out_dir / f"{name}.txt").write_text(_screen_text(data) + "\n", encoding="utf-8")


def _world_stem(world: Path) -> str:
    # ZZT wants an 8.3 upper-case name for `ZZT <STEM>`.
    return world.stem.upper()[:8]


def _startup_keys(session) -> None:
    """Reference startup: K/C config, close About, P for paused play."""
    qmp = session.qmp
    qmp.key_press(key_qcode("k"))
    qmp.key_press(key_qcode("c"))
    time.sleep(2.0)
    qmp.key_press(key_qcode("esc"))
    qmp.key_press(key_qcode("p"))
    time.sleep(1.0)


def _launch_zzt(session, stem: str) -> dict:
    """Break on ZZT.EXE's entry point, run it, and return the entry registers.

    The exec break gives the program's code segment before Turbo Pascal's
    startup has run (DS is still the PSP at that point, so it is read later).
    Requires the session to be started with `autoexec=["c:"]` so the command
    is not already running when the break is armed.
    """
    qmp = session.qmp
    gdb = session.gdb
    qmp.debug_break_on_exec(True)
    qmp.type_text(f"ZZT {stem}")
    qmp.key_press(key_qcode("enter"))
    if gdb.wait_for_stop(timeout=30.0) is None:
        raise RuntimeError("break-on-exec did not fire for ZZT.EXE")
    entry = gdb.read_registers()
    qmp.debug_break_on_exec(False)
    gdb.resume()
    # Game Configuration prompt is up; `_startup_keys` answers it.
    time.sleep(2.0)
    return entry


def _halt_regs(session) -> dict:
    session.gdb.halt()
    return session.gdb.read_registers()


# ---------------------------------------------------------------------------
# Commands
# ---------------------------------------------------------------------------


def cmd_fetch(args) -> int:
    """Download and verify the freeware ZZT 3.2 package into `--zzt-dir`."""
    import hashlib
    import io
    import urllib.request
    import zipfile

    url = "https://museumofzzt.com/zgames/z/zzt.zip"
    expected = "6a7f8d7f60f33f43ca4b008c02ae436cb4025da259b5c73947580f6ddf06fadb"
    zzt_dir = Path(args.zzt_dir)
    zzt_dir.mkdir(parents=True, exist_ok=True)
    exe = zzt_dir / "ZZT.EXE"

    def sha256(path: Path) -> str:
        return hashlib.sha256(path.read_bytes()).hexdigest()

    if exe.is_file() and sha256(exe) == expected:
        print(f"ZZT 3.2 already present in {zzt_dir}")
        return 0

    print(f"downloading {url}")
    data = urllib.request.urlopen(url, timeout=60).read()
    # Extract only known files by base name (no archive path traversal).
    wanted = (".EXE", ".DAT", ".ZZT", ".HI", ".CFG", ".HLP", ".MSG")
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        for member in archive.namelist():
            name = Path(member).name
            if not name or not name.upper().endswith(wanted):
                continue
            (zzt_dir / name).write_bytes(archive.read(member))
    if not exe.is_file():
        raise SystemExit(f"archive did not contain ZZT.EXE (looked in {zzt_dir})")
    actual = sha256(exe)
    if actual != expected:
        raise SystemExit(
            f"ZZT.EXE sha256 {actual} does not match the expected 3.2 build {expected}"
        )
    print(f"ZZT 3.2 ready in {zzt_dir}")
    return 0


def cmd_doctor(args) -> int:
    print("== dbxdebug oracle: doctor ==")
    ok = True

    try:
        import dbxdebug

        print(f"[ok]   dbxdebug: {getattr(dbxdebug, '__version__', '?')}")
    except Exception as exc:
        print(f"[FAIL] dbxdebug import: {exc}")
        print("       pip install 'git+https://github.com/lokkju/dbxdebug.git'")
        ok = False

    dosbox = _find_dosbox()
    if dosbox:
        print(f"[ok]   dosbox-x: {dosbox}")
    else:
        print("[FAIL] dosbox-x not found (set DBXDEBUG_DOSBOX to the fork binary)")
        print(
            "       fork: https://github.com/lokkju/dosbox-x-remotedebug "
            "(branch remotedebug)"
        )
        ok = False

    zzt_dir = Path(args.zzt_dir)
    exe = zzt_dir / "ZZT.EXE"
    dat = zzt_dir / "ZZT.DAT"
    if exe.is_file():
        print(f"[ok]   ZZT.EXE: {exe}")
    else:
        print(f"[FAIL] ZZT.EXE missing in {zzt_dir} (run extras/dos-save-check/setup.sh)")
        ok = False
    if dat.is_file():
        print(f"[ok]   ZZT.DAT: {dat}")
    else:
        print(f"[warn] ZZT.DAT missing in {zzt_dir}")

    if Path(args.addresses).is_file():
        print(f"[ok]   addresses: {args.addresses}")
    else:
        print(f"[info] addresses not calibrated yet: {args.addresses}")
        print("       run `calibrate` and fill in addresses.example.json")

    print("\nready" if ok else "\nnot ready (see FAIL lines)")
    return 0 if ok else 1


def _world_header_name(world: Path) -> str | None:
    """Return the upper-cased `World.Info.Name` stem if it is a valid DOS 8.3 stem."""
    try:
        raw = world.read_bytes()
    except OSError:
        return None
    if len(raw) < 50:
        return None
    name_len = min(raw[29], 20)
    if name_len == 0:
        return None
    try:
        name = raw[30 : 30 + name_len].decode("ascii").strip().upper()
    except UnicodeDecodeError:
        return None
    if not name or len(name) > 8:
        return None
    if any(ch in '\\/:*?"<>| ' for ch in name):
        return None
    return name


def _stage_files(zzt_dir: Path, world: Path, stem: str) -> list:
    """Build the isolated `DosboxSession(files=...)` list for a ZZT 3.2 run."""
    files: list = []
    for name in ("ZZT.EXE", "ZZT.DAT", "ZZT.CFG"):
        candidate = zzt_dir / name
        if candidate.is_file():
            files.append(candidate)
    files.append((world, f"{stem}.ZZT"))
    # Menu `P` reloads `WorldLoad(World.Info.Name, '.ZZT', false)` (`GAME.PAS:1637`),
    # so stage an alias when a renamed community `.ZZT` still carries an older
    # `World.Info.Name` in its header.
    header_name = _world_header_name(world)
    if header_name and header_name != stem:
        files.append((world, f"{header_name}.ZZT"))
    return files


def _silence_dbx_logs(verbose: bool) -> None:
    if verbose:
        return
    try:
        from loguru import logger

        logger.disable("dbxdebug")
    except Exception:
        pass


def _decode_pstr(buf: bytes, offset: int, max_len: int) -> bytes:
    length = min(buf[offset], max_len)
    return buf[offset + 1 : offset + 1 + length]


def _read_state_dump(session, ds: int, addresses: dict, pinned: bool) -> dict | None:
    """Decode `TBoard`, `TWorldInfo`, `RandSeed`, `CurrentTick`, `GamePaused`."""
    if addresses.get("board") is None or addresses.get("world") is None:
        return None

    ds_base = ds * 16
    seed_off = int(addresses["rand_seed"], 0)
    tick_off = int(addresses["current_tick"], 0)
    board_off = int(addresses["board"], 0)
    world_off = int(addresses["world"], 0)

    rand_seed = int.from_bytes(session.read_bulk(ds_base + seed_off, 4), "little")
    tick_block = session.read_bulk(ds_base + tick_off, 6)
    current_tick = struct.unpack_from("<h", tick_block, 0)[0]
    game_paused = bool(tick_block[4])

    # TWorldInfo: 275 bytes (GAMEVARS.PAS:108-125)
    wbuf = session.read_bulk(ds_base + world_off, 275)
    ammo, gems = struct.unpack_from("<hh", wbuf, 0)
    keys = [bool(b) for b in wbuf[4:11]]
    health, current_board, torches, torch_ticks, energizer_ticks, _unk1, score = (
        struct.unpack_from("<hhhhhhh", wbuf, 11)
    )
    world_name = _decode_pstr(wbuf, 25, 20)
    flags_hex = [_decode_pstr(wbuf, 46 + i * 21, 20).hex() for i in range(10)]
    board_time_sec, board_time_hsec = struct.unpack_from("<hh", wbuf, 256)
    is_save = bool(wbuf[260])

    # TBoard: Name(51) + Tiles(62*27*2=3348) + StatCount(2) + Stats(152*33=5016) + Info(86) = 8503
    bbuf = session.read_bulk(ds_base + board_off, 8503)
    board_name = _decode_pstr(bbuf, 0, 50)
    tiles_off = 51
    tiles: list[list[list[int]]] = []
    for y in range(1, 26):
        row: list[list[int]] = []
        for x in range(1, 61):
            # Pascal: Tiles: array[0..61] of array[0..26] of TTile
            cell_off = tiles_off + (x * 27 + y) * 2
            row.append([bbuf[cell_off], bbuf[cell_off + 1]])
        tiles.append(row)

    stat_count_off = tiles_off + 62 * 27 * 2  # 3399
    stat_count = struct.unpack_from("<h", bbuf, stat_count_off)[0]
    stats_off = stat_count_off + 2

    # Diagnostic: Board.Stats[-1] aliases Tiles[61][11..26] + StatCount.
    m1_off = stats_off - 33
    m1_vals = struct.unpack_from("<BBhhhBBBhhBB", bbuf, m1_off)
    stats_minus_one = {
        "x": m1_vals[0],
        "y": m1_vals[1],
        "step_x": m1_vals[2],
        "step_y": m1_vals[3],
        "cycle": m1_vals[4],
        "p1": m1_vals[5],
        "p2": m1_vals[6],
        "p3": m1_vals[7],
        "follower": m1_vals[8],
        "leader": m1_vals[9],
        "under": [m1_vals[10], m1_vals[11]],
    }

    stats: list[dict] = []
    clamped_count = max(-1, min(stat_count, 151))
    for idx in range(clamped_count + 1):
        so = stats_off + idx * 33
        (
            sx,
            sy,
            step_x,
            step_y,
            cycle,
            p1,
            p2,
            p3,
            follower,
            leader,
            under_el,
            under_col,
            data_off,
            data_seg,
            data_pos,
            data_len,
        ) = struct.unpack_from("<BBhhhBBBhhBBHHhh", bbuf, so)
        data_bytes = b""
        if data_len > 0 and (data_seg != 0 or data_off != 0):
            data_linear = data_seg * 16 + data_off
            if data_linear + data_len <= 0xA0000:
                data_bytes = session.read_bulk(data_linear, data_len)
        stats.append(
            {
                "x": sx,
                "y": sy,
                "step_x": step_x,
                "step_y": step_y,
                "cycle": cycle,
                "p1": p1,
                "p2": p2,
                "p3": p3,
                "follower": follower,
                "leader": leader,
                "under": [under_el, under_col],
                "data_pos": data_pos,
                "data_hex": data_bytes.hex(),
            }
        )

    info_off = stats_off + 152 * 33  # 8417
    max_shots = bbuf[info_off]
    is_dark = bool(bbuf[info_off + 1])
    neighbor_boards = list(bbuf[info_off + 2 : info_off + 6])
    reenter_when_zapped = bool(bbuf[info_off + 6])
    message = _decode_pstr(bbuf, info_off + 7, 58)
    start_player_x = bbuf[info_off + 66]
    start_player_y = bbuf[info_off + 67]
    time_limit_sec = struct.unpack_from("<h", bbuf, info_off + 68)[0]

    return {
        "pinned": pinned,
        "rand_seed": rand_seed,
        "current_tick": current_tick,
        "game_paused": game_paused,
        "stats_minus_one": stats_minus_one,
        "world": {
            "ammo": ammo,
            "gems": gems,
            "keys": keys,
            "health": health,
            "current_board": current_board,
            "torches": torches,
            "torch_ticks": torch_ticks,
            "energizer_ticks": energizer_ticks,
            "score": score,
            "name_hex": world_name.hex(),
            "flags_hex": flags_hex,
            "board_time_sec": board_time_sec,
            "board_time_hsec": board_time_hsec,
            "is_save": is_save,
        },
        "board": {
            "name_hex": board_name.hex(),
            "max_shots": max_shots,
            "is_dark": is_dark,
            "neighbor_boards": neighbor_boards,
            "reenter_when_zapped": reenter_when_zapped,
            "message_hex": message.hex(),
            "start_player_x": start_player_x,
            "start_player_y": start_player_y,
            "time_limit_sec": time_limit_sec,
            "tiles": tiles,
            "stats": stats,
        },
    }


def compare_states(dos: dict, port: dict) -> list[str]:
    """Compare a DOS `.state.json` against a port `.state.json`."""
    diffs: list[str] = []
    pinned = bool(dos.get("pinned", True))
    if pinned:
        for k in ("rand_seed", "current_tick"):
            if dos.get(k) != port.get(k):
                diffs.append(f"{k}: port={port.get(k)} dos={dos.get(k)}")
    if dos.get("game_paused") != port.get("game_paused"):
        diffs.append(f"game_paused: port={port.get('game_paused')} dos={dos.get('game_paused')}")

    dw, pw = dos["world"], port["world"]
    time_limit = dos["board"].get("time_limit_sec", 0)
    for k in (
        "ammo",
        "gems",
        "keys",
        "health",
        "current_board",
        "torches",
        "torch_ticks",
        "energizer_ticks",
        "score",
        "name_hex",
        "flags_hex",
        "is_save",
    ):
        if dw.get(k) != pw.get(k):
            diffs.append(f"world.{k}: port={pw.get(k)!r} dos={dw.get(k)!r}")
    if time_limit == 0:
        for k in ("board_time_sec", "board_time_hsec"):
            if dw.get(k) != pw.get(k):
                diffs.append(f"world.{k}: port={pw.get(k)!r} dos={dw.get(k)!r}")

    db, pb = dos["board"], port["board"]
    for k in (
        "name_hex",
        "max_shots",
        "is_dark",
        "neighbor_boards",
        "reenter_when_zapped",
        "message_hex",
        "start_player_x",
        "start_player_y",
        "time_limit_sec",
    ):
        if db.get(k) != pb.get(k):
            diffs.append(f"board.{k}: port={pb.get(k)!r} dos={db.get(k)!r}")

    tile_diffs = 0
    for y in range(25):
        for x in range(60):
            dt = db["tiles"][y][x]
            pt = pb["tiles"][y][x]
            if dt != pt:
                tile_diffs += 1
                if tile_diffs <= 20:
                    diffs.append(f"tile ({x+1},{y+1}): port={pt} dos={dt}")
    if tile_diffs > 20:
        diffs.append(f"... {tile_diffs - 20} more tile differences")

    ds_list, ps_list = db["stats"], pb["stats"]
    if len(ds_list) != len(ps_list):
        diffs.append(f"board.stats.len: port={len(ps_list)} dos={len(ds_list)}")
    for idx, (ds_item, ps_item) in enumerate(zip(ds_list, ps_list)):
        if ds_item != ps_item:
            changed = [
                f"{k}(port={ps_item.get(k)!r},dos={ds_item.get(k)!r})"
                for k in ds_item
                if ds_item.get(k) != ps_item.get(k)
            ]
            diffs.append(f"stat[{idx}]: " + ", ".join(changed))

    return diffs


def cmd_calibrate(args) -> int:
    """Dump registers, the data segment, and the screen at a stable point.

    The output is the raw material for filling `addresses.json`: find the
    board/world name strings and the `RandSeed` LCG state in `ds.bin`, then
    record their `DS` offsets. The per-cycle breakpoint address comes from
    the user's own disassembly/debugger of `ZZT.EXE`.
    """
    _silence_dbx_logs(args.verbose)
    dbx = _dbx()
    zzt_dir = Path(args.zzt_dir).resolve()
    world = Path(args.world).resolve()
    stem = _world_stem(world)
    out_dir = Path(args.out)
    out_dir.mkdir(parents=True, exist_ok=True)

    session = dbx["DosboxSession"](
        executable=args.dosbox or _find_dosbox(),
        files=_stage_files(zzt_dir, world, stem),
        cycles=args.cycles,
        headless=True,
    )
    try:
        session.start()
        _launch_zzt(session, stem)
        _startup_keys(session)

        regs = _halt_regs(session)
        ds = int(regs.get("ds", 0))
        cs = int(regs.get("cs", 0))
        (out_dir / "registers.json").write_text(json.dumps(regs, indent=2) + "\n")
        (out_dir / "registers.txt").write_text(
            "\n".join(f"{k} = {v:#x}" for k, v in sorted(regs.items())) + "\n"
        )
        if ds:
            (out_dir / "ds.bin").write_bytes(session.read_bulk(ds * 16, 0x10000))
        _write_capture(out_dir, "play-paused", _screen_bytes(session))
        session.gdb.resume()

        print(f"wrote calibration data to {out_dir}")
        print(f"  cs = {cs:#06x}  ds = {ds:#06x}")
        print("  play-paused.bin/.txt, ds.bin, registers.json")
        print("\nnext: locate DS offsets in ds.bin and fill addresses.json")
        return 0
    finally:
        session.stop()


def _load_addresses(path: Path) -> dict:
    data = json.loads(path.read_text())
    # `cycle_break` is optional: when absent the driver discovers the
    # `CurrentTick` increment site from memory (see `_discover_tick_break`).
    required = ["rand_seed", "current_tick"]
    missing = [k for k in required if data.get(k) is None]
    if missing:
        raise SystemExit(
            f"{path} is not calibrated: missing {missing}. Run `calibrate` and fill "
            "the offsets (see dbxconfig/addresses.example.json)."
        )
    return data


def _discover_tick_break(memory: bytes, tick_offset: int) -> int:
    """Find the `CurrentTick` increment/wrap block in conventional memory.

    The reference is:
        mov ax,[CurrentTick]; inc ax; mov [CurrentTick],ax
        cmp word [CurrentTick],420; jle +6; mov word [CurrentTick],1
    encoded as `A1 <off> 40 A3 <off> 81 3E <off> A4 01`. The linear address is
    load-independent of the session because it is found in the live image.
    """
    off = tick_offset.to_bytes(2, "little")
    signature = b"\xA1" + off + b"\x40\xA3" + off + b"\x81\x3E" + off + b"\xA4\x01"
    index = memory.find(signature)
    if index < 0:
        raise RuntimeError(
            "could not find the CurrentTick increment signature in conventional "
            "memory; recalibrate or set cycle_break / cycle_break_linear"
        )
    return index


def _discover_paused_input(memory: bytes, break_linear: int, tick_offset: int) -> int | None:
    """Find `call InputUpdate` right after `VideoWriteText(64, 5, $1F, 'Pausing...')`
    inside the `if GamePaused then` branch (`GAME.PAS:1533-1534`)."""
    paused_off = (tick_offset + 4).to_bytes(2, "little")
    start = max(0, break_linear - 0x500)
    window = memory[start:break_linear]
    pcheck = window.find(b"\x80\x3E" + paused_off + b"\x00")
    if pcheck < 0:
        return None
    sub = window[pcheck:]
    # mov al, 64; push ax; mov al, 5; push ax; mov al, $1F; push ax
    sig = b"\xB0\x40\x50\xB0\x05\x50\xB0\x1F\x50"
    idx = sub.find(sig)
    if idx < 0:
        return start + pcheck
    # Skip sig (9 bytes) + mov di,imm16 (3) + push cs (1) + push di (1) + call far [imm16] (4)
    return start + pcheck + idx + 18


def _discover_window_input(memory: bytes, paused_input: int | None) -> int | None:
    """Find `call InputUpdate` inside `TextWindowSelect` (`TXTWIND.PAS:287`).

    Reuses the exact 5-byte `call far InputUpdate` instruction from `paused_input`
    followed by `les di,[bp-22h]; mov ax,es:[di+3]; mov [bp-2],ax`
    (`newLinePos := LinePos`).
    """
    if paused_input is None:
        return None
    call_input = memory[paused_input : paused_input + 5]
    if len(call_input) != 5 or call_input[0] != 0x9A:
        return None
    sig = call_input + b"\xC4\x7E\xDE\x26\x8B\x45\x03\x89\x46\xFE"
    idx = memory.find(sig)
    return idx if idx >= 0 else None


def _step_to_break(gdb, break_linear: int) -> bytes:
    """Resume execution until `break_linear` is hit, stepping past it if already there."""
    regs = gdb.read_registers()
    pc = int(regs.get("cs", 0)) * 16 + int(regs.get("eip", 0))
    if pc == break_linear:
        gdb.remove_breakpoint(break_linear)
        gdb.step()
        gdb.set_breakpoint(break_linear)
    return gdb.continue_execution()


def _inject_bios_key(gdb, name: str) -> bool:
    """Enqueue one key directly into the BIOS keyboard ring (`0040:001E`).

    Safe while the CPU is halted at a GDB breakpoint, unlike QMP key presses
    which require IRQ1 to execute. Returns True when Shift was asserted.
    """
    ascii_code, scan_code = key_bios(name)
    shifted = key_is_shifted(name)
    ptrs = gdb.read_memory(BDA_KBD_HEAD, 4)
    head = int.from_bytes(ptrs[0:2], "little")
    tail = int.from_bytes(ptrs[2:4], "little")
    next_tail = bios_next_tail(tail)
    if next_tail == head:
        raise RuntimeError("BIOS keyboard buffer is full while halted")
    gdb.write_memory(BDA_LINEAR + tail, bytes([ascii_code, scan_code]))
    gdb.write_memory(BDA_KBD_TAIL, next_tail.to_bytes(2, "little"))
    if shifted:
        flags = gdb.read_memory(BDA_KBD_SHIFT, 1)[0]
        gdb.write_memory(BDA_KBD_SHIFT, bytes([flags | 0x02]))
    return shifted


def cmd_run(args) -> int:
    _silence_dbx_logs(args.verbose)
    dbx = _dbx()
    zzt_dir = Path(args.zzt_dir).resolve()
    world = Path(args.world).resolve()
    stem = _world_stem(world)
    addresses = _load_addresses(Path(args.addresses))
    steps = parse_script(Path(args.script).read_text())
    out_dir = Path(args.out)

    session = dbx["DosboxSession"](
        executable=args.dosbox or _find_dosbox(),
        files=_stage_files(zzt_dir, world, stem),
        cycles=args.cycles,
        headless=True,
    )
    try:
        session.start()
        gdb = session.gdb

        # Launch ZZT and complete Game Configuration / About / P while running
        # normally so `GameTitleLoop`'s monitor ticks do not trip the per-cycle
        # breakpoint before play starts.
        entry = _launch_zzt(session, stem)
        entry_cs = int(entry.get("cs", 0))
        if not entry_cs:
            raise RuntimeError("could not read CS at the ZZT.EXE entry point")
        _startup_keys(session)

        # Halt once, discover the per-cycle breakpoint (`GAME.PAS:1584`), and
        # snap cleanly to `if GamePaused then` (`GAME.PAS:1519`) so DS is
        # guaranteed to be Turbo Pascal's DSEG (not 0xB800 inside VideoWriteText).
        regs = _halt_regs(session)
        tick_offset = int(addresses["current_tick"], 0)
        memory = session.read_bulk(0, 0xA0000)
        if addresses.get("cycle_break_linear") is not None:
            break_linear = int(addresses["cycle_break_linear"], 0)
        elif addresses.get("cycle_break") is not None:
            break_linear = dbx["linear"](entry_cs, int(addresses["cycle_break"], 0))
        else:
            break_linear = _discover_tick_break(memory, tick_offset)

        paused_input = _discover_paused_input(memory, break_linear, tick_offset)
        window_input = _discover_window_input(memory, paused_input)
        if paused_input is not None:
            gdb.set_breakpoint(paused_input)
            _step_to_break(gdb, paused_input)
            regs = gdb.read_registers()
            gdb.remove_breakpoint(paused_input)

        ds = int(regs.get("ds", 0))
        if not ds:
            raise RuntimeError("could not read DS at the play screen")
        gdb.set_breakpoint(break_linear)

        def write_ds(offset: int, data: bytes) -> None:
            gdb.write_memory(dbx["linear"](ds, offset), data)

        pinned = False
        shift_pending = False
        for command, argv in steps:
            if command == "key":
                if _inject_bios_key(gdb, argv[0]):
                    shift_pending = True
            elif command == "pin":
                seed = int(argv[0], 0) & 0xFFFFFFFF
                tick = int(argv[1], 0) & 0xFFFF
                write_ds(int(addresses["rand_seed"], 0), seed.to_bytes(4, "little"))
                write_ds(int(addresses["current_tick"], 0), tick.to_bytes(2, "little"))
                pinned = True
            elif command == "capture":
                _write_capture(out_dir, argv[0], _screen_bytes(session))
                state = _read_state_dump(session, ds, addresses, pinned)
                if state is not None:
                    (out_dir / f"{argv[0]}.state.json").write_text(
                        json.dumps(state, indent=2) + "\n", encoding="utf-8"
                    )
            elif command == "wait":
                for _ in range(int(argv[0], 0)):
                    _step_to_break(gdb, break_linear)
                    # Refresh DS at the cycle breakpoint (guaranteed DSEG).
                    ds = int(gdb.read_registers().get("ds", ds))
                    if shift_pending:
                        flags = gdb.read_memory(BDA_KBD_SHIFT, 1)[0]
                        gdb.write_memory(BDA_KBD_SHIFT, bytes([flags & ~0x03]))
                        shift_pending = False
            elif command == "wait_pause":
                if paused_input is None:
                    raise RuntimeError("could not locate GamePaused loop for wait_pause")
                # Step past break_linear if stopped there, remove break_linear
                # temporarily so an intervening cycle-end doesn't stop before
                # GamePaused is reached, and stop at `call InputUpdate` inside
                # the paused branch.
                gdb.remove_breakpoint(break_linear)
                gdb.set_breakpoint(paused_input)
                _step_to_break(gdb, paused_input)
                ds = int(gdb.read_registers().get("ds", ds))
                gdb.remove_breakpoint(paused_input)
                gdb.set_breakpoint(break_linear)
                if shift_pending:
                    flags = gdb.read_memory(BDA_KBD_SHIFT, 1)[0]
                    gdb.write_memory(BDA_KBD_SHIFT, bytes([flags & ~0x03]))
                    shift_pending = False
            elif command == "wait_window":
                if window_input is None:
                    raise RuntimeError("could not locate TextWindowSelect for wait_window")
                gdb.remove_breakpoint(break_linear)
                gdb.set_breakpoint(window_input)
                _step_to_break(gdb, window_input)
                ds = int(gdb.read_registers().get("ds", ds))
                gdb.remove_breakpoint(window_input)
                gdb.set_breakpoint(break_linear)
                if shift_pending:
                    flags = gdb.read_memory(BDA_KBD_SHIFT, 1)[0]
                    gdb.write_memory(BDA_KBD_SHIFT, bytes([flags & ~0x03]))
                    shift_pending = False

        if not pinned:
            print("warning: script never pinned RandSeed/CurrentTick", file=sys.stderr)
        print(f"wrote captures to {out_dir}")
        return 0
    finally:
        session.stop()


def cmd_compare(args) -> int:
    dos = Path(args.dos).read_bytes()
    port = Path(args.port).read_bytes()
    diff = compare_screens(dos, port)
    print(format_screen_diff(diff))
    return 0 if diff.ok else 1


def cmd_compare_dir(args) -> int:
    dos_dir = Path(args.dos_dir)
    port_dir = Path(args.port_dir)
    bins = sorted(dos_dir.glob("*.bin"))
    if not bins:
        raise SystemExit(f"no .bin captures found in {dos_dir}")
    failures = 0
    for dos_bin in bins:
        name = dos_bin.stem
        port_bin = port_dir / dos_bin.name
        if not port_bin.is_file():
            print(f"[FAIL] {name}: missing port capture {port_bin}")
            failures += 1
            continue

        dos_state_path = dos_dir / f"{name}.state.json"
        port_state_path = port_dir / f"{name}.state.json"
        dos_state = json.loads(dos_state_path.read_text()) if dos_state_path.is_file() else None
        port_state = json.loads(port_state_path.read_text()) if port_state_path.is_file() else None

        # While GamePaused, DOS blinks the player tile on a wall-clock timer
        # (`GAME.PAS:1520-1531`), so ignore only that single cell when paused.
        skip: set[tuple[int, int]] = set()
        if dos_state and dos_state.get("game_paused"):
            stats = dos_state["board"]["stats"]
            if stats:
                px, py = stats[0]["x"] - 1, stats[0]["y"] - 1
                if 0 <= px < 60 and 0 <= py < 25:
                    skip.add((px, py))

        screen_diff = compare_screens(dos_bin.read_bytes(), port_bin.read_bytes(), skip=skip)
        state_diffs = (
            compare_states(dos_state, port_state)
            if dos_state is not None and port_state is not None
            else []
        )
        if screen_diff.ok and not state_diffs:
            print(f"[ok]   {name}: screen ({screen_diff.compared} cells) + state match")
        else:
            failures += 1
            print(f"[FAIL] {name}:")
            if not screen_diff.ok:
                print("  screen: " + format_screen_diff(screen_diff).replace("\n", "\n  "))
            for item in state_diffs[:40]:
                print(f"  state:  {item}")
            if len(state_diffs) > 40:
                print(f"  state:  ... {len(state_diffs) - 40} more")
    return 0 if failures == 0 else 1


def cmd_selftest(args) -> int:
    # Normalization matches tests/harness/dos.rs.
    raw = bytearray(SCREEN_BYTES)
    raw[0], raw[1] = 0x00, 0x9F
    raw[2], raw[3] = 0xFF, 0x80
    out = normalize_screen(bytes(raw))
    assert out[0] == 0x20 and out[1] == 0x1F
    assert out[2] == 0x20 and out[3] == 0x00

    # Identical screens compare equal; one changed cell is reported.
    assert compare_screens(bytes(raw), bytes(raw)).ok
    other = bytearray(raw)
    other[6], other[7] = ord("X"), 0x0A
    diff = compare_screens(bytes(raw), bytes(other))
    assert len(diff.mismatches) == 1
    assert diff.mismatches[0][:2] == (3, 0)

    # Script parsing accepts the documented commands and rejects junk.
    steps = parse_script("# hi\nwait 3\nkey Right\ncapture a\npin 0x1234 7\n")
    assert [s[0] for s in steps] == ["wait", "key", "capture", "pin"]
    for bad in ["jump 3", "key", "wait x", "pin 1"]:
        try:
            parse_script(bad)
        except ValueError:
            pass
        else:
            raise AssertionError(f"accepted bad script line {bad!r}")

    assert key_qcode("Right") == "right"
    assert key_qcode("Escape") == "esc"
    assert key_qcode("x") == "x"
    assert key_bios("Right") == (0x00, 0x4D)
    assert key_bios("Shift+Right") == (0x00, 0x4D)
    assert key_is_shifted("Shift+Right") and not key_is_shifted("Right")
    assert key_bios("Escape") == (0x1B, 0x01)
    assert key_bios("p") == (ord("p"), 0x19)
    assert bios_next_tail(0x1E) == 0x20
    assert bios_next_tail(0x3C) == 0x1E

    sample_state = {
        "pinned": True,
        "rand_seed": 12345,
        "current_tick": 1,
        "game_paused": False,
        "world": {
            "ammo": 0, "gems": 0, "keys": [False] * 7, "health": 100,
            "current_board": 1, "torches": 0, "torch_ticks": 0,
            "energizer_ticks": 0, "score": 0, "name_hex": "544f574e",
            "flags_hex": [""] * 10, "board_time_sec": 0, "board_time_hsec": 0,
            "is_save": True,
        },
        "board": {
            "name_hex": "41", "max_shots": 1, "is_dark": False,
            "neighbor_boards": [0, 0, 0, 0], "reenter_when_zapped": False,
            "message_hex": "", "start_player_x": 1, "start_player_y": 1,
            "time_limit_sec": 0,
            "tiles": [[[0, 0] for _ in range(60)] for _ in range(25)],
            "stats": [],
        },
    }
    assert compare_states(sample_state, sample_state) == []
    print("selftest: ok")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    # Shared options live on a parent parser so they can follow the subcommand
    # (e.g. `run WORK.ZZT --script ... --addresses ...`).
    common = argparse.ArgumentParser(add_help=False)
    common.add_argument(
        "--zzt-dir", default=str(DEFAULT_ZZT_DIR), help="directory with ZZT.EXE/ZZT.DAT"
    )
    common.add_argument(
        "--dosbox", default=None, help="DOSBox-X fork binary (else DBXDEBUG_DOSBOX/PATH)"
    )
    common.add_argument("--cycles", default="fixed 3000", help="DOSBox-X cycles setting")
    common.add_argument(
        "--addresses", default=str(DEFAULT_ADDRESSES), help="calibrated addresses.json"
    )
    common.add_argument(
        "--verbose", action="store_true", help="enable verbose dbxdebug logging"
    )

    sub = parser.add_subparsers(dest="command", required=True)

    sub.add_parser("doctor", parents=[common], help="check prerequisites").set_defaults(
        func=cmd_doctor
    )
    sub.add_parser(
        "fetch", parents=[common], help="download/verify freeware ZZT 3.2 into --zzt-dir"
    ).set_defaults(func=cmd_fetch)
    sub.add_parser(
        "selftest", parents=[common], help="exercise pure comparison/script logic"
    ).set_defaults(func=cmd_selftest)

    p = sub.add_parser(
        "calibrate", parents=[common], help="dump registers/DS/screen for offset discovery"
    )
    p.add_argument("world")
    p.add_argument("--out", default=str(DEFAULT_DUMPS / "calibrate"))
    p.set_defaults(func=cmd_calibrate)

    p = sub.add_parser("run", parents=[common], help="run a deterministic probe script")
    p.add_argument("world")
    p.add_argument("--script", required=True)
    p.add_argument("--out", default=str(DEFAULT_DUMPS / "probe"))
    p.set_defaults(func=cmd_run)

    p = sub.add_parser("compare", parents=[common], help="diff two 4000-byte 80x25 dumps")
    p.add_argument("dos")
    p.add_argument("port")
    p.set_defaults(func=cmd_compare)

    p = sub.add_parser(
        "compare-dir",
        parents=[common],
        help="diff all .bin screens and .state.json dumps between DOS and port dirs",
    )
    p.add_argument("dos_dir")
    p.add_argument("port_dir")
    p.set_defaults(func=cmd_compare_dir)

    args = parser.parse_args(argv)
    return args.func(args)


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
