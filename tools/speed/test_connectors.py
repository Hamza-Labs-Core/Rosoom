#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""The verdict on times that a run of speed-connectors printed."""
import unittest

from count import collected
from connectors import counts, moved_alike, rounds, verdict


DRAG, EVERY, SAVE = "PR42 drag_conn100", "LINKED moveall10", "PR42[500] save_ms"
MORE = counts("".join(f"INSTRUCTIONS main {a} 1000\nINSTRUCTIONS branch {a} 1021\n" for a in (DRAG, EVERY, SAVE)))


def report(*runs, instructions=MORE):
    text = ""
    for number, (drag, every, save) in enumerate(runs):
        text += (f"== {number // 2 + 1} tree\n"
                 f"test large_drawing ... SPEED_PR42: drag_conn100={drag}\n"
                 f"SPEED_LINKED: moveall10={every}\nSAVE_PR42[500]: save_ms={save}\n")
    return verdict(rounds(text), instructions)


def times(*runs, **more):
    return report(*runs, **more)[1]


class Verdict(unittest.TestCase):
    def test_slower_in_every_round(self):
        # What the first version of locked shapes took.
        slow = times((1.15, 158.99, 3.86), (4.38, 485.53, 3.86), (1.15, 158.32, 3.80), (4.39, 486.04, 3.89))
        self.assertEqual(slow, ["PR42 drag_conn100", "LINKED moveall10"])

    def test_one_slow_moment(self):
        self.assertEqual(times((1.15, 159, 3.8), (1.9, 190, 5), (1.15, 158, 3.8), (1.16, 160, 3.9)), [])

    def test_moves_have_less_room_than_the_rest(self):
        self.assertEqual(times(*[(5, 100, 100), (5, 107, 107)] * 2), ["LINKED moveall10"])

    def test_slower_by_the_clock_alone(self):
        runs = [(0.19, 9.33, 3.15), (0.51, 10.68, 3.62)] * 2
        self.assertEqual(times(*runs), [DRAG, EVERY, SAVE])
        # One of them takes more instructions, the others just not.
        found = {DRAG: (1000, 1020), EVERY: (1000, 1021), SAVE: (1000, 900)}
        lines, slow, timed = report(*runs, instructions=found)
        self.assertEqual(slow, [EVERY])
        self.assertEqual(timed, [DRAG, SAVE])
        self.assertIn(f"| {DRAG} | 0.19, 0.51; 0.19, 0.51 | +5% | 1,000 | 1,020 | +2.00% | +2% |", lines)

    def test_more_instructions_in_the_same_time(self):
        found = {action: (1000, 2000) for action in (DRAG, EVERY, SAVE)}
        self.assertEqual(times(*[(5, 100, 100)] * 4, instructions=found), [])

    def test_an_action_that_was_not_counted(self):
        for found in ({}, {DRAG: (1, 1), EVERY: (1, 1)}):
            with self.assertRaises(ValueError):
                times(*[(5, 100, 100)] * 4, instructions=found)
        with self.assertRaises(KeyError):
            counts(f"INSTRUCTIONS main {DRAG} 1000\n")

    def test_what_callgrind_says(self):
        self.assertEqual(collected("==8== Events    : Ir\n==8== Collected : 7247606\n==8==\n"), 7247606)
        # The function it looks for was not there, or was never entered.
        for output in ("==8== Collected : 0\n", ""):
            with self.assertRaises(ValueError):
                collected(output)

    def test_other_places_are_named(self):
        self.assertIn(": the same as", moved_alike("MOVED_A: 1f\nMOVED_A: 1f\n")[0])
        self.assertIn("NOT", moved_alike("MOVED_A: 1f\nMOVED_A: 2f\n")[0])

    def test_nothing_measured(self):
        for text in ("", "== 1 main\n== 1 tree\n== 2 main\n== 2 tree\n"):
            with self.assertRaises(ValueError):
                rounds(text)


if __name__ == "__main__":
    unittest.main()
