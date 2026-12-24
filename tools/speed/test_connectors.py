#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""The verdict on times that a run of speed-connectors printed."""
import unittest

from connectors import moved_alike, rounds, verdict


def times(*runs):
    text = ""
    for number, (drag, every, save) in enumerate(runs):
        text += (f"== {number // 2 + 1} tree\n"
                 f"test large_drawing ... SPEED_PR42: drag_conn100={drag}\n"
                 f"SPEED_LINKED: moveall10={every}\nSAVE_PR42[500]: save_ms={save}\n")
    return verdict(rounds(text))[1]


class Verdict(unittest.TestCase):
    def test_slower_in_every_round(self):
        # What the first version of locked shapes took.
        slow = times((1.15, 158.99, 3.86), (4.38, 485.53, 3.86), (1.15, 158.32, 3.80), (4.39, 486.04, 3.89))
        self.assertEqual(slow, ["PR42 drag_conn100", "LINKED moveall10"])

    def test_one_slow_moment(self):
        self.assertEqual(times((1.15, 159, 3.8), (1.9, 190, 5), (1.15, 158, 3.8), (1.16, 160, 3.9)), [])

    def test_moves_have_less_room_than_the_rest(self):
        self.assertEqual(times(*[(5, 100, 100), (5, 107, 107)] * 2), ["LINKED moveall10"])

    def test_other_places_are_named(self):
        self.assertIn(": the same as", moved_alike("MOVED_A: 1f\nMOVED_A: 1f\n")[0])
        self.assertIn("NOT", moved_alike("MOVED_A: 1f\nMOVED_A: 2f\n")[0])

    def test_nothing_measured(self):
        for text in ("", "== 1 main\n== 1 tree\n== 2 main\n== 2 tree\n"):
            with self.assertRaises(ValueError):
                rounds(text)


if __name__ == "__main__":
    unittest.main()
