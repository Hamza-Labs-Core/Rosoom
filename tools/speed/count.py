#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Count the instructions of each timed action: count.py TIMES MAIN BRANCH OUT.

MAIN and BRANCH are the two builds of the speed test. TIMES is what they
printed, which names the actions. callgrind counts only what happens inside the
action, not the opening of the drawing before it, so 2% means 2% of the action.
"""
import os
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

from connectors import rounds


def collected(output):
    """The instructions that callgrind counted."""
    found = re.search(r"Collected *: *(\d+)", output)
    if not found or int(found[1]) == 0:
        raise ValueError("nothing was counted")
    return int(found[1])


def count(program, action, out):
    run = subprocess.run(
        ["valgrind", "--tool=callgrind", "--toggle-collect=*only_this_action*",
         f"--callgrind-out-file={out}", program,
         "--ignored", "--nocapture", "--test-threads=1", "--exact", "large_drawing"],
        env={**os.environ, "ROSOOM_ONLY": action}, capture_output=True, text=True, timeout=600)
    if run.returncode:
        raise ValueError(f"{program}, {action}: failed\n{run.stdout}\n{run.stderr}")
    try:
        return collected(run.stderr)
    except ValueError as error:
        raise ValueError(f"{program}, {action}: {error}\n{run.stderr}") from error


def main():
    times, base, new, out = sys.argv[1:]
    with open(times, encoding="utf-8") as f:
        actions = list(rounds(f.read())[0][0])
    jobs = [(tree, program, action) for action in actions for tree, program in (("main", base), ("branch", new))]
    # Other work on the computer does not change a count.
    with ThreadPoolExecutor(os.cpu_count()) as pool:
        found = pool.map(lambda job: count(job[1][1], job[1][2], f"{out}.{job[0]}.callgrind"), enumerate(jobs))
        lines = [f"INSTRUCTIONS {tree} {action} {number}\n" for (tree, _, action), number in zip(jobs, found)]
    with open(out, "w", encoding="utf-8") as f:
        f.writelines(lines)


if __name__ == "__main__":
    main()
