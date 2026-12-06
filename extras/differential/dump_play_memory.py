#!/usr/bin/env python3
"""Capture ZZT 3.2's runtime memory with the **stock** DOSBox-X MCP debugger.

This is the "no install" half of Phase 4. It reuses `dos_oracle.DosBoxSession`
(stock DOSBox-X, MCP `MEMDUMPBIN`) to:

  1. boot ZZT 3.2 with a world and reach *paused play*,
  2. dump conventional memory (`0x00000..0x9FFFF`) at paused states,
  3. dump it again after unpausing for a while and re-pausing,
  4. print candidate offsets for `Board`, `World`, `CurrentTick` and `RandSeed`
     by matching the board/world name strings and the Turbo Pascal LCG.

Send the printed report (or the saved `mem_*.bin` files) back for calibration.
The dumps and run directory stay under the ignored
`extras/differential/dumps/`.

Run it on the machine that has DOSBox-X (e.g. Windows):

    python extras/differential/dump_play_memory.py --world TOWN.ZZT
"""

from __future__ import annotations

import argparse
import json
import shutil
import socket
import struct
import sys
import time
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))

import dos_oracle  # noqa: E402

CONVENTIONAL_END = 0xA0000
CHUNK = 0x8000
DEFAULT_OUT = REPO_ROOT / "extras" / "differential" / "dumps" / "play_mem"

# Turbo Pascal LCG: RandSeed := RandSeed * $08088405 + 1.
LCG_MUL = 0x08088405
DEFAULT_ZZT_DIRS = [
    REPO_ROOT / "extras" / "dos-save-check" / "work" / "zzt",
    Path(r"C:\Users\Hubz\AppData\Local\Temp\zzt32_p0r5"),
    Path(r"C:\github\zzt-rust-port\extras\dos-save-check\work\zzt"),
]
DEFAULT_DOSBOX = [
    Path(r"C:\DOSBox-X\dosbox-x.exe"),
]


def find_zzt_dir(explicit: str | None) -> Path:
    if explicit:
        return Path(explicit)
    for candidate in DEFAULT_ZZT_DIRS:
        if (candidate / "ZZT.EXE").is_file():
            return candidate
    raise SystemExit(
        "no ZZT.EXE found; pass --zzt-dir (run extras/dos-save-check/setup.sh "
        "or dbx_oracle.py fetch first)"
    )


def find_dosbox(explicit: str | None) -> Path:
    import os

    if explicit:
        return Path(explicit)
    env = os.environ.get("DBXDEBUG_DOSBOX")
    if env:
        return Path(env)
    for candidate in DEFAULT_DOSBOX:
        if candidate.is_file():
            return candidate
    found = shutil.which("dosbox-x") or shutil.which("dosbox-x.exe")
    if found:
        return Path(found)
    raise SystemExit("DOSBox-X not found; pass --dosbox or set DBXDEBUG_DOSBOX")


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def stage(zzt_dir: Path, world: Path, run_dir: Path) -> Path:
    """Copy ZZT + the world into an isolated run directory."""
    run_dir.mkdir(parents=True, exist_ok=True)
    for name in ("ZZT.EXE", "ZZT.DAT", "ZZT.CFG"):
        src = zzt_dir / name
        if src.is_file():
            shutil.copy2(src, run_dir / name)
    for hlp in zzt_dir.glob("*.HLP"):
        shutil.copy2(hlp, run_dir / hlp.name)
    world_dest = run_dir / world.name.upper()
    if not world_dest.is_file():
        shutil.copy2(world, world_dest)
    return world_dest


def dump_conventional(session: dos_oracle.DosBoxSession, run_dir: Path, tag: str) -> bytes:
    data = bytearray()
    for seg in range(0, 0xA000, 0x0800):
        chunk = session.dump_memory(seg, 0, CHUNK, f"chunk-{tag}-{seg:04X}.bin")
        data.extend(chunk)
    return bytes(data)


def find_all(haystack: bytes, needle: bytes) -> list[int]:
    out = []
    start = 0
    while True:
        index = haystack.find(needle, start)
        if index < 0:
            return out
        out.append(index)
        start = index + 1


