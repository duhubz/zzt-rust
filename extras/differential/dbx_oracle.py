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

# BIOS Data Area keyboard ring (`0040:001A` head, `0040:001C` tail,
# `0040:001E..003D` 16 two-byte (ascii, scancode) entries).
BDA_LINEAR = 0x0400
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
    "?": 0x35, "!": 0x02, " ": 0x39,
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
    if lowered in _KEY_BIOS:
        return _KEY_BIOS[lowered]
    if len(raw) == 1 and ord(raw) < 0x80:
        return (ord(raw), _CHAR_SCANCODES.get(lowered, 0x00))
    raise ValueError(f"unknown BIOS key name: {name!r}")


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


def cmd_calibrate(args) -> int:
    """Dump registers, the data segment, and the screen at a stable point.

    The output is the raw material for filling `addresses.json`: find the
    board/world name strings and the `RandSeed` LCG state in `ds.bin`, then
    record their `DS` offsets. The per-cycle breakpoint address comes from
    the user's own disassembly/debugger of `ZZT.EXE`.
    """
    dbx = _dbx()
    zzt_dir = Path(args.zzt_dir).resolve()
    world = Path(args.world).resolve()
    stem = _world_stem(world)
    out_dir = Path(args.out)
    out_dir.mkdir(parents=True, exist_ok=True)

    session = dbx["DosboxSession"](
        executable=args.dosbox or _find_dosbox(),
        mounts={"c": zzt_dir},
        files=[(world, f"{stem}.ZZT")],
        autoexec=["c:"],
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


def _discover_tick_break(session, tick_offset: int) -> int:
    """Find the `CurrentTick` increment/wrap block in conventional memory.

    The reference is:
        mov ax,[CurrentTick]; inc ax; mov [CurrentTick],ax
        cmp word [CurrentTick],420; jle +6; mov word [CurrentTick],1
    encoded as `A1 <off> 40 A3 <off> 81 3E <off> A4 01`. The linear address is
    load-independent of the session because it is found in the live image.
    """
    off = tick_offset.to_bytes(2, "little")
    signature = b"\xA1" + off + b"\x40\xA3" + off + b"\x81\x3E" + off + b"\xA4\x01"
    memory = session.read_bulk(0, 0xA0000)
    index = memory.find(signature)
    if index < 0:
        raise RuntimeError(
            "could not find the CurrentTick increment signature in conventional "
            "memory; recalibrate or set cycle_break / cycle_break_linear"
        )
    return index



def _inject_bios_key(gdb, name: str) -> None:
    """Enqueue one key directly into the BIOS keyboard ring (`0040:001E`).

    Safe while the CPU is halted at a GDB breakpoint, unlike QMP key presses
    which require IRQ1 to execute.
    """
    ascii_code, scan_code = key_bios(name)
    ptrs = gdb.read_memory(BDA_KBD_HEAD, 4)
    head = int.from_bytes(ptrs[0:2], "little")
    tail = int.from_bytes(ptrs[2:4], "little")
    next_tail = bios_next_tail(tail)
    if next_tail == head:
        raise RuntimeError("BIOS keyboard buffer is full while halted")
    gdb.write_memory(BDA_LINEAR + tail, bytes([ascii_code, scan_code]))
    gdb.write_memory(BDA_KBD_TAIL, next_tail.to_bytes(2, "little"))


def cmd_run(args) -> int:
    dbx = _dbx()
    zzt_dir = Path(args.zzt_dir).resolve()
    world = Path(args.world).resolve()
    stem = _world_stem(world)
    addresses = _load_addresses(Path(args.addresses))
    steps = parse_script(Path(args.script).read_text())
    out_dir = Path(args.out)

    session = dbx["DosboxSession"](
        executable=args.dosbox or _find_dosbox(),
        mounts={"c": zzt_dir},
        files=[(world, f"{stem}.ZZT")],
        autoexec=["c:"],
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

        # Now paused in play: halt once, read DS, discover/arm the per-cycle
        # breakpoint, and run the script from this halted state.
        regs = _halt_regs(session)
        ds = int(regs.get("ds", 0))
        if not ds:
            raise RuntimeError("could not read DS at the play screen")
        tick_offset = int(addresses["current_tick"], 0)
        if addresses.get("cycle_break_linear") is not None:
            break_linear = int(addresses["cycle_break_linear"], 0)
        elif addresses.get("cycle_break") is not None:
            break_linear = dbx["linear"](entry_cs, int(addresses["cycle_break"], 0))
        else:
            break_linear = _discover_tick_break(session, tick_offset)
        gdb.set_breakpoint(break_linear)

        def write_ds(offset: int, data: bytes) -> None:
            gdb.write_memory(dbx["linear"](ds, offset), data)

        pinned = False
        for command, argv in steps:
            if command == "key":
                _inject_bios_key(gdb, argv[0])
            elif command == "pin":
                seed = int(argv[0], 0) & 0xFFFFFFFF
                tick = int(argv[1], 0) & 0xFFFF
                write_ds(int(addresses["rand_seed"], 0), seed.to_bytes(4, "little"))
                write_ds(int(addresses["current_tick"], 0), tick.to_bytes(2, "little"))
                pinned = True
            elif command == "capture":
                _write_capture(out_dir, argv[0], _screen_bytes(session))
            elif command == "wait":
                for _ in range(int(argv[0], 0)):
                    gdb.continue_execution()
            # Every command leaves the guest stopped; `wait` resumes until the
            # next cycle breakpoint, and `key`/`pin`/`capture` act while halted.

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
    assert key_bios("Escape") == (0x1B, 0x01)
    assert key_bios("p") == (ord("p"), 0x19)
    assert bios_next_tail(0x1E) == 0x20
    assert bios_next_tail(0x3C) == 0x1E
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

    args = parser.parse_args(argv)
    return args.func(args)


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
