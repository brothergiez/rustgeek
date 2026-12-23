#!/usr/bin/env python3
"""Fails when a Criterion benchmark got much slower than its baseline.

Run after `cargo bench ... -- --baseline-lenient NAME`, which records the change
of every benchmark that has the baseline:

    scripts/bench-regressions.py [target/criterion] [--threshold 0.5]
"""

import argparse
import json
import pathlib
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("directory", nargs="?", default="target/criterion")
    # Shared CI machines vary a lot; this catches real regressions only.
    parser.add_argument("--threshold", type=float, default=0.5)
    args = parser.parse_args()

    root = pathlib.Path(args.directory)
    regressions = []
    compared = 0
    for path in sorted(root.glob("**/change/estimates.json")):
        change = json.loads(path.read_text())["median"]["point_estimate"]
        name = str(path.parent.parent.relative_to(root))
        compared += 1
        print(f"{change:+8.1%}  {name}")
        if change > args.threshold:
            regressions.append(name)

    if not compared:
        print("no benchmarks to compare")
    if regressions:
        print(f"slower by more than {args.threshold:.0%}: {', '.join(regressions)}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