def find_pascal(haystack: bytes, text: str) -> list[int]:
    """Return the offsets of the string **body** (the byte after the length)."""
    raw = text.encode("latin1")
    if len(raw) > 50:
        raw = raw[:50]
    return [index + 1 for index in find_all(haystack, bytes([len(raw)]) + raw)]


def describe_board(mem: bytes, info_offset: int) -> dict | None:
    # info_offset points at the string body (length byte is at info_offset-1).
    board = info_offset - 1
    if board < 0:
        return None
    tiles = board + 51
    if tiles + 3348 + 2 + 152 * 33 > len(mem):
        return None
    stat_count = struct.unpack_from("<h", mem, tiles + 3348)[0]
    if not (0 <= stat_count <= 151):
        return None
    # `BoardCreate` leaves the outer ring as TileBoardEdge (1,0); the inner
    # border comes from the loaded world, so only the outer ring is checked.
    if mem[tiles : tiles + 2] != b"\x01\x00":
        return None
    if mem[tiles + 54 : tiles + 56] != b"\x01\x00":
        return None
    if mem[tiles + (26 * 2) : tiles + (26 * 2) + 2] != b"\x01\x00":
        return None
    stats = tiles + 3348 + 2
    x, y = mem[stats], mem[stats + 1]
    if not (1 <= x <= 60 and 1 <= y <= 25):
        return None
    return {
        "board_offset": board,
        "name_len": mem[board],
        "name": mem[board + 1 : board + 1 + mem[board]].decode("latin1", "replace"),
        "tiles_offset": tiles,
        "stat_count": stat_count,
        "stats_offset": stats,
        "stat0_xy": [x, y],
        "board_info_offset": stats + 152 * 33,
    }


def lcg(seed: int) -> int:
    return (seed * LCG_MUL + 1) & 0xFFFFFFFF


def find_rand_seed(prev: bytes, cur: bytes, max_steps: int = 256) -> list[dict]:
    """Find 4-byte words whose LCG iteration explains the change."""
    hits = []
    n = min(len(prev), len(cur)) - 3
    for i in range(n):
        a = prev[i : i + 4]
        b = cur[i : i + 4]
        if a == b:
            continue
        seed_a = int.from_bytes(a, "little")
        seed_b = int.from_bytes(b, "little")
        expected = seed_a
        for k in range(1, max_steps + 1):
            expected = lcg(expected)
            if expected == seed_b:
                hits.append({"offset": i, "from": seed_a, "to": seed_b, "steps": k})
                break
        if len(hits) >= 20:
            break
    return hits


def find_tick(prev: bytes, cur: bytes) -> list[dict]:
    """Find 16-bit words that advanced by a small amount (Candidate CurrentTick)."""
    hits = []
    n = min(len(prev), len(cur)) - 1
    for i in range(0, n):
        a = struct.unpack_from("<H", prev, i)[0]
        b = struct.unpack_from("<H", cur, i)[0]
        if a == b or a > 420 or b > 420:
            continue
        if b == a + 1 or (a > b and a - b < 50) or 1 <= b - a <= 20:
            hits.append({"offset": i, "from": a, "to": b, "delta": b - a})
            if len(hits) >= 40:
                break
    return hits


def find_world(mem: bytes, world_name: str) -> list[dict]:
    """Heuristic `World.Info` candidates around the Pascal world name."""
    hits = []
    for body in find_pascal(mem, world_name):
        info = body - 26  # `WorldInfo.Name` body is at offset 26.
        if info < 0 or info + 275 > len(mem):
            continue
        ammo, gems = struct.unpack_from("<hh", mem, info)
        health = struct.unpack_from("<h", mem, info + 11)[0]
        current = struct.unpack_from("<h", mem, info + 13)[0]
        if not (0 <= current <= 200):
            continue
        if not (-100 <= health <= 32000):
            continue
        hits.append(
            {
                "info_offset": info,
                "ammo": ammo,
                "gems": gems,
                "health": health,
                "current_board": current,
            }
        )
    return hits


