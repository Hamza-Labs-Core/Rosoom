#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Unit tests for the Rosoom vs draw.io comparison and scoring harness."""

from __future__ import annotations

import base64
import sys
import unittest
import urllib.parse
import zlib
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compare  # noqa: E402


def _make_scene(
    rect_color=(218, 232, 252),
    border_color=(108, 142, 191),
    line_y=80,
    text_pos=(50, 72),
    text_style="a",
    shift=(0, 0),
):
    """Synthesize (full, notext, lines) RGB arrays for deterministic tests."""
    sx, sy = shift
    w, h = 260, 160
    notext = Image.new("RGB", (w, h), (255, 255, 255))
    dn = ImageDraw.Draw(notext)
    dn.rectangle([20 + sx, 40 + sy, 100 + sx, 120 + sy], fill=rect_color, outline=border_color, width=2)
    dn.rectangle([160 + sx, 40 + sy, 240 + sx, 120 + sy], fill=rect_color, outline=border_color, width=2)
    dn.line([100 + sx, line_y + sy, 160 + sx, line_y + sy], fill=(30, 41, 59), width=2)

    lines = Image.new("RGB", (w, h), (255, 255, 255))
    dl = ImageDraw.Draw(lines)
    dl.line([100 + sx, line_y + sy, 160 + sx, line_y + sy], fill=(30, 41, 59), width=2)

    full = notext.copy()
    df = ImageDraw.Draw(full)
    tx, ty = text_pos[0] + sx, text_pos[1] + sy
    # Draw two different synthetic glyph shapes (simulating different fonts) at the same position.
    if text_style == "a":
        for i in range(4):
            df.rectangle([tx + i * 7, ty, tx + i * 7 + 4, ty + 10], fill=(15, 23, 42))
    elif text_style == "b":
        for i in range(4):
            df.ellipse([tx + i * 7 + 1, ty + 1, tx + i * 7 + 5, ty + 9], outline=(15, 23, 42), width=2)

    return np.asarray(full), np.asarray(notext), np.asarray(lines)


class CompareTests(unittest.TestCase):
    def test_identical_scores_100(self) -> None:
        full, notext, lines = _make_scene()
        metrics, overlay = compare.score_pair(full, notext, full, notext, lines, lines)
        self.assertEqual(metrics["overall"], 100.0)
        self.assertEqual(metrics["shape_edges"], 100.0)
        self.assertEqual(metrics["line_paths"], 100.0)
        self.assertEqual(metrics["text_position"], 100.0)
        self.assertEqual(metrics["colour"], 100.0)
        self.assertEqual(overlay.shape, full.shape)

    def test_alignment_recovers_small_shift(self) -> None:
        df, dnt, dl = _make_scene(shift=(0, 0))
        rf, rnt, rl = _make_scene(shift=(5, -4))
        metrics, _ = compare.score_pair(rf, rnt, df, dnt, rl, dl)
        self.assertEqual(metrics["shift"], [-5, 4])
        self.assertGreaterEqual(metrics["overall"], 99.0)

    def test_different_font_glyphs_same_position_score_high(self) -> None:
        df, dnt, dl = _make_scene(text_style="a")
        rf, rnt, rl = _make_scene(text_style="b")
        metrics, _ = compare.score_pair(rf, rnt, df, dnt, rl, dl)
        self.assertGreaterEqual(metrics["text_position"], 95.0)
        self.assertEqual(metrics["shape_edges"], 100.0)

    def test_displaced_text_lowers_text_position_only(self) -> None:
        df, dnt, dl = _make_scene(text_pos=(50, 72))
        rf, rnt, rl = _make_scene(text_pos=(175, 130))
        metrics, _ = compare.score_pair(rf, rnt, df, dnt, rl, dl)
        self.assertLess(metrics["text_position"], 20.0)
        self.assertEqual(metrics["shape_edges"], 100.0)
        self.assertEqual(metrics["line_paths"], 100.0)

    def test_shifted_connector_lowers_line_paths(self) -> None:
        df, dnt, dl = _make_scene(line_y=80)
        rf, rnt, rl = _make_scene(line_y=115)
        metrics, _ = compare.score_pair(rf, rnt, df, dnt, rl, dl)
        self.assertLess(metrics["line_paths"], 20.0)
        self.assertGreater(metrics["shape_edges"], 90.0)

    def test_wrong_fill_colour_lowers_colour_score(self) -> None:
        df, dnt, dl = _make_scene(rect_color=(218, 232, 252))
        rf, rnt, rl = _make_scene(rect_color=(220, 38, 38))
        metrics, _ = compare.score_pair(rf, rnt, df, dnt, rl, dl)
        self.assertLess(metrics["colour"], 60.0)
        self.assertEqual(metrics["line_paths"], 100.0)

    def test_transform_drawio_xml_compressed_and_plain(self) -> None:
        model = (
            '<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>'
            '<mxCell id="a" value="Hello" style="rounded=1;fillColor=#dae8fc;" vertex="1" parent="1">'
            '<mxGeometry x="10" y="10" width="80" height="40" as="geometry"/></mxCell>'
            '<mxCell id="e" style="endArrow=classic;" edge="1" parent="1" source="a">'
            '<mxGeometry relative="1" as="geometry"/></mxCell>'
            "</root></mxGraphModel>"
        )
        encoded = urllib.parse.quote(model, safe="").encode("utf-8")
        comp = zlib.compressobj(level=9, wbits=-15)
        raw = comp.compress(encoded) + comp.flush()
        payload = base64.b64encode(raw).decode("ascii")
        mxfile = f"<mxfile><diagram name='P1'>{payload}</diagram></mxfile>".encode("utf-8")

        notext_xml, has_edges = compare._transform_drawio_xml(mxfile, "notext")
        self.assertTrue(has_edges)
        self.assertIn(b"textOpacity=0", notext_xml)

        lines_xml, has_edges2 = compare._transform_drawio_xml(mxfile, "lines")
        self.assertTrue(has_edges2)
        self.assertIn(b"fillColor=none", lines_xml)


if __name__ == "__main__":
    unittest.main()
