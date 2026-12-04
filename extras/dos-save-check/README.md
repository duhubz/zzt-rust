# Real-DOS save check

This is a lightweight way to confirm a finding against the original `ZZT.EXE`.
It runs a world in real ZZT 3.2 under plain DOSBox, plays a short key script,
saves the game, replays the same script through the port, and diffs the two
saved games field by field.

It does not need DOSBox-X, the debugger bridge, or the Free Pascal oracle in
`extras/differential/`. Use it to label a result RUNTIME-CONFIRMED: the
behaviour came from the real executable, not from reading the reference
source.

## Setup (Linux)

```sh
sudo apt-get install dosbox xvfb xdotool imagemagick unzip curl
extras/dos-save-check/setup.sh
```

`setup.sh` downloads freeware ZZT 3.2 from the Museum of ZZT
(`https://museumofzzt.com/zgames/z/zzt.zip`) into `work/zzt/`. It then checks
the `ZZT.EXE` sha256
(`6a7f8d7f60f33f43ca4b008c02ae436cb4025da259b5c73947580f6ddf06fadb`, the May
1992 3.2 build). `work/` is gitignored, and nothing from the download is
committed.

## Run

```sh
cargo run --example make_n1_world        # writes work/N1.ZZT
extras/dos-save-check/check.sh extras/dos-save-check/work/N1.ZZT \
    extras/dos-save-check/keys/n1-kill.keys n1kill
```

`check.sh` runs the following steps:

1. `run-dos.sh` starts Xvfb, unless a display is already up, and DOSBox with
   the world.
2. It answers the Game Configuration prompts (K, C), closes About, and presses
   P. Play starts paused.
3. It plays the script, screenshots each `wait` into `work/shots/`, and saves
   to `work/zzt/NAME.SAV`.
4. `cargo run --example dos_save_check -- port ...` replays the same script
   through the port's title `P` path and writes `work/NAME-port.SAV`.
5. `dos_save_check diff` compares the world info, the current board's info,
   every stat field, and every tile. It ignores `data_pointer`, which is a DOS
   heap address. The exit status is 0 when the saves match and 1 when they
   differ.

The two sides can also be run separately:

- `run-dos.sh WORLD SCRIPT NAME`
- `dos_save_check port WORLD SCRIPT OUT`
- `dos_save_check diff A B`
- `dos_save_check show FILE`

## Key scripts

```text
# comment
key Right       # one key; xdotool names: Right Left Up Down Return Escape space, or one character
wait 15 400     # DOS sleeps 15 s; the port runs 400 cycles
```

DOS waits 0.8 s after each key. The port sends each key to the open text
window or to `apply_play_key`, then runs one cycle unless play is frozen.

## Limits

- **Timing.** DOS runs in real time at `cycles=fixed 3000`, so the number of
  cycles DOS runs does not exactly match the port's cycle counts. Only use
  scripts whose result settles: something frozen, at a wall, or ended. The
  N1 scripts are built that way.
- **Randomness.** `RandSeed` is not pinned on either side. Avoid worlds whose
  result depends on `Random`.
- **What the diff covers.** It reads the save only, not the screen, sound, or
  other boards. The screenshots are for a human check.
- **Save timing.** The DOS save happens in a paused frame after the script.
  Keep the script's last step a `wait`.

## Included scripts

The N1 world is the exact `tests/round1_quirks.rs` fixture (see
`examples/make_n1_world.rs`).

| Script | DOS result (2026-12-02) |
|---|---|
| `keys/n1-kill.keys` | The walker ends at (20,6) with `DataPos` -1 and StepX 0. 0 differences against the port. |
| `keys/n1-ctrl.keys` | The walker walks to (60,6). 0 differences against the port. |

This world also exercises the title `P` `BoardChange` reset. The fixture
stores element 2 under stat 0, and DOS turns it into a player tile before play
(ADR 0065 amendment).

The B5 world (`examples/make_b5_world.rs`) has three objects that reach a bad
direction through `/baddir\r`, `?baddir\r`, and `/baddir` at the end of the
data.

| Script | DOS result (2026-12-02) |
|---|---|
| `keys/b5-prefixes.keys` | `DataPos` 0 for `/baddir\r` (the pass rewinds and the line errors again every tick), -1 for `?baddir\r`, and -1 for an end-of-data `/baddir`. 0 differences against the port. |

The VAL world (`examples/make_val_world.rs`) probes Turbo Pascal `Val`
truncation (DIV-123).

| Script | DOS result (2026-12-02) |
|---|---|
| `keys/val-probe.keys` | `#GIVE` with `65537`/`70000`/`65538`/`12345678` yields gems 1, ammo 4464, score 2, health 25010. 0 differences against the port. |

The CHG world (`examples/make_change_world.rs`) probes `#change` with a bad
second tile (item 5).

| Script | DOS result (2026-12-02) |
|---|---|
| `keys/change-probe.keys` | `#change water solid` (no water) leaves `argTile2 = solid`; the next `#change empty notatile` turns every empty tile solid. 0 differences against the port. |
