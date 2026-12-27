#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Unit tests for the Rosoom vs draw.io comparison and scoring harness."""

from __future__ import annotations

import argparse
import base64
import hashlib
import io
import json
import subprocess
import sys
import tempfile
import unittest
import urllib.error
import urllib.parse
import xml.etree.ElementTree as ET
import zlib
from email.message import Message
from pathlib import Path
from unittest import mock

import numpy as np
from PIL import Image, ImageDraw

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compare  # noqa: E402
import quality  # noqa: E402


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

    def test_resampled_thin_lines_keep_their_colour(self) -> None:
        def lines(rows):
            image = np.full((160, 260, 3), 255, dtype=np.uint8)
            for top in range(20, 140, 24):
                for i, color in enumerate(rows):
                    image[top + i, 20:240] = color
            return image

        crisp = lines([(0, 0, 0)])
        # One black pixel as draw.io's picture has it.
        soft = lines([(237, 237, 237), (27, 27, 27), (237, 237, 237)])
        red = lines([(255, 0, 0)])
        metrics, _ = compare.score_pair(crisp, crisp, soft, soft, crisp, soft)
        self.assertGreater(metrics["colour"], 85.0)
        metrics, _ = compare.score_pair(red, red, soft, soft, red, soft)
        self.assertLess(metrics["colour"], 65.0)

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

    def test_the_gap_at_a_line_label_is_kept(self) -> None:
        model = (
            '<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>'
            '<mxCell id="n" value="Shape" style="rounded=1;" vertex="1" parent="1"/>'
            '<mxCell id="e" value="&lt;font color=&quot;red&quot; style=&quot;color: rgb(1, 2, 3)&quot;&gt;Yes&lt;/font&gt;"'
            ' style="html=1;fontColor=#ff0000;labelBackgroundColor=#ffff00;" edge="1" parent="1"/>'
            '<mxCell id="f" value="part" style="edgeLabel;html=1;" vertex="1" parent="e"/>'
            '<mxCell id="b" value="bare" style="labelBackgroundColor=none;" edge="1" parent="1"/>'
            "</root></mxGraphModel>"
        ).encode()
        for mode in ("notext", "lines"):
            xml, _ = compare._transform_drawio_xml(model, mode)
            cells = {c.attrib["id"]: c.attrib for c in ET.fromstring(xml).iter("mxCell")}
            for cell in ("e", "f"):
                style = cells[cell]["style"]
                self.assertIn("labelBackgroundColor=#ffffff;", style)
                self.assertIn("fontColor=#ffffff;", style)
                self.assertNotIn("pacity=0", style)
            self.assertEqual(
                cells["e"]["value"],
                '<font color="#ffffff" style="color: #ffffff">Yes</font>',
            )
            for cell in ("n", "b"):
                self.assertIn("textOpacity=0;labelBackgroundColor=none;", cells[cell]["style"])

    def test_scores_are_compared_only_when_measured_alike(self) -> None:
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "full").mkdir()
            picture = Image.new("RGB", (4, 4), (255, 255, 255))
            picture.save(root / "full" / "a.png")
            first = compare.measure_stamp(root)
            # The same pixels in another file are the same reference.
            picture.save(root / "full" / "a.png", compress_level=1)
            self.assertEqual(first, compare.measure_stamp(root))
            picture.putpixel((1, 1), (254, 255, 255))
            picture.save(root / "full" / "a.png")
            moved = compare.measure_stamp(root)
            self.assertNotEqual(first["reference"], moved["reference"])
            self.assertEqual(first["tool"], moved["tool"])

            def scores(name: str, measure: dict[str, str], overall: float) -> str:
                path = root / name
                diagrams = [{"name": "a", "overall": overall}]
                path.write_text(json.dumps({"measure": measure, "diagrams": diagrams}))
                return str(path)

            before = scores("before.json", first, 90.0)
            for after, code in (
                (scores("same.json", first, 90.0), 0),
                (scores("lower.json", first, 89.0), 1),
                (scores("moved.json", moved, 90.0), 1),
            ):
                script = Path(compare.__file__).with_name("against.py")
                run = subprocess.run([sys.executable, script, before, after], capture_output=True)
                self.assertEqual(run.returncode, code, run.stderr)