def find_tick_blocks(mem: bytes) -> list[dict]:
    """Find the `CurrentTick` increment/wrap block by its byte signature.

    `A1 <off> 40 A3 <off> 81 3E <off> A4 01` is
    `mov ax,[off]; inc ax; mov [off],ax; cmp word [off],420`.
    """
    import re

    out = []
    for match in re.finditer(rb"\xA1(..)\x40\xA3\1\x81\x3E\1\xA4\x01", mem, re.DOTALL):
        off = int.from_bytes(match.group(1), "little")
        out.append({"linear": match.start(), "current_tick_offset": off})
    return out


def find_boards(mem: bytes) -> list[dict]:
    """Find live `Board` records by the `BoardCreate` outer ring."""
    out = []
    for tiles in find_all(mem, b"\x01\x00" * 27):
        described = describe_board(mem, tiles - 51 + 1)
        if described:
            out.append(described)
    return out


def analyze(name: str, prev: bytes, cur: bytes, board_name: str, world_name: str) -> dict:
    report: dict = {"transition": name}
    report["boards"] = find_boards(cur)
    report["named_board_candidates"] = [
        b for b in (describe_board(cur, off) for off in find_pascal(cur, board_name)) if b
    ]
    report["world_candidates"] = find_world(cur, world_name)
    report["tick_blocks"] = find_tick_blocks(cur)
    report["rand_seed_candidates"] = find_rand_seed(prev, cur)
    report["tick_candidates"] = find_tick(prev, cur)
    return report


