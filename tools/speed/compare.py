#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Compare the speed test of two builds: compare.py BASE_PROGRAM NEW_PROGRAM.

The programs run in turn on one computer, so both meet the same noise, and the
best time of each action counts. Moving may not get slower; 5% covers what the
clock cannot tell apart. Everything else may take up to 10% longer. Actions with
"report" in front are only shown.
"""
import subprocess
import sys

ROUNDS = 7


def limit(action):
    if action.startswith("report"):
        return None
    return 1.05 if action.startswith("move") else 1.10


def verdict(base, new):
    """The report lines, and the actions that got too slow."""
    if not base or base.keys() != new.keys():
        raise ValueError(f"different actions: {sorted(base)} and {sorted(new)}")
    lines = ["| Action | Before (ms) | After (ms) | Change | Limit |", "| --- | --- | --- | --- | --- |"]
    slow = []
    for action, before in base.items():
        after = new[action]
        most = limit(action)
        if most is None:
            lines.append(f"| {action.removeprefix('report-')} | {before:.2f} | {after:.2f} | | none |")
            continue
        lines.append(f"| {action} | {before:.2f} | {after:.2f} | {(after / before - 1) * 100:+.1f}% "
                     f"| {(most - 1) * 100:+.0f}% |")
        # A tenth of a millisecond is below what the clock can tell.
        if after > before * most + 0.1:
            slow.append(action)
    return lines, slow


def measure(program):
    run = subprocess.run([program, "--ignored", "--nocapture", "--test-threads=1"],
                         capture_output=True, text=True, timeout=300)
    if run.returncode:
        sys.exit(f"{program} failed\n{run.stdout}\n{run.stderr}")
    # The first line can follow "test ... " on the same line.
    found = (line[line.index("speed "):].split() for line in run.stdout.splitlines() if "speed " in line)
    return {words[1]: float(words[2]) for words in found}


def main():
    times = [{}, {}]
    for number in range(ROUNDS):
        for side in ((0, 1) if number % 2 == 0 else (1, 0)):
            for action, time in measure(sys.argv[1 + side]).items():
                times[side][action] = min(time, times[side].get(action, time))
    lines, slow = verdict(*times)
    print("\n".join(lines))
    if slow:
        sys.exit("Slower than allowed: " + ", ".join(slow))


if __name__ == "__main__":
    main()
