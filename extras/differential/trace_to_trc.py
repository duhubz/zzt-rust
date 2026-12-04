#!/usr/bin/env python3
"""Convert a committed JSON trace into the line format read by `oracle.pas`."""

from __future__ import annotations

import argparse
import json
from pathlib import Path


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("trace", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()

    trace = json.loads(args.trace.read_text(encoding="utf-8"))
    lines = [
        f"world {trace['world']}",
        f"board {trace['board']}",
        f"seed {trace['seed']}",
        f"tick {trace.get('tick', 0)}",
        f"speed {trace.get('speed', 4)}",
    ]
    player = trace.get("player")
    if player:
        lines.append(f"player {player[0]} {player[1]}")
    for event in trace.get("events", []):
        lines.append(f"event {event['tick']} {event['key']}")
    for checkpoint in trace.get("checkpoints", []):
        tokens = list(checkpoint.get("regions", []))
        if checkpoint.get("state"):
            tokens.append("state")
        lines.append(f"checkpoint {checkpoint['tick']} {' '.join(tokens)}".rstrip())

    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text("\n".join(lines) + "\n", encoding="ascii")
    print(f"wrote {args.output}")


if __name__ == "__main__":
    main()
