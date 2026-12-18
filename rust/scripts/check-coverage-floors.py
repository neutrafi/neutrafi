#!/usr/bin/env python3
"""Fail when an area's line coverage drops below its ratchet floor.

Usage: python3 -I rust/scripts/check-coverage-floors.py <area> <summary.json>

The floors live in coverage-floors.json at the repository root. The summary
is either `cargo llvm-cov report --json --summary-only` (Rust) or the
`coverage-summary.json` written by Vitest and Jest (istanbul json-summary).
"""

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FLOORS_FILE = ROOT / "coverage-floors.json"


def line_percent(summary: dict) -> float:
    # llvm-cov: {"data": [{"totals": {"lines": {"percent": ...}}}]}
    if "data" in summary:
        return float(summary["data"][0]["totals"]["lines"]["percent"])
    # istanbul json-summary (Vitest, Jest): {"total": {"lines": {"pct": ...}}}
    return float(summary["total"]["lines"]["pct"])


def main(argv: list[str]) -> int:
    if len(argv) != 3:
        print(__doc__, file=sys.stderr)
        return 2
    area, summary_path = argv[1], Path(argv[2])

    config = json.loads(FLOORS_FILE.read_text(encoding="utf-8"))
    floors = config["floors"]
    if area not in floors:
        print(f"no floor set for area '{area}' in {FLOORS_FILE.name}", file=sys.stderr)
        return 2

    measured = line_percent(json.loads(summary_path.read_text(encoding="utf-8")))
    floor = floors[area]
    goal = config["goal"]
    status = "ok" if measured >= floor else "FAIL"
    print(
        f"coverage {area}: lines {measured:.2f}% | floor {floor}% | "
        f"goal {goal}% | {status}"
    )
    if measured < floor:
        print(
            f"{area} line coverage fell below its floor; add tests or, if the "
            f"drop is intended, explain it in the pull request before lowering "
            f"the floor in {FLOORS_FILE.name}.",
            file=sys.stderr,
        )
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