def selftest() -> int:
    # Synthetic board at 0x1000.
    mem = bytearray(0x20000)
    board = 0x1000
    name = b"Introduction Screen"
    mem[board] = len(name)
    mem[board + 1 : board + 1 + len(name)] = name
    tiles = board + 51
    mem[tiles : tiles + 54] = b"\x01\x00" * 27     # Tiles[0][0..26], the outer ring
    mem[tiles + 54 : tiles + 56] = b"\x01\x00"     # Tiles[1][0], outer ring
    struct.pack_into("<h", mem, tiles + 3348, 5)   # StatCount
    stats = tiles + 3348 + 2
    mem[stats], mem[stats + 1] = 30, 12            # Stats[0].X/Y
    described = describe_board(bytes(mem), board + 1)
    assert described is not None, "describe_board failed"
    assert described["board_offset"] == board
    assert described["name"] == "Introduction Screen"
    assert described["stat_count"] == 5
    assert described["stat0_xy"] == [30, 12]
    assert find_pascal(bytes(mem), "Introduction Screen") == [board + 1]
    assert any(b["board_offset"] == board for b in find_boards(bytes(mem)))

    # The CurrentTick increment/wrap signature is found with its DS offset.
    tick_sig = b"\xA1\x08\x74\x40\xA3\x08\x74\x81\x3E\x08\x74\xA4\x01"
    mem[0x6000 : 0x6000 + len(tick_sig)] = tick_sig
    blocks = find_tick_blocks(bytes(mem))
    assert any(b["linear"] == 0x6000 and b["current_tick_offset"] == 0x7408 for b in blocks), blocks

    # RandSeed: place a seed and its LCG result, expect `steps`.
    prev = bytearray(0x8000)
    cur = bytearray(0x8000)
    seed, steps = 123456789, 7
    advanced = seed
    for _ in range(steps):
        advanced = lcg(advanced)
    struct.pack_into("<I", prev, 0x4000, seed)
    struct.pack_into("<I", cur, 0x4000, advanced)
    hits = find_rand_seed(bytes(prev), bytes(cur))
    assert any(h["offset"] == 0x4000 and h["steps"] == steps for h in hits), hits

    # CurrentTick: a small advance is reported.
    struct.pack_into("<H", prev, 0x5000, 100)
    struct.pack_into("<H", cur, 0x5000, 105)
    ticks = find_tick(bytes(prev), bytes(cur))
    assert any(t["offset"] == 0x5000 and t["from"] == 100 and t["to"] == 105 for t in ticks), ticks

    print("selftest: ok")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--selftest", action="store_true", help="test the analysis helpers")
    parser.add_argument("--world", default=None, help="world file (default TOWN.ZZT)")
    parser.add_argument("--zzt-dir", default=None, help="directory with ZZT.EXE/ZZT.DAT")
    parser.add_argument("--dosbox", default=None, help="DOSBox-X binary")
    parser.add_argument("--out", default=str(DEFAULT_OUT))
    parser.add_argument("--board-name", default="Introduction Screen",
                        help="current board name (TOWN board 0)")
    parser.add_argument("--world-name", default="TOWN",
                        help="World.Info.Name for the loaded world")
    parser.add_argument("--port", type=int, default=None)
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()

    zzt_dir = find_zzt_dir(args.zzt_dir)
    dosbox = find_dosbox(args.dosbox)
    world = Path(args.world) if args.world else zzt_dir / "TOWN.ZZT"
    if not world.is_file():
        world = zzt_dir / "DEMO.ZZT"
    if not world.is_file():
        raise SystemExit(f"world not found: {args.world!r}")

    out = Path(args.out)
    run_dir = out / "run"
    out.mkdir(parents=True, exist_ok=True)
    world_dest = stage(zzt_dir, world, run_dir)

    port = args.port or free_port()
    template = (REPO_ROOT / "extras" / "differential" / "dosbox-x.conf").read_text()
    conf = (
        template.replace("{{PORT}}", str(port))
        .replace("{{CAPTURES}}", str(out / "captures"))
        .replace("{{RUN_DIR}}", str(run_dir))
        .replace("{{WORLD}}", world_dest.name)
    )
    conf_path = out / "dosbox-x.conf"
    conf_path.write_text(conf)

    session = dos_oracle.DosBoxSession(dosbox, run_dir, conf_path, port, 30.0)
    dumps: list[bytes] = []
    screens: list[str] = []
    try:
        session.start()
        session.wait_for(["Game Configuration"], 30, "the game configuration screen")
        session.inject_key("K")
        session.wait_for(["Video mode"], 15, "the video mode prompt")
        session.inject_key("C")
        session.wait_for(["About ZZT..."], 90, "the About window")
        session.inject_key("Esc")
        session.wait_for(["Pick a command:"], 90, "the title/monitor screen")

        # Start play, which begins paused (`SRC/GAME.PAS:1500-1516`).
        session.inject_key("P")
        session.wait_until_absent(["Pick a command:"], 15, "the paused play screen")
        time.sleep(1.0)
        dumps.append(dump_conventional(session, run_dir, "a"))
        screens.append("\n".join(dos_oracle.cp437_text(session.screen())))

        # Unpause and run a few cycles, then pause again so the dump is stable.
        session.inject_key("Right")
        time.sleep(1.0)
        session.inject_key("P")
        time.sleep(0.5)
        dumps.append(dump_conventional(session, run_dir, "b"))
        screens.append("\n".join(dos_oracle.cp437_text(session.screen())))

        # One more move/pause for a second delta.
        session.inject_key("Right")
        time.sleep(1.0)
        session.inject_key("P")
        time.sleep(0.5)
        dumps.append(dump_conventional(session, run_dir, "c"))
        screens.append("\n".join(dos_oracle.cp437_text(session.screen())))
    finally:
        session.stop()

    for tag, data in zip("abc", dumps):
        (out / f"mem_{tag}.bin").write_bytes(data)
        (out / f"screen_{tag}.txt").write_text(screens["abc".index(tag)] + "\n")
        print(f"wrote {out / f'mem_{tag}.bin'} ({len(data)} bytes)")

    reports = [
        analyze("a->b", dumps[0], dumps[1], args.board_name, args.world_name),
        analyze("b->c", dumps[1], dumps[2], args.board_name, args.world_name),
    ]
    (out / "report.json").write_text(json.dumps(reports, indent=2) + "\n")
    print("\n== report ==")
    print(json.dumps(reports, indent=2))
    print(f"\nfull report: {out / 'report.json'}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
