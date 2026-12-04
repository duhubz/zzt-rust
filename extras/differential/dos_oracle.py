#!/usr/bin/env python3
"""DOS ZZT oracle driver for VG-001 Phase 2.

Runs the original DOS ZZT.EXE under DOSBox-X, captures the guest 80x25 text
buffer at B800:0000 through the DOSBox-X debugger MCP control channel, and
injects keys through the BIOS keyboard buffer. The captures are untracked and
consumed by `tests/dos_oracle.rs`.

Requirements:
  * DOSBox-X 2026.10.01 or later (debugger + MCP control channel).
  * The DOS ZZT 3.2 package (ZZT.EXE, ZZT.DAT, ZZT.CFG).
  * The local worlds in `test-worlds/` (untracked).

The driver deliberately does not send the MCP `BREAK` command: the 2026.10.01
Windows build crashes on it. `EXEC` commands work while the emulator is
running, so `MEMDUMPBIN` and `SM` are used directly.

The DOS timer seeds the game RNG, so this driver does not force a seed. It
captures the title and the paused first play screen twice and leaves the
static/dynamic classification to `tests/harness/dos.rs`.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import socket
import subprocess
import sys
import time
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
DEFAULT_DOSBOX = r"C:\DOSBox-X\dosbox-x.exe"
DEFAULT_ZZT_DIR = REPO_ROOT / "test-worlds" / "dos" / "zzt32"
DEFAULT_WORLDS_DIR = REPO_ROOT / "test-worlds"
DEFAULT_OUT_DIR = REPO_ROOT / "extras" / "differential" / "dumps" / "dos"
DEFAULT_RUN_ROOT = REPO_ROOT / "extras" / "differential" / "build" / "dos-run"
CONFIG_TEMPLATE = REPO_ROOT / "extras" / "differential" / "dosbox-x.conf"

MCP_HOST = "127.0.0.1"
DEFAULT_PORT = 58991
SCREEN_SEG = 0xB800
SCREEN_BYTES = 0x0FA0  # 80 * 25 * 2
BDA_SEG = 0x0040
BDA_BYTES = 0x0080

# Worlds with a message-row trigger on the existing board-b unpause key. The
# tuple is (key, message needle). The player must start adjacent to the tile
# that displays the message; the existing `Right` unpause both starts play and
# touches it. The message row is timer-colored, so the Rust comparison
# normalizes the message text attributes (`SRC/ELEMENTS.PAS:67`).
MESSAGE_TRIGGERS = {
    # Right unpauses and moves off the water tile; Left returns to the start,
    # then Up touches the water and displays the message while playing.
    "CARD": (["Right", "Left", "Up"], "blocked by water"),
    # Right collects the adjacent ammo and displays the first-ammo message.
    "KTL1": (["Right"], "Ammunition"),
}

# Scroll/object triggers that open a text window. The tuple is (key sequence
# from the paused start, needle that proves the window is open). The first key
# is also the board-b unpause key. Scrolls open their window inside
# `ElementScrollTouch` (`SRC/ELEMENTS.PAS:1022-1040`), so a touch while paused
# is enough. Objects queue `TOUCH` (`ElementObjectTouch`) and run the label on
# their next tick, so the sequence unpauses first and the driver waits for the
# window. The port replay ticks a few extra times after the last key for the
# object case.
OOP_TRIGGERS = {
    # Right touches the adjacent scroll on the password board.
    "KTL2": (["Right"], "Password System"),
    # Right unpauses and moves to (27,16); three more Rights reach the scroll
    # at (30,16) on "City Central".
    "CITY": (["Right", "Right", "Right", "Right"], "The City of ZZT"),
    # Up unpauses and climbs to (27,15); three Rights touch the "Town of ZZT"
    # object at (30,15), whose TOUCH label opens the text window.
    "TOWN": (
        ["Up", "Up", "Up", "Up", "Right", "Right", "Right"],
        "Welcome to the Town of ZZT",
    ),
}

# Deterministic game-over triggers. Each entry records the key sequence from
# the paused start, an optional OOP text-window title closed with Enter, the
# game-over message needle, and the name-entry prompt needle. CODERED2/3 board 1
# has a `Wrong code!` `:touch` label on the `three` object at `(32,18)` that runs
# `#endgame` (`SRC/OOP.PAS:695-697`). The route walks up the open row 19 and
# touches that object from below. The first key is also the board-b unpause key.
# The score stays zero, so `HighScoresAdd` does not open the name-entry prompt
# (`SRC/EDITOR.PAS:1039-1067`); the driver records that it was not applicable.
_CODERED_GAMEOVER = {
    "keys": [
        "Right",
        "Up", "Up", "Up",   # (30,19)
        "Right", "Right",    # (32,19)
        "Up",                # touch the `Wrong code!` object at (32,18)
    ],
    # `ElementPlayerTick` writes this on the bottom board row while health is
    # zero (`SRC/ELEMENTS.PAS:1340-1347`).
    "message": "Game over",
    # `PopupPromptString('Congratulations!  Enter your name:', ...)`
    # (`SRC/EDITOR.PAS:1060-1061`).
    "name_entry": "Congratulations!",
}

# A synthetic positive-score route for the `nameentry` checkpoint. The
# committed `tests/fixtures/ENTRY.ZZT` fixture has an object at `(30,11)` whose
# `:touch` label runs `#give score 500` and `#endgame` (`SRC/OOP.PAS:655-689`,
# `695-697`). Right unpauses and moves off the start, Left steps back, and Up
# touches the object from below. The positive score makes `HighScoresAdd`
# open the `TextWindowSelect` preview and the `PopupPromptString` name prompt
# (`SRC/EDITOR.PAS:1039-1067`).
_ENTRY_GAMEOVER = {
    "keys": [
        "Right",  # unpause, move to (31,12)
        "Left",   # step back to (30,12)
        "Up",     # touch the `@score` object at (30,11)
    ],
    "message": "Game over",
    "name_entry": "Congratulations!",
}

GAMEOVER_TRIGGERS = {
    "CODERED2": _CODERED_GAMEOVER,
    "CODERED3": _CODERED_GAMEOVER,
    "ENTRY": _ENTRY_GAMEOVER,
}

# Editor screen-matrix routes. Each entry is captured after `keys` and
# `wait` (if any); `cancel` closes the modal without changing the world.
# `exits` means the cancel key also leaves the editor for the monitor.
# The editor is entered from the monitor after loading the world through the
# `W` picker (`GameWorldLoad` uses `titleOnly = false`).
PLAY_GROUPS = {
    "title-board",
    "pause",
    "gameover",
    "message",
    "help",
    "oop",
    "dark",
    "nameentry",
}

EDITOR_ROUTES = {
    "DEMO": [
        {"name": "main", "keys": [], "wait": None, "cancel": None},
        {"name": "strips", "keys": ["P", "P", "C", "C", "C"], "wait": None, "cancel": None},
        {"name": "elements", "keys": ["F1"], "wait": "Items:", "cancel": "Esc"},
        {"name": "board-list", "keys": ["B"], "wait": "Menu", "cancel": "Esc"},
        {"name": "board-info", "keys": ["I"], "wait": "Board Information", "cancel": "Esc"},
        {
            "name": "stat",
            "keys": [
                "B",
                "Down",
                "Enter",
                "Right",
                "Right",
                "Right",
                "Right",
                "Right",
                "Right",
                "Right",
                "Right",
                "Right",
                "Up",
                "Up",
                "Enter",
            ],
            "wait": "Room thru passage?",
            "cancel": "Esc",
        },
        {"name": "help", "keys": ["H"], "wait": "World editor help", "cancel": "Esc"},
        {"name": "transfer", "keys": ["T"], "wait": "Transfer board:", "cancel": "Esc"},
        {"name": "debug", "keys": ["?", "H", "E", "A", "L", "T", "H"], "wait": None, "cancel": "Esc"},
        {"name": "text", "keys": ["F4", "H", "E", "L", "L", "O"], "wait": None, "cancel": "Esc"},
        {"name": "prompt-clear", "keys": ["Z"], "wait": "Clear board?", "cancel": "Esc"},
        {"name": "prompt-new", "keys": ["N"], "wait": "Make new world?", "cancel": "Esc"},
        {"name": "prompt-save", "keys": ["S"], "wait": "Save world:", "cancel": "Esc"},
        {
            "name": "prompt-quit",
            "keys": ["Space", "Q"],
            "wait": "Save first?",
            "cancel": "N",
            "exits": True,
        },
    ],
    "1ENCY3C": [
        {
            "name": "edge",
            "keys": ["B", "Down", "Down", "Enter"],
            "wait": None,
            "cancel": None,
        },
    ],
}

# The controlled world set copied into a `pickers` run directory. The reference
# `GameWorldLoad` lists `*.ZZT` in directory order (`SRC/GAME.PAS:844-855`) and
# replaces the official names with `WorldFileDescValues` (`SRC/ZZT.PAS:130-144`).
# The port sorts by label; DOSBox-X enumerates the mounted host directory in 8.3
# name order, so copying this alphabetical set keeps both lists aligned.
PICKER_WORLDS = ("CAVES", "CITY", "DEMO", "DUNGEONS", "TOUR", "TOWN")
# A saved game for the `R` picker (`GameWorldLoad('.SAV')`,
# `SRC/GAME.PAS:1659-1665`).
PICKER_SAVED_GAME = "TEST.SAV"
# `HIGH_SCORE_COUNT` (`SRC/GAMEVARS.PAS:37`).
HIGH_SCORE_COUNT = 30
# The deterministic `.HI` table used by the `H` high-score window
# (`HighScoresLoad`/`HighScoresInitTextWindow`, `SRC/EDITOR.PAS:938-986`).
HIGH_SCORE_ENTRIES = (
    ("ALPHA", 5000),
    ("BRAVO", 4000),
    ("CHARLIE", 3000),
    ("DELTA", 2000),
    ("ECHO", 1000),
)

# `H` opens `GAME.HLP` with the title `Playing ZZT`
# (`SRC/ELEMENTS.PAS:1447-1449`). The window blocks the gameplay loop until Esc
# (`TextWindowDisplayFile`, `SRC/TXTWIND.PAS:619-632`).
HELP_TITLE = "Playing ZZT"

# The reference only unpauses when a movement key targets a walkable tile
# (`SRC/GAME.PAS:1544-1567`), so the driver tries the four cardinal directions
# until `Pausing...` clears.
UNPAUSE_KEYS = ("Right", "Left", "Up", "Down")

# ASCII + scan codes for the BIOS keyboard buffer. Arrow keys have ASCII 0.
# The `dark` checkpoint types the reference debug prompt (`SRC/GAME.PAS:1354-1409`),
# so the letters used by `DARK` and `TORCHES` are included.
KEYS = {
    "K": (0x4B, 0x25),
    "C": (0x43, 0x2E),
    "A": (0x41, 0x1E),
    "B": (0x42, 0x30),
    "D": (0x44, 0x20),
    "E": (0x45, 0x12),
    "H": (0x48, 0x23),
    "I": (0x49, 0x17),
    "L": (0x4C, 0x26),
    "O": (0x4F, 0x18),
    "Q": (0x51, 0x10),
    "R": (0x52, 0x13),
    "S": (0x53, 0x1F),
    "T": (0x54, 0x14),
    "W": (0x57, 0x11),
    "X": (0x58, 0x2D),
    "Y": (0x59, 0x15),
    "Z": (0x5A, 0x2C),
    "?": (0x3F, 0x35),
    "!": (0x21, 0x02),
    "Esc": (0x1B, 0x01),
    "P": (0x50, 0x19),
    "N": (0x4E, 0x31),
    "Enter": (0x0D, 0x1C),
    "Space": (0x20, 0x39),
    "Tab": (0x09, 0x0F),
    "Backspace": (0x08, 0x0E),
    "F1": (0x00, 0x3B),
    "F2": (0x00, 0x3C),
    "F3": (0x00, 0x3D),
    "F4": (0x00, 0x3E),
    "Up": (0x00, 0x48),
    "Down": (0x00, 0x50),
    "Left": (0x00, 0x4B),
    "Right": (0x00, 0x4D),
}


class OracleError(RuntimeError):
    pass


class DosLoadError(OracleError):
    """DOS ZZT reported a load error (for example a missing world part)."""
    pass


def cp437_text(data: bytes) -> list[str]:
    """Decodes a raw 80x25 character/attribute dump into display rows."""
    rows = []
    for y in range(25):
        row = data[y * 80 * 2 : (y + 1) * 80 * 2 : 2]
        rows.append("".join(chr(value) if 32 <= value < 127 else "." for value in row))
    return rows


def screen_contains(data: bytes, needle: str) -> bool:
    return needle in "\n".join(cp437_text(data))


def dark_board(data: bytes) -> bool:
    """True when most of the 60x25 board is the reference darkness cell.

    `BoardDrawTile` writes `#176` with `$07` for hidden tiles in a dark room
    (`SRC/GAME.PAS:371-376`). A lit board has at most a handful of these.
    """
    count = 0
    for y in range(25):
        for x in range(60):
            offset = (y * 80 + x) * 2
            if data[offset] == 176 and (data[offset + 1] & 0x7F) == 0x07:
                count += 1
    return count >= 1000


def torch_lit(data: bytes) -> bool:
    """True when the sidebar torch gauge has at least one filled cell.

    `GameUpdateSidebar` writes `#177` for filled gauge cells at row 9,
    columns 75..78 (`SRC/GAME.PAS:1119-1127`).
    """
    for x in range(75, 79):
        offset = (9 * 80 + x) * 2
        if data[offset] == 177:
            return True
    return False


def debug_prompt_cursor(data: bytes) -> int | None:
    """Returns the 0-based column of the `GameDebugPrompt` cursor, if open.

    `PromptString(63, 5, $1E, $0F, 11, ...)` draws the cursor `#31` at
    `(63 + Length(buffer), 4)` with attribute `$1F`
    (`SRC/GAME.PAS:563-573`). Waiting for it to advance after each typed letter
    prevents ZZT's `InputUpdate` from collapsing a multi-key BIOS burst into its
    last character (`SRC/INPUT.PAS:200-212`).
    """
    for x in range(63, 75):
        offset = (4 * 80 + x) * 2
        if data[offset] == 31 and (data[offset + 1] & 0x7F) == 0x1F:
            return x
    return None


class McpConnection:
    def __init__(self, sock: socket.socket, timeout: float = 15) -> None:
        self.sock = sock
        self.timeout = timeout
        self.sock.settimeout(timeout)
        self.file = sock.makefile("rwb", buffering=0)
        self.next_id = 0

    def request(self, command: str, timeout: float | None = None) -> list[str]:
        if timeout is None:
            timeout = self.timeout
        self.next_id += 1
        request_id = self.next_id
        line = f"REQ {request_id} {command}\n".encode("ascii")
        self.file.write(line)
        deadline = time.time() + timeout
        lines: list[str] = []
        while time.time() < deadline:
            try:
                raw = self.file.readline()
            except socket.timeout:
                raise OracleError(f"timeout waiting for MCP response to {command!r}")
            if not raw:
                raise OracleError(f"MCP connection closed while running {command!r}")
            text = raw.decode("ascii", "replace").rstrip("\r\n")
            lines.append(text)
            if text.startswith("END "):
                return lines
        raise OracleError(f"timeout waiting for MCP response to {command!r}")

    def ping(self) -> None:
        lines = self.request("PING")
        if not any("PONG" in line for line in lines):
            raise OracleError(f"MCP PING failed: {lines}")

    def exec(self, command: str, timeout: float | None = None) -> list[str]:
        lines = self.request(f"EXEC {command}", timeout)
        for line in lines:
            if line.startswith("BEGIN ") and "ERR" in line:
                raise OracleError(f"MCP EXEC {command!r} failed: {lines}")
        return lines

    def close(self) -> None:
        try:
            self.file.close()
        finally:
            self.sock.close()


class DosBoxSession:
    def __init__(
        self,
        dosbox: Path,
        run_dir: Path,
        config_path: Path,
        port: int,
        timeout: float,
    ) -> None:
        self.dosbox = dosbox
        self.run_dir = run_dir
        self.config_path = config_path
        self.port = port
        self.timeout = timeout
        self.server: socket.socket | None = None
        self.process: subprocess.Popen[bytes] | None = None
        self.mcp: McpConnection | None = None

    def start(self) -> None:
        self.server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        self.server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        self.server.bind((MCP_HOST, self.port))
        self.server.listen(1)
        self.server.settimeout(30)
        self.process = subprocess.Popen(
            [str(self.dosbox), "-conf", str(self.config_path)],
            cwd=str(self.run_dir),
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        try:
            sock, _ = self.server.accept()
        except socket.timeout:
            raise OracleError(
                f"DOSBox-X did not connect to the MCP server on port {self.port}"
            )
        self.mcp = McpConnection(sock, self.timeout)
        self.mcp.ping()

    def stop(self) -> None:
        if self.mcp is not None:
            self.mcp.close()
            self.mcp = None
        if self.process is not None:
            self.process.terminate()
            try:
                self.process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.process.kill()
                try:
                    self.process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    pass
            self.process = None
        if self.server is not None:
            self.server.close()
            self.server = None

    def dump_memory(self, segment: int, offset: int, count: int, name: str) -> bytes:
        assert self.mcp is not None
        path = self.run_dir / name
        if path.exists():
            path.unlink()
        command = f"MEMDUMPBIN {segment:04X}:{offset:04X} {count:04X} {path}"
        self.mcp.exec(command)
        if not path.exists():
            raise OracleError(f"DOSBox-X did not write {path}")
        data = path.read_bytes()
        if len(data) != count:
            raise OracleError(
                f"memory dump {path} is {len(data)} bytes; expected {count}"
            )
        return data

    def screen(self) -> bytes:
        return self.dump_memory(SCREEN_SEG, 0, SCREEN_BYTES, "screen.bin")

    def bda(self) -> bytes:
        return self.dump_memory(BDA_SEG, 0, BDA_BYTES, "bda.bin")

    def tick_count(self) -> int:
        bda = self.bda()
        return int.from_bytes(bda[0x6C:0x70], "little")

    def inject_key(self, name: str) -> None:
        assert self.mcp is not None
        ascii_code, scan_code = KEYS[name]
        bda = self.bda()
        head = bda[0x1A] | (bda[0x1B] << 8)
        tail = bda[0x1C] | (bda[0x1D] << 8)
        if not (0x1E <= tail <= 0x3D):
            raise OracleError(f"unexpected BIOS keyboard tail {tail:#06x}")
        if (tail + 2) % 32 == head % 32:
            # The 16-entry buffer is full; wait for the game to consume a key.
            time.sleep(0.2)
            bda = self.bda()
            tail = bda[0x1C] | (bda[0x1D] << 8)
        self.mcp.exec(
            f"SM 0040 {tail:04X} {ascii_code:02X} {scan_code:02X}"
        )
        new_tail = 0x1E + ((tail - 0x1E + 2) % 32)
        self.mcp.exec(f"SM 0040 001C {new_tail:02X} 00")

    def wait_for(self, needles: list[str], timeout: float, description: str) -> bytes:
        deadline = time.time() + timeout
        last = b""
        while time.time() < deadline:
            last = self.screen()
            text = "\n".join(cp437_text(last))
            if all(needle in text for needle in needles):
                return last
            time.sleep(0.15)
        raise OracleError(
            f"timed out waiting for {description}; last screen:\n"
            + "\n".join(cp437_text(last))
        )

    def wait_until_absent(
        self, needles: list[str], timeout: float, description: str
    ) -> bytes:
        deadline = time.time() + timeout
        last = b""
        while time.time() < deadline:
            last = self.screen()
            text = "\n".join(cp437_text(last))
            if not any(needle in text for needle in needles):
                return last
            time.sleep(0.15)
        raise OracleError(
            f"timed out waiting for {description}; last screen:\n"
            + "\n".join(cp437_text(last))
        )

    def wait_for_dark(self, timeout: float, description: str) -> bytes:
        deadline = time.time() + timeout
        last = b""
        while time.time() < deadline:
            last = self.screen()
            if dark_board(last):
                return last
            time.sleep(0.15)
        raise OracleError(
            f"timed out waiting for {description}; last screen:\n"
            + "\n".join(cp437_text(last))
        )

    def wait_for_torch(self, timeout: float, description: str) -> bytes:
        deadline = time.time() + timeout
        last = b""
        while time.time() < deadline:
            last = self.screen()
            if torch_lit(last):
                return last
            time.sleep(0.15)
        raise OracleError(
            f"timed out waiting for {description}; last screen:\n"
            + "\n".join(cp437_text(last))
        )

    def wait_for_debug_cursor(
        self, column: int, timeout: float, description: str
    ) -> bytes:
        deadline = time.time() + timeout
        last = b""
        while time.time() < deadline:
            last = self.screen()
            if debug_prompt_cursor(last) == column:
                return last
            time.sleep(0.05)
        raise OracleError(
            f"timed out waiting for {description}; last screen:\n"
            + "\n".join(cp437_text(last))
        )

    def capture(self, out_dir: Path, name: str) -> Path:
        data = self.screen()
        path = out_dir / f"{name}.bin"
        path.write_bytes(data)
        text_path = out_dir / f"{name}.txt"
        text_path.write_text("\n".join(cp437_text(data)) + "\n", encoding="utf-8")
        return path


def render_config(
    template: Path,
    run_dir: Path,
    captures: Path,
    world: str,
    port: int,
) -> str:
    text = template.read_text(encoding="utf-8")
    text = text.replace("{{RUN_DIR}}", str(run_dir))
    text = text.replace("{{CAPTURES}}", str(captures))
    text = text.replace("{{WORLD}}", world)
    text = text.replace("{{PORT}}", str(port))
    return text


def copy_asset(source: Path, destination: Path) -> None:
    if not source.is_file():
        raise OracleError(f"missing DOS asset {source}")
    destination.write_bytes(source.read_bytes())


def find_asset(directory: Path, file_name: str) -> Path | None:
    """Returns a case-insensitive match for ``file_name`` in ``directory``.

    DOS 8.3 names are case-insensitive; the local corpus mixes upper- and
    lowercase extensions (for example ``Card.zzt``).
    """
    target = file_name.lower()
    for path in directory.iterdir():
        if path.is_file() and path.name.lower() == target:
            return path
    return None


def world_info_name(world_path: Path) -> str | None:
    """Returns ``World.Info.Name`` from a ``.ZZT`` file.

    The modern header is an ``i16`` version marker (``-1``), an ``i16`` board
    count, then ``WorldInfo`` (`SRC/GAME.PAS:691-761`). ``WorldInfo.Name`` is a
    Pascal ``string[20]`` after ten ``i16`` fields and the seven-byte key array,
    so its length byte is at offset ``4 + 25``. Legacy worlds have no version
    marker, so ``WorldInfo`` starts at offset 2.
    """
    data = world_path.read_bytes()
    if len(data) < 6:
        return None
    first_word = int.from_bytes(data[0:2], "little", signed=True)
    info_offset = 4 if first_word == -1 else 2
    name_offset = info_offset + 25
    if len(data) <= name_offset:
        return None
    length = data[name_offset]
    name = data[name_offset + 1 : name_offset + 1 + length]
    return name.decode("ascii", "replace")


def write_high_scores(path: Path, entries: tuple[tuple[str, int], ...]) -> None:
    """Writes a reference ``THighScoreList`` (`.HI`).

    One record is a ``string[50]`` (length byte plus 50 bytes) and a
    little-endian ``i16`` score (`SRC/GAMEVARS.PAS:143-148`,
    `SRC/EDITOR.PAS:938-986`). Unnamed slots use length 0 and score ``-1``
    (`SRC/EDITOR.PAS:952-956`).
    """
    data = bytearray()
    for index in range(HIGH_SCORE_COUNT):
        if index < len(entries):
            name, score = entries[index]
        else:
            name, score = "", -1
        encoded = name.encode("ascii")[:50]
        data.append(len(encoded))
        data.extend(encoded)
        data.extend(b"\x00" * (50 - len(encoded)))
        data.extend(int(score).to_bytes(2, "little", signed=True))
    path.write_bytes(data)


def prepare_picker_assets(
    args: argparse.Namespace, run_dir: Path, world_path: Path
) -> dict:
    """Copies the controlled picker world set, saved game, and `.HI` table.

    The reference lists ``*.ZZT``/``*.SAV`` in the current directory
    (`SRC/GAME.PAS:829-871`, `1659-1665`) and loads
    ``World.Info.Name + '.HI'`` for the high-score window
    (`SRC/EDITOR.PAS:938-943`). Missing assets are recorded so the Rust harness
    can skip the corresponding checkpoint cleanly.
    """
    result: dict = {"picker_worlds": [], "saved_game": None, "high_score_file": None}
    for name in PICKER_WORLDS:
        source = find_asset(args.worlds_dir, f"{name}.ZZT")
        if source is None:
            continue
        (run_dir / f"{name}.ZZT").write_bytes(source.read_bytes())
        result["picker_worlds"].append(f"{name}.ZZT")
    saved_source = find_asset(args.worlds_dir, PICKER_SAVED_GAME)
    if saved_source is not None:
        (run_dir / PICKER_SAVED_GAME).write_bytes(saved_source.read_bytes())
        result["saved_game"] = PICKER_SAVED_GAME
    name = world_info_name(world_path)
    if name:
        write_high_scores(run_dir / f"{name}.HI", HIGH_SCORE_ENTRIES)
        result["high_score_file"] = f"{name}.HI"
    return result


def unpause_play(
    session: DosBoxSession, sent_keys: list[str]
) -> list[str] | None:
    """Ensures the play screen is unpaused before a checkpoint that needs it.

    The reference only clears `GamePaused` when the movement key targets a
    walkable tile (`SRC/GAME.PAS:1544-1567`). The caller has already sent
    ``sent_keys``; try the remaining cardinal directions until `Pausing...`
    clears. Returns the complete key sequence (including the keys already sent)
    so the port replay can reproduce the player position, or ``None`` when the
    world cannot be unpaused.
    """
    if not screen_contains(session.screen(), "Pausing..."):
        return list(sent_keys)
    for key in UNPAUSE_KEYS:
        if key in sent_keys:
            continue
        session.inject_key(key)
        sent_keys.append(key)
        try:
            session.wait_until_absent(["Pausing..."], 4, "the paused status")
            return list(sent_keys)
        except OracleError:
            continue
    return None


def type_debug_command(session: DosBoxSession, command: str) -> None:
    """Types one reference `GameDebugPrompt` command (`SRC/GAME.PAS:1354-1409`).

    `?` is handled in `ElementPlayerTick` (`SRC/ELEMENTS.PAS:1453-1456`) and
    opens a modal prompt that blocks the gameplay loop until Enter. Wait for the
    prompt cursor before typing, and for it to advance after each letter:
    `InputUpdate` keeps only the last character when several BIOS keys arrive in
    one poll (`SRC/INPUT.PAS:200-212`), so a slow world can otherwise drop the
    command word.
    """
    session.inject_key("?")
    session.wait_for_debug_cursor(63, 5, "the debug prompt")
    for index, letter in enumerate(command, start=1):
        session.inject_key(letter)
        session.wait_for_debug_cursor(
            63 + index, 5, f"the {command!r} command cursor"
        )
    session.inject_key("Enter")


def ensure_monitor(session: DosBoxSession, timeout: float = 5) -> None:
    """Returns to the title monitor after an optional picker/modal failure.

    The picker captures are best-effort: a world whose `.HI` filename is not a
    valid DOS 8.3 name cannot open the high-score window (`HighScoresLoad`,
    `SRC/EDITOR.PAS:938-943`), and a failed modal must not abort the other
    checkpoint groups. If a modal is still open, Esc closes it; Esc on the
    monitor opens the `Quit ZZT?` prompt, which is cancelled with `N`.
    """
    try:
        session.wait_for(["Pick a command:"], 2, "the title monitor")
        return
    except OracleError:
        pass
    session.inject_key("Esc")
    time.sleep(0.3)
    screen = session.screen()
    if screen_contains(screen, "Quit ZZT?"):
        for _ in range(3):
            session.inject_key("N")
            time.sleep(0.2)
            screen = session.screen()
            if not screen_contains(screen, "Quit ZZT?"):
                break
    try:
        session.wait_for(["Pick a command:"], timeout, "the title monitor")
    except OracleError:
        pass


def run_world(
    world_path: Path,
    args: argparse.Namespace,
    out_root: Path,
    run_root: Path,
    port: int,
) -> dict:
    stem = world_path.stem.upper()
    run_dir = run_root / stem
    if run_dir.exists():
        shutil.rmtree(run_dir)
    run_dir.mkdir(parents=True)
    out_dir = out_root / stem
    if out_dir.exists():
        shutil.rmtree(out_dir)
    out_dir.mkdir(parents=True)

    copy_asset(args.zzt_dir / "ZZT.EXE", run_dir / "ZZT.EXE")
    copy_asset(args.zzt_dir / "ZZT.DAT", run_dir / "ZZT.DAT")
    copy_asset(args.zzt_dir / "ZZT.CFG", run_dir / "ZZT.CFG")
    copy_asset(world_path, run_dir / f"{stem}.ZZT")

    groups = checkpoint_groups(args)
    picker_assets: dict = {}
    if "pickers" in groups:
        picker_assets = prepare_picker_assets(args, run_dir, world_path)

    config_text = render_config(
        args.config_template, run_dir, run_dir, f"{stem}.ZZT", port
    )
    config_path = run_dir / "dosbox-x.conf"
    config_path.write_text(config_text, encoding="ascii")

    session = DosBoxSession(args.dosbox, run_dir, config_path, port, args.timeout)
    result: dict = {
        "world": world_path.name,
        "stem": stem,
        "status": "error",
        "startup_tick": None,
        "title_static": None,
        "board_static": None,
        "checkpoints": sorted(groups),
        "run_dir": str(run_dir),
        "notes": [],
    }
    result.update(picker_assets)
    try:
        session.start()
        session.wait_for(["Game Configuration"], 30, "the game configuration screen")
        session.inject_key("K")
        session.wait_for(["Video mode"], 15, "the video mode prompt")
        session.inject_key("C")

        # `JustStarted` opens the About text window on the first title loop
        # (`SRC/GAME.PAS:1488-1489`); close it before capturing the monitor.
        session.wait_for(["About ZZT..."], 90, "the About window")
        session.inject_key("Esc")
        session.wait_for(["Pick a command:"], 90, "the title/monitor screen")

        # Detect a DOS load error before dismissing the error window. The
        # error window can appear a moment after `Pick a command:` is drawn.
        time.sleep(0.5)
        title_screen = session.screen()
        if screen_contains(title_screen, "DOS Error:") or screen_contains(
            title_screen, "Error #"
        ):
            raise DosLoadError(
                "DOS ZZT reported a load error:\n" + "\n".join(cp437_text(title_screen))
            )

        # `GamePlayLoop` writes the startup filename at row 8 on the first
        # cycle (`SRC/GAME.PAS:1490-1493`); a harmless key runs another cycle
        # and updates the sidebar with `World.Info.Name` (`SRC/GAME.PAS:1462-1465`).
        session.inject_key("Space")
        time.sleep(0.4)
        # Close a world-specific modal text window. If none is open, Esc opens
        # the `Quit ZZT?` prompt; cancel it with N.
        session.inject_key("Esc")
        time.sleep(0.3)
        title_screen = session.screen()
        if screen_contains(title_screen, "Quit ZZT?"):
            for _ in range(3):
                session.inject_key("N")
                time.sleep(0.3)
                title_screen = session.screen()
                if not screen_contains(title_screen, "Quit ZZT?"):
                    break
            else:
                raise OracleError("could not cancel the Quit ZZT? prompt")
        session.wait_for(
            ["Pick a command:"], 15, "the title screen after closing modals"
        )

        # Let the text-window/board reveal finish before capturing.
        time.sleep(0.8)

        result["startup_tick"] = session.tick_count()
        session.capture(out_dir, "title-a")
        time.sleep(0.5)
        session.capture(out_dir, "title-b")

        if "editor" in groups:
            # The startup world is loaded with `titleOnly = true`, which sets
            # `IsSave` and `BoardCount = 0` (`SRC/GAME.PAS:737-741`); the editor
            # refuses that state and creates a new world
            # (`SRC/EDITOR.PAS:621-624`). Load the world through the `W` picker
            # first so `GameWorldLoad` uses `titleOnly = false`
            # (`SRC/GAME.PAS:829-866`), then enter the editor.
            try:
                session.inject_key("W")
                session.wait_for(["ZZT Worlds"], 15, "the world picker")
                time.sleep(0.5)
                session.inject_key("Enter")
                time.sleep(0.8)
                session.wait_for(
                    ["Pick a command:"], 15, "the monitor after loading the world"
                )

                # `E` enters `EditorLoop` from the monitor when `EditorEnabled`
                # (`SRC/GAME.PAS:1650-1654`). The editor draws `ZZT Editor` in
                # the sidebar (`SRC/EDITOR.PAS:89-143`); the cursor starts at
                # `(30,12)` (`SRC/EDITOR.PAS:620-660`).
                session.inject_key("E")
                session.wait_for(["ZZT Editor"], 20, "the editor screen")
                time.sleep(0.8)

                route = EDITOR_ROUTES.get(
                    stem,
                    [{"name": "main", "keys": [], "wait": None, "cancel": None}],
                )
                result["editor_expected_groups"] = " ".join(
                    entry["name"] for entry in route
                )
                exited = False
                cumulative_keys: list[str] = []
                completed_groups: list[str] = []
                for entry in route:
                    cumulative_keys.extend(entry["keys"])
                    for key in entry["keys"]:
                        session.inject_key(key)
                        time.sleep(0.1)
                    if entry["wait"]:
                        session.wait_for(
                            [entry["wait"]], 15, f"editor {entry['name']}"
                        )
                    time.sleep(0.6)
                    session.capture(out_dir, f"editor-{entry['name']}-a")
                    time.sleep(0.4)
                    session.capture(out_dir, f"editor-{entry['name']}-b")
                    result[f"editor_{entry['name']}_route"] = " ".join(cumulative_keys)
                    completed_groups.append(entry["name"])
                    result["editor_groups"] = " ".join(completed_groups)
                    if entry["cancel"]:
                        session.inject_key(entry["cancel"])
                        time.sleep(0.4)
                        if not entry.get("exits"):
                            cumulative_keys.append(entry["cancel"])
                    if entry.get("exits"):
                        session.wait_for(
                            ["Pick a command:"], 15, "the monitor after the editor"
                        )
                        exited = True
                        break

                if not exited:
                    # `Q` exits the editor; `EditorAskSaveChanged` only prompts
                    # when the world was modified (`SRC/EDITOR.PAS:200-208`,
                    # `784-786`).
                    session.inject_key("Q")
                    time.sleep(0.5)
                    screen = session.screen()
                    if screen_contains(screen, "Save first?"):
                        session.inject_key("N")
                        time.sleep(0.3)
                    session.wait_for(
                        ["Pick a command:"], 15, "the monitor after the editor"
                    )
            except OracleError as error:
                result["notes"].append(f"editor capture failed: {error}")
                # The editor matrix is a standalone run; a partial editor
                # failure must fail the world instead of passing with missing
                # groups.
                raise

        if "pickers" in groups:
            # `W`/`R` open `GameWorldLoad`'s text-window file lists
            # (`SRC/GAME.PAS:829-871`, `1629-1634`, `1659-1665`); `H` opens
            # `HighScoresDisplay(1)` (`SRC/GAME.PAS:1666-1669`,
            # `SRC/EDITOR.PAS:988-1001`). All three are blocking modals, so the
            # title board behind them is frozen at the window-open tick; the
            # comparison skips the board outside the text-window region
            # (DIV-065).
            if not result.get("picker_worlds"):
                result["notes"].append(
                    "world picker checkpoint skipped: no picker worlds"
                )
            else:
                try:
                    session.inject_key("W")
                    session.wait_for(["ZZT Worlds"], 15, "the world picker")
                    time.sleep(0.8)
                    session.capture(out_dir, "world-picker-a")
                    time.sleep(0.5)
                    session.capture(out_dir, "world-picker-b")
                    session.inject_key("Esc")
                    session.wait_until_absent(
                        ["ZZT Worlds"], 10, "the closed world picker"
                    )
                except OracleError as error:
                    result["notes"].append(f"world picker capture failed: {error}")
                    ensure_monitor(session)

            if not result.get("saved_game"):
                result["notes"].append(
                    "saved-game picker checkpoint skipped: no .SAV file"
                )
            else:
                try:
                    session.inject_key("R")
                    session.wait_for(["Saved Games"], 15, "the saved-game picker")
                    time.sleep(0.8)
                    session.capture(out_dir, "saved-picker-a")
                    time.sleep(0.5)
                    session.capture(out_dir, "saved-picker-b")
                    session.inject_key("Esc")
                    session.wait_until_absent(
                        ["Saved Games"], 10, "the closed saved-game picker"
                    )
                except OracleError as error:
                    result["notes"].append(f"saved-picker capture failed: {error}")
                    ensure_monitor(session)

            if not result.get("high_score_file"):
                result["notes"].append(
                    "high-score checkpoint skipped: no .HI file"
                )
            else:
                try:
                    session.inject_key("H")
                    session.wait_for(["High scores for"], 15, "the high-score window")
                    time.sleep(0.8)
                    session.capture(out_dir, "highscores-a")
                    time.sleep(0.5)
                    session.capture(out_dir, "highscores-b")
                    session.inject_key("Esc")
                    session.wait_until_absent(
                        ["High scores for"], 10, "the closed high-score window"
                    )
                except OracleError as error:
                    # A `.HI` filename that is not a valid DOS 8.3 name (for
                    # example `3 Trials.HI`) cannot be opened by the reference;
                    # record it as a DOS-only skip and keep the other groups.
                    result["notes"].append(f"high-score capture failed: {error}")
                    ensure_monitor(session)

        if "about" in checkpoint_groups(args):
            # Reopen About from the fully drawn monitor screen. The startup
            # window opens before the title board is drawn, so cells outside
            # the 49-column frame still hold the blue background there.
            session.inject_key("A")
            session.wait_for(["About ZZT..."], 15, "the About window from the menu")
            # The window is static once the reveal finishes; two captures
            # identify the cells that can be compared strictly.
            time.sleep(0.8)
            session.capture(out_dir, "about-a")
            time.sleep(0.5)
            session.capture(out_dir, "about-b")
            session.inject_key("Esc")
            session.wait_for(["Pick a command:"], 15, "the title screen after About")

        # The editor screen matrix is a standalone run: it enters the editor
        # from the monitor and does not need the play captures. Skip the play
        # path when no play checkpoint group was requested, so the editor route
        # cannot disturb the baseline board capture.
        if not (
            groups
            & {
                "title-board",
                "pause",
                "gameover",
                "message",
                "help",
                "oop",
                "dark",
                "nameentry",
            }
        ):
            result["status"] = "ok"
            (out_dir / "meta.json").write_text(
                json.dumps(result, indent=2) + "\n", encoding="utf-8"
            )
            return result

        session.inject_key("P")
        session.wait_for(["Health:"], 60, "the play screen")
        # Let the board-change transition finish before capturing.
        time.sleep(0.8)
        session.capture(out_dir, "board-a")

        if "pause" in checkpoint_groups(args):
            # The reference starts play paused (`SRC/GAME.PAS:1679-1680`) and
            # writes `Pausing...` on sidebar row 5 (`SRC/GAME.PAS:1533`). The
            # player glyph blinks in the paused branch (`DIV-117`), so the
            # Rust comparison uses the message row and the sidebar only.
            session.capture(out_dir, "pause-a")
            time.sleep(0.2)
            session.capture(out_dir, "pause-b")

        # The reference starts play paused (`SRC/GAME.PAS:1679-1680`). A
        # movement key unpauses it (`SRC/GAME.PAS:1548-1556`); if the direction
        # is blocked the screen stays paused, which is still a valid stable
        # second capture for the static-cell comparison. A message world uses
        # its mapped trigger key instead, so the touch happens from the start
        # position; a blocked touch (for example water) leaves the game paused.
        trigger = (
            MESSAGE_TRIGGERS.get(stem)
            if "message" in checkpoint_groups(args)
            else None
        )
        # The oop group needs the same per-world first key so board-b and the
        # trigger sequence share the unpause step.
        oop_trigger = (
            OOP_TRIGGERS.get(stem) if "oop" in checkpoint_groups(args) else None
        )
        if trigger is None:
            trigger = oop_trigger
        board_key = trigger[0][0] if trigger is not None else "Right"
        session.inject_key(board_key)
        try:
            session.wait_until_absent(["Pausing..."], 8, "the paused status")
        except OracleError as error:
            result["notes"].append(f"unpause not observed: {error}")
        time.sleep(0.6)
        session.capture(out_dir, "board-b")
        # The full movement sequence from the paused start. The message, oop,
        # and help groups move the player before the dark checkpoint; the torch
        # ellipse is centered on the player, so the port replay must reproduce
        # every movement key, not just the dark unpause.
        play_keys = [board_key]

        # The game-over group ends the play session, so run it before the
        # remaining play checkpoints and skip them afterwards.
        play_ended = False
        if checkpoint_groups(args) & {"gameover", "nameentry"}:
            gameover = GAMEOVER_TRIGGERS.get(stem)
            if gameover is None:
                result["notes"].append(
                    "gameover/nameentry checkpoint skipped: no trigger mapping"
                )
            else:
                keys = gameover["keys"]
                window = gameover.get("window")
                try:
                    # The first key was already sent for board-b. Walk the
                    # recorded route; if it includes Enter, close the score
                    # object's text window on its `!a;A` link.
                    for key in keys[1:]:
                        if key == "Enter":
                            if window:
                                session.wait_for(
                                    [window],
                                    10,
                                    f"the {window!r} text window",
                                )
                            session.inject_key("Enter")
                            if window:
                                session.wait_until_absent(
                                    [window],
                                    10,
                                    "the closed score text window",
                                )
                        else:
                            session.inject_key(key)
                            # `InputUpdate` collapses a BIOS burst into one key
                            # (`SRC/INPUT.PAS:200-215`), so leave the game time
                            # to consume each movement before sending the next.
                            time.sleep(0.4)
                    # `ElementPlayerTick` shows the game-over message on the
                    # player's next tick after `#endgame` sets health to zero
                    # (`SRC/ELEMENTS.PAS:1340-1347`).
                    session.wait_for(
                        [gameover["message"]],
                        15,
                        "the game-over message",
                    )
                    time.sleep(0.4)
                    session.capture(out_dir, "gameover-a")
                    time.sleep(0.2)
                    session.capture(out_dir, "gameover-b")

                    # `GamePromptEndPlay` exits the play loop on Esc when
                    # health is zero (`SRC/ELEMENTS.PAS:1302-1313`).
                    # `HighScoresAdd` only prompts for a positive score
                    # (`SRC/EDITOR.PAS:1039-1067`). The CODERED routes score
                    # zero, so they record that the prompt is not applicable;
                    # the ENTRY fixture scores 500 and captures it.
                    session.inject_key("Esc")
                    name_entry_seen = False
                    deadline = time.time() + 8
                    while time.time() < deadline:
                        screen = session.screen()
                        if screen_contains(screen, gameover["name_entry"]):
                            name_entry_seen = True
                            break
                        if screen_contains(screen, "Pick a command:") or screen_contains(
                            screen, "High scores for"
                        ):
                            break
                        time.sleep(0.15)
                    if name_entry_seen:
                        time.sleep(0.4)
                        session.capture(out_dir, "nameentry-a")
                        time.sleep(0.2)
                        session.capture(out_dir, "nameentry-b")
                        result["nameentry_captured"] = True
                    else:
                        result["nameentry_captured"] = False
                        result["notes"].append(
                            "name entry not observed: the game-over score is not positive "
                            "or the prompt did not open"
                        )
                    result["gameover_trigger"] = " ".join(keys)
                    result["gameover_world"] = stem
                    if window:
                        result["gameover_window"] = window
                    play_ended = True
                except OracleError as error:
                    result["notes"].append(f"gameover capture failed: {error}")
        if play_ended:
            result["notes"].append(
                "gameover/nameentry route ended the play session; later play checkpoints skipped"
            )

        if "message" in checkpoint_groups(args) and not play_ended:
            if trigger is None:
                result["notes"].append("message checkpoint skipped: no trigger mapping")
            else:
                keys, needle = trigger
                try:
                    # The first key was sent for the board-b capture; send the
                    # rest of the sequence so the touch happens while playing.
                    for key in keys[1:]:
                        session.inject_key(key)
                        time.sleep(0.2)
                    play_keys.extend(keys[1:])
                    # The message timer keeps the text on row 24 for many ticks;
                    # capture quickly enough that a short message is still
                    # present in both frames (the timer color changes, but the
                    # Rust comparison normalizes it).
                    session.wait_for([needle], 10, f"the {needle!r} message")
                    time.sleep(0.2)
                    session.capture(out_dir, "message-a")
                    time.sleep(0.2)
                    session.capture(out_dir, "message-b")
                    result["message_trigger"] = " ".join(keys)
                except OracleError as error:
                    result["notes"].append(f"message capture failed: {error}")

        if "oop" in checkpoint_groups(args) and not play_ended:
            if oop_trigger is None:
                result["notes"].append("oop checkpoint skipped: no trigger mapping")
            else:
                keys, needle = oop_trigger
                try:
                    # A scroll opens its window inside the touch, so KTL2's
                    # board-b key already opened it. Objects queue TOUCH and run
                    # the label on their next tick; send the rest of the
                    # sequence and wait for the window.
                    if not screen_contains(session.screen(), needle):
                        for key in keys[1:]:
                            session.inject_key(key)
                            time.sleep(0.2)
                        play_keys.extend(keys[1:])
                        session.wait_for([needle], 12, f"the {needle!r} text window")
                    # The text-window reveal settles in ten 25 ms steps
                    # (`SRC/TXTWIND.PAS:116-122`); the window then blocks the
                    # gameplay loop, so the cells are stable.
                    time.sleep(0.8)
                    session.capture(out_dir, "oop-a")
                    time.sleep(0.5)
                    session.capture(out_dir, "oop-b")
                    result["oop_trigger"] = " ".join(keys)
                    # The text window blocks the gameplay loop
                    # (`SRC/TXTWIND.PAS:273`); close it so the later help/dark
                    # groups start from the play screen.
                    session.inject_key("Esc")
                    session.wait_until_absent(
                        [needle], 10, "the closed oop text window"
                    )
                    session.wait_for(["Health:"], 10, "the play screen after oop")
                except OracleError as error:
                    result["notes"].append(f"oop capture failed: {error}")

        if "help" in checkpoint_groups(args) and not play_ended:
            # `H` displays `GAME.HLP` only from the playing state
            # (`SRC/ELEMENTS.PAS:1447-1452`); the paused branch ignores it
            # (`SRC/GAME.PAS:1519-1568`). The board-b key may have unpaused
            # already; otherwise try the cardinal directions until the
            # `Pausing...` status clears, and skip worlds that never unpause.
            unpause_keys = unpause_play(session, [board_key])
            if unpause_keys is None:
                result["notes"].append("help checkpoint skipped: could not unpause")
            else:
                play_keys.extend(unpause_keys[1:])
                session.inject_key("H")
                try:
                    session.wait_for([HELP_TITLE], 15, "the GAME.HLP window")
                    # The file viewer is a blocking modal; the reveal settles in
                    # ten 25 ms steps (`SRC/TXTWIND.PAS:116-122`).
                    time.sleep(0.8)
                    session.capture(out_dir, "help-a")
                    time.sleep(0.5)
                    session.capture(out_dir, "help-b")
                    session.inject_key("Esc")
                    session.wait_until_absent(
                        [HELP_TITLE], 10, "the closed GAME.HLP window"
                    )
                    session.wait_for(["Health:"], 10, "the play screen after help")
                    time.sleep(0.5)
                    session.capture(out_dir, "help-closed-a")
                    time.sleep(0.5)
                    session.capture(out_dir, "help-closed-b")
                    result["help_unpause"] = " ".join(unpause_keys)
                except OracleError as error:
                    result["notes"].append(f"help capture failed: {error}")

        if "dark" in checkpoint_groups(args) and not play_ended:
            # No corpus world starts play on a dark board, so use the reference
            # debug prompt (`SRC/GAME.PAS:1354-1409`) to toggle `DARK` and grant
            # `TORCHES`. This exercises the same `BoardDrawTile` visibility
            # predicate (`SRC/GAME.PAS:371-376`), the `T` torch branch
            # (`SRC/ELEMENTS.PAS:1407-1430`), and the sidebar gauge
            # (`SRC/GAME.PAS:1119-1127`) as a world-authored dark board.
            # The player may already be unpaused by the message/oop/help groups;
            # `unpause_play` returns the keys sent for this group, and
            # `play_keys` carries every movement key since the paused start.
            unpause_keys = unpause_play(session, [board_key])
            if unpause_keys is None:
                result["notes"].append("dark checkpoint skipped: could not unpause")
            else:
                play_keys.extend(unpause_keys[1:])
                try:
                    type_debug_command(session, "DARK")
                    session.wait_for_dark(15, "the dark board")
                    time.sleep(0.5)
                    session.capture(out_dir, "dark-a")
                    time.sleep(0.4)
                    session.capture(out_dir, "dark-b")
                    type_debug_command(session, "TORCHES")
                    time.sleep(0.2)
                    session.inject_key("T")
                    session.wait_for_torch(10, "the lit torch gauge")
                    time.sleep(0.4)
                    session.capture(out_dir, "torch-a")
                    time.sleep(0.4)
                    session.capture(out_dir, "torch-b")
                    result["dark_unpause"] = " ".join(unpause_keys)
                    result["dark_keys"] = " ".join(play_keys)
                except OracleError as error:
                    result["notes"].append(f"dark capture failed: {error}")

        result["status"] = "ok"
    except DosLoadError as error:
        result["status"] = "dos-load-failed"
        result["error"] = str(error)
    except OracleError as error:
        text = str(error)
        if "Runtime error" in text:
            result["status"] = "dos-crash"
        elif "DOS Error:" in text or "Error #" in text:
            result["status"] = "dos-load-failed"
        else:
            result["status"] = "error"
        result["error"] = text
    except Exception as error:  # pragma: no cover - defensive
        result["status"] = "error"
        result["error"] = f"{type(error).__name__}: {error}"
    finally:
        session.stop()

    (out_dir / "meta.json").write_text(
        json.dumps(result, indent=2) + "\n", encoding="utf-8"
    )
    return result


def repeat_check(world_path: Path, args: argparse.Namespace, out_root: Path, run_root: Path, port: int) -> dict:
    """Runs one world twice and compares the cells that were static in both runs."""
    stem = world_path.stem.upper()
    results = []
    for index in (1, 2):
        result = run_world(
            world_path,
            args,
            out_root / f"repeat-{index}",
            run_root / f"repeat-{index}",
            port,
        )
        results.append(result)

    report: dict = {
        "world": world_path.name,
        "runs": results,
        "static_cells": 0,
        "mismatched_static_cells": 0,
        "repeatable": True,
    }
    first_dir = out_root / "repeat-1" / stem
    second_dir = out_root / "repeat-2" / stem
    for checkpoint in (
        "title",
        "board",
        "pause",
        "gameover",
        "nameentry",
        "about",
        "help",
        "help-closed",
        "oop",
        "dark",
        "torch",
        "world-picker",
        "saved-picker",
        "highscores",
        "editor-main",
    ):
        first_a_path = first_dir / f"{checkpoint}-a.bin"
        first_b_path = first_dir / f"{checkpoint}-b.bin"
        second_a_path = second_dir / f"{checkpoint}-a.bin"
        second_b_path = second_dir / f"{checkpoint}-b.bin"
        if not all(
            path.is_file()
            for path in (first_a_path, first_b_path, second_a_path, second_b_path)
        ):
            continue
        first_a = first_a_path.read_bytes()
        first_b = first_b_path.read_bytes()
        second_a = second_a_path.read_bytes()
        second_b = second_b_path.read_bytes()
        for index in range(0, len(first_a), 2):
            # The reference title loop ticks board 0 (`DIV-065`); the DOS timer
            # seed moves its monsters between runs. Compare only the title
            # sidebar, which is deterministic.
            if checkpoint == "title" and (index // 2) % 80 < 60:
                continue
            # The About and help windows overlay the play/title screen. Compare
            # only the reference text-window region (rows 3..21, columns 5..58;
            # `SRC/TXTWIND.PAS:108-210`), not the cells behind it. The closed
            # help capture is compared on the same region by the Rust harness.
            # The title pickers and high-score window are the same kind of
            # blocking modal, so their repeat check uses the same region.
            # The pause, game-over, and name-entry captures compare only the
            # message row and the sidebar; the paused player glyph blinks
            # (`DIV-117`) and the name-entry popup is an accepted layout
            # difference (`DIV-040`).
            if checkpoint in ("pause", "gameover", "nameentry"):
                row, column = divmod(index // 2, 80)
                if column < 60 and row != 24:
                    continue
            if checkpoint in (
                "about",
                "help",
                "help-closed",
                "oop",
                "world-picker",
                "saved-picker",
                "highscores",
            ):
                row, column = divmod(index // 2, 80)
                if not (3 <= row <= 21 and 5 <= column <= 58):
                    continue
            if checkpoint == "editor-main":
                # The editor cursor blinks at `(cursorX - 1, cursorY - 1)`
                # (`SRC/EDITOR.PAS:650-660`); the rest of the editor screen is
                # static for this checkpoint.
                row, column = divmod(index // 2, 80)
                if (row, column) == (11, 29):
                    continue
            first_static = first_a[index : index + 2] == first_b[index : index + 2]
            second_static = second_a[index : index + 2] == second_b[index : index + 2]
            if not (first_static and second_static):
                continue
            report["static_cells"] += 1
            if first_a[index : index + 2] != second_a[index : index + 2]:
                report["mismatched_static_cells"] += 1
    report["repeatable"] = report["mismatched_static_cells"] == 0
    (out_root / stem / "repeat.json").parent.mkdir(parents=True, exist_ok=True)
    (out_root / stem / "repeat.json").write_text(
        json.dumps(report, indent=2) + "\n", encoding="utf-8"
    )
    return report


def checkpoint_groups(args: argparse.Namespace) -> set[str]:
    """The checkpoint groups requested for each world.

    ``title-board`` is the Phase 2 baseline. ``pause`` captures the paused play
    screen before the board-b unpause. ``gameover``/``nameentry`` walk a
    per-world route that runs ``#endgame``, captures the game-over message,
    presses Esc, and captures the name-entry prompt when the score is positive.
    ``about`` captures the title About text window before
    it is dismissed; the window content comes from ``ABOUT.HLP`` in ``ZZT.DAT``
    and is world-independent. ``pickers`` captures
    the ``W`` world picker, ``R`` saved-game picker, and ``H`` high-score window
    from a controlled run directory with a fixed world set, a saved game, and a
    deterministic ``.HI`` table. ``message`` captures the bottom-row message
    after a per-world trigger. ``help`` unpauses the play screen, opens
    ``GAME.HLP`` with ``H``, captures the file viewer, and captures the play
    screen again after ``Esc``. ``oop`` drives a per-world scroll/object trigger
    and captures the open text window. ``dark`` unpauses, toggles the board dark
    through the reference debug prompt, captures the hidden board, grants
    torches, lights one with ``T``, and captures the lit board and sidebar gauge.
    ``editor`` enters the reference editor from the monitor and captures the
    main editor screen; the editor screen matrix expands this group.
    """
    return {name.strip() for name in args.checkpoints.split(",") if name.strip()}


def selected_worlds(args: argparse.Namespace) -> list[Path]:
    if args.worlds:
        names = [name.strip() for name in args.worlds.split(",") if name.strip()]
        available = {
            path.stem.lower(): path
            for path in args.worlds_dir.iterdir()
            if path.is_file() and path.suffix.lower() == ".zzt"
        }
        worlds = []
        for name in names:
            stem = name[:-4] if name.lower().endswith(".zzt") else name
            candidate = available.get(stem.lower())
            if candidate is None:
                raise OracleError(f"world not found: {name}")
            worlds.append(candidate)
        return worlds

    if args.pilot:
        return [
            args.worlds_dir / "DEMO.ZZT",
            args.worlds_dir / "TOWN.ZZT",
        ]

    worlds = sorted(
        path
        for path in args.worlds_dir.iterdir()
        if path.is_file() and path.suffix.lower() == ".zzt"
    )
    return worlds


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dosbox", type=Path, default=Path(os.environ.get("DOSBOX_X", DEFAULT_DOSBOX)))
    parser.add_argument("--zzt-dir", type=Path, default=Path(os.environ.get("ZZT_DOS_DIR", DEFAULT_ZZT_DIR)))
    parser.add_argument("--worlds-dir", type=Path, default=DEFAULT_WORLDS_DIR)
    parser.add_argument("--out", type=Path, default=DEFAULT_OUT_DIR)
    parser.add_argument("--run-root", type=Path, default=DEFAULT_RUN_ROOT)
    parser.add_argument("--config-template", type=Path, default=CONFIG_TEMPLATE)
    parser.add_argument("--port", type=int, default=DEFAULT_PORT)
    parser.add_argument("--timeout", type=float, default=120.0)
    parser.add_argument("--pilot", action="store_true", help="run DEMO and TOWN")
    parser.add_argument("--repeat", action="store_true", help="run the pilot twice and compare static cells")
    parser.add_argument(
        "--checkpoints",
        default="title-board",
        help="comma-separated checkpoint groups: title-board, pause, gameover, nameentry, about, pickers, message, help, oop, dark, editor",
    )
    parser.add_argument("--worlds", default="", help="comma-separated world names")
    parser.add_argument("--limit", type=int, default=0, help="capture at most N worlds")
    args = parser.parse_args()

    groups = checkpoint_groups(args)
    if "editor" in groups and (groups & PLAY_GROUPS or "pickers" in groups):
        print(
            "DOS oracle: editor checkpoints must be run separately from play/picker groups",
            file=sys.stderr,
        )
        return 2

    if not args.dosbox.is_file():
        print(f"DOS oracle: DOSBox-X not found at {args.dosbox}", file=sys.stderr)
        print("Set DOSBOX_X or pass --dosbox.", file=sys.stderr)
        return 2
    if not (args.zzt_dir / "ZZT.EXE").is_file():
        print(f"DOS oracle: ZZT.EXE not found under {args.zzt_dir}", file=sys.stderr)
        print("Set ZZT_DOS_DIR or pass --zzt-dir.", file=sys.stderr)
        return 2
    if not args.worlds_dir.is_dir():
        print(f"DOS oracle: worlds directory not found: {args.worlds_dir}", file=sys.stderr)
        return 2

    worlds = selected_worlds(args)
    if args.limit:
        worlds = worlds[: args.limit]
    if not worlds:
        print("DOS oracle: no worlds selected", file=sys.stderr)
        return 2

    args.out.mkdir(parents=True, exist_ok=True)
    args.run_root.mkdir(parents=True, exist_ok=True)

    failures = 0
    for index, world in enumerate(worlds):
        if not world.is_file():
            print(f"DOS oracle: missing world {world}", file=sys.stderr)
            failures += 1
            continue
        port = args.port + (index % 50)
        if args.repeat:
            report = repeat_check(world, args, args.out, args.run_root, port)
            print(
                f"{world.name}: repeatable={report['repeatable']} "
                f"static={report['static_cells']} "
                f"mismatched={report['mismatched_static_cells']}"
            )
            if not report["repeatable"]:
                failures += 1
            continue

        print(f"DOS oracle: capturing {world.name}...", flush=True)
        result = run_world(world, args, args.out, args.run_root, port)
        if result["status"] == "ok":
            print(
                f"  ok startup_tick={result['startup_tick']} "
                f"out={args.out / world.stem.upper()}",
                flush=True,
            )
        else:
            failures += 1
            print(f"  {result['status']}: {result.get('error', 'unknown')}", flush=True)

    print(f"DOS oracle: {len(worlds)} world(s), {failures} failure(s)")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
