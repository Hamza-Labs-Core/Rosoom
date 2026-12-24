#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Compare the times that speed-connectors printed: connectors.py TIMES COUNTS.

Each round has the times of main and then those of the branch, on one computer.
An action is too slow when every round says so: one slow moment of the computer
is in one round only. The limits are those of compare.py.

Where the compiler puts the code also changes the time, in every round. So the
action has to take more instructions as well, which count.py counted. The report
names an action that only the clock calls slow.
"""
import re
import sys

from compare import limit

# Moving goes by these names in the test.
MOVES = ("move", "drag")
# How many more instructions an action may take.
MORE = 1.02


def rounds(text):
    """The times of each run, in the order they were taken."""
    found = []
    for line in text.splitlines():
        if line.startswith("== "):
            found.append({})
        group = re.search(r"(?:SPEED|SAVE)_(\S+):", line)
        if group and found:
            for action, time in re.findall(r"(\w+)=([\d.]+)", line[group.end():]):
                found[-1][f"{group[1]} {action}"] = float(time)
    if len(found) < 4 or len(found) % 2 or not found[0]:
        raise ValueError(f"{len(found)} runs")
    if any(run.keys() != found[0].keys() for run in found):
        raise ValueError("the runs have different actions")
    return list(zip(found[::2], found[1::2]))


def counts(text):
    """The instructions of each action, on main and on the branch."""
    found = {}
    for tree, action, count in re.findall(r"^INSTRUCTIONS (main|branch) (.+) (\d+)$", text, re.M):
        found.setdefault(action, {})[tree] = int(count)
    return {action: (both["main"], both["branch"]) for action, both in found.items()}


def moved_alike(text):
    """Whether the shapes and connectors ended up in the same places in every run.

    A branch may change that on purpose, so it is said and does not fail."""
    found = {}
    for name, result in re.findall(r"MOVED_(\w+): (\w+)", text):
        found.setdefault(name, []).append(result)
    return [f"Moved shapes and connectors, {name}: "
            f"{'the same as on main' if len(set(results)) == 1 else 'NOT the same as on main'} "
            f"({len(results)} runs)" for name, results in found.items()]


def allowed(action):
    return limit("move" if action.split()[-1].startswith(MOVES) else action)


def verdict(pairs, instructions):
    """The report lines, the actions that got too slow, and those that only the
    clock calls slow."""
    if instructions.keys() != pairs[0][0].keys():
        raise ValueError(f"times of {sorted(pairs[0][0])}, but instructions of {sorted(instructions)}")
    lines = ["| Action | main, branch (ms), each round | Limit | Instructions, main | branch | Change | Limit |",
             "| --- | --- | --- | --- | --- | --- | --- |"]
    slow, timed = [], []
    for action in pairs[0][0]:
        times = [(base[action], new[action]) for base, new in pairs]
        shown = "; ".join(f"{a:.2f}, {b:.2f}" for a, b in times)
        main, branch = instructions[action]
        lines.append(f"| {action} | {shown} | {(allowed(action) - 1) * 100:+.0f}% "
                     f"| {main:,} | {branch:,} | {(branch / main - 1) * 100:+.2f}% | {(MORE - 1) * 100:+.0f}% |")
        # A tenth of a millisecond is below what the clock can tell.
        if all(b > a * allowed(action) + 0.1 for a, b in times):
            (slow if branch > main * MORE else timed).append(action)
    return lines, slow, timed


def main():
    with open(sys.argv[1], encoding="utf-8") as f:
        text = f.read()
    with open(sys.argv[2], encoding="utf-8") as f:
        instructions = counts(f.read())
    lines, slow, timed = verdict(rounds(text), instructions)
    print("\n".join([*lines, "", *moved_alike(text)]))
    if timed:
        print("\nSlower by the clock, not by instructions: " + ", ".join(timed))
    if slow:
        sys.exit("Slower than allowed: " + ", ".join(slow))


if __name__ == "__main__":
    main()