class FetchTests(unittest.TestCase):
    """No server is asked: each answer is a status with its Retry-After, or
    the bytes of the file."""

    def fetch(self, answers, files=None, cached=None):
        waits = []

        def answer(request, timeout):
            what = answers.pop(0)
            if isinstance(what, bytes):
                return io.BytesIO(what)
            code, after = what
            headers = Message()
            if after:
                headers["Retry-After"] = after
            raise urllib.error.HTTPError(request.full_url, code, "no", headers, None)

        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder) / "out"
            out.mkdir()
            for name, data in (cached or {}).items():
                (out / f"{name}.drawio").write_bytes(data)
            entries = [
                {
                    "name": name,
                    "url": f"https://example.invalid/{name}",
                    "sha256": hashlib.sha256(b"good").hexdigest(),
                }
                for name in files or ["one"]
            ]
            manifest = Path(folder) / "external.json"
            manifest.write_text(json.dumps({"files": entries}), encoding="utf-8")
            args = argparse.Namespace(external=str(manifest), out=str(out))
            with (
                mock.patch.object(compare.urllib.request, "urlopen", answer),
                mock.patch.object(compare.time, "sleep", waits.append),
            ):
                code = compare.cmd_fetch(args)
            saved = {path.stem: path.read_bytes() for path in out.iterdir()}
        self.assertEqual(answers, [], "not every answer was asked for")
        return code, waits, saved

    def test_a_busy_server_is_asked_again(self):
        code, waits, saved = self.fetch([(429, None), (503, None), (429, "20"), b"good"])
        self.assertEqual((code, waits, saved), (0, [2.0, 4.0, 20.0], {"one": b"good"}))

    def test_waiting_ends(self):
        code, waits, saved = self.fetch([(429, None)] * compare.TRIES)
        self.assertEqual((code, len(waits), saved), (1, compare.TRIES - 1, {}))
        # Longer than there is patience for all files together.
        code, waits, _ = self.fetch([(429, "100"), (429, "100"), (429, "100")], ["one", "two"])
        self.assertEqual((code, waits), (1, [100.0]))

    def test_other_errors_are_not_repeated(self):
        self.assertEqual(self.fetch([(404, None)]), (1, [], {}))

    def test_a_cached_file_is_checked(self):
        code, _, saved = self.fetch([], cached={"one": b"good"})
        self.assertEqual((code, saved), (0, {"one": b"good"}))
        code, _, saved = self.fetch([b"good"], cached={"one": b"bad"})
        self.assertEqual((code, saved), (0, {"one": b"good"}))
        self.assertEqual(self.fetch([b"bad"]), (1, [], {}))

    def test_a_date_can_be_asked_for(self):
        self.assertEqual(compare.asked_wait("Wed, 21 Oct 2015 07:28:00 GMT"), 0.0)
        self.assertGreater(compare.asked_wait("Wed, 21 Oct 2099 07:28:00 GMT"), 1e6)
        for value in (None, "", "soon"):
            self.assertIsNone(compare.asked_wait(value))


class QualityTests(unittest.TestCase):
    def test_compressed_source_and_edited_xml(self):
        model = '<mxGraphModel><root><object id="1" data="keep"><mxCell/></object></root></mxGraphModel>'
        compressed = zlib.compress(urllib.parse.quote(model).encode())[2:-4]
        page = ET.fromstring("<diagram/>")
        page.text = base64.b64encode(compressed).decode()
        original = compare.decode_diagram_element(page)
        edited = ET.fromstring(model.replace("<root>", '<root><mxCell id="new"/>'))
        self.assertTrue(quality.preserved(original, edited))
        del edited.find("root/object").attrib["data"]
        self.assertFalse(quality.preserved(original, edited))

    def test_quality_is_per_file_and_requires_both_exports(self):
        entry = {"name": "sample", "has_edges": True}
        row = dict(overall=95, shape_edges=92, colour=90, line_paths=99)
        with tempfile.TemporaryDirectory() as folder, mock.patch.object(quality, "check_save", return_value=True):
            work = Path(folder)
            for renderer in ("drawio", "rosoom"):
                for mode in ("full", "lines", "notext"):
                    directory = work / renderer / mode
                    directory.mkdir(parents=True)
                    (directory / "sample.png").touch()

            def errors():
                return list(quality.failures(work, [entry], {"sample": row}))

            self.assertEqual(errors(), [])
            row["overall"] = 84.9
            self.assertIn("overall", errors()[0])
            row["overall"] = 95
            row["line_paths"] = None
            self.assertIn("line_paths", errors()[0])
            (work / "drawio/notext/sample.png").unlink()
            self.assertIn("drawio/notext", errors()[0])


if __name__ == "__main__":
    unittest.main()
