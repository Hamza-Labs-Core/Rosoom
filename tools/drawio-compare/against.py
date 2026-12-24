#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Compare the scores of a branch with those of main. Fails when one is lower."""
import json
import sys

# Scores are rounded and text is anti-aliased, so allow for noise.
TOLERANCE = 0.05


def load(path):
    with open(path, encoding="utf-8") as f:
        scores = json.load(f)
    return {d["name"]: d for d in scores["diagrams"]}, scores.get("measure")


def main():
    (before, one), (after, other) = load(sys.argv[1]), load(sys.argv[2])
    if one != other:
        print(f"Not measured alike: {one} and {other}", file=sys.stderr)
        return 1
    lower = []
    print("\n### Against main\n\n| Diagram | main | branch |\n|---|---|---|")
    for name, old in sorted(before.items()):
        a, b = old.get("overall"), after.get(name, {}).get("overall")
        if a is None:
            continue
        print(f"| {name} | {a:.2f} | {'missing' if b is None else format(b, '.2f')} |")
        if b is None or b < a - TOLERANCE:
            lower.append(f"{name}: {a:.2f} -> {b}")
    if lower:
        print("Lower than main:\n" + "\n".join(lower), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
