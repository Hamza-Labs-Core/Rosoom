#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Compare Rosoom headless renders against official draw.io Desktop exports.

Scores each diagram on four orthogonal dimensions without comparing text
pixel-by-pixel (since fonts differ between engines):
  1. shape_edges   -- Boundary F1 on non-text, non-connector shape edges.
  2. line_paths    -- Boundary F1 on isolated connector strokes and arrowheads.
  3. text_position -- Spatial occupancy F1 of dilated text-line regions.
  4. colour        -- Per-pixel foreground colour fidelity + palette match.
"""

from __future__ import annotations

import argparse
import base64
import hashlib
import json
import math
import re
import shutil
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
import xml.etree.ElementTree as ET
import zlib
from datetime import datetime, timezone
from email.utils import parsedate_to_datetime
from pathlib import Path
from typing import Any

import numpy as np
from PIL import Image, ImageDraw, ImageFont

# ---------------------------------------------------------------------------
# Fetch permissive external .drawio files at test time
# ---------------------------------------------------------------------------


# Seconds to wait for a busy server, for all files together.
PATIENCE = 120.0
TRIES = 5


def asked_wait(value: str | None) -> float | None:
    """The seconds that a Retry-After header asks for: a number or a date."""
    if not value:
        return None
    if value.strip().isdecimal():
        return float(value)
    try:
        when = parsedate_to_datetime(value)
    except ValueError:
        return None
    if when.tzinfo is None:
        when = when.replace(tzinfo=timezone.utc)
    return max(0.0, (when - datetime.now(timezone.utc)).total_seconds())


def download(url: str, patience: float) -> tuple[bytes | Exception, float]:
    """What is at `url`, or why not, and the patience that is left. A server
    that is busy (429 or 5xx) is asked again after a while."""
    wait = 2.0
    for left in reversed(range(TRIES)):
        try:
            req = urllib.request.Request(url, headers={"User-Agent": "rosoom-drawio-compare/1"})
            with urllib.request.urlopen(req, timeout=30) as resp:
                return resp.read(), patience
        except urllib.error.HTTPError as exc:
            busy = exc.code == 429 or exc.code >= 500
            pause = max(wait, asked_wait(exc.headers.get("Retry-After")) or 0.0)
            if not busy or not left or pause > patience:
                return exc, patience
            print(f"[fetch] HTTP {exc.code}, next try in {pause:.0f} s")
            time.sleep(pause)
            patience -= pause
            wait *= 2
        except Exception as exc:
            return exc, patience
    raise AssertionError("the last try returns")


def cmd_fetch(args: argparse.Namespace) -> int:
    manifest = json.loads(Path(args.external).read_text(encoding="utf-8"))
    out_dir = Path(args.out)
    out_dir.mkdir(parents=True, exist_ok=True)
    failures = 0
    patience = PATIENCE
    for entry in manifest.get("files", []):
        name = entry["name"]
        url = entry["url"]
        expected = entry["sha256"].lower()
        target = out_dir / f"{name}.drawio"
        if target.exists():
            actual = hashlib.sha256(target.read_bytes()).hexdigest().lower()
            if actual == expected:
                print(f"[fetch] cached {name} (sha256 ok)")
                continue
        print(f"[fetch] downloading {name} ({entry.get('license', '?')}) ...")
        data, patience = download(url, patience)
        if isinstance(data, Exception):
            print(f"[fetch] ERROR downloading {name}: {data}", file=sys.stderr)
            failures += 1
            continue
        actual = hashlib.sha256(data).hexdigest().lower()
        if actual != expected:
            print(
                f"[fetch] ERROR sha256 mismatch for {name}: got {actual}, expected {expected}",
                file=sys.stderr,
            )
            failures += 1
            continue
        target.write_bytes(data)
        print(f"[fetch] saved {target.name} ({len(data)} bytes)")
    return 1 if failures else 0


# ---------------------------------------------------------------------------
# Prepare draw.io XML variants (full / notext / lines)
# ---------------------------------------------------------------------------


def decode_diagram_element(diag: ET.Element) -> ET.Element | None:
    """Return the <mxGraphModel> child of a <diagram>, decoding if compressed."""
    for child in list(diag):
        if child.tag.endswith("mxGraphModel"):
            return child
    text = (diag.text or "").strip()
    if not text:
        return None
    if text.startswith("<"):
        model = ET.fromstring(text)
    else:
        raw = base64.b64decode("".join(text.split()))
        inflated = zlib.decompress(raw, -15)
        decoded = urllib.parse.unquote(inflated.decode("utf-8"))
        model = ET.fromstring(decoded)
    diag.text = None
    diag.append(model)
    return model


def _set_style_keys(style: str, overrides: dict[str, str]) -> str:
    parts = [p for p in style.split(";") if p]
    out: list[str] = []
    lower_keys = {k.lower() for k in overrides}
    for part in parts:
        if "=" in part:
            k, _ = part.split("=", 1)
            if k.strip().lower() in lower_keys:
                continue
        out.append(part)
    for k, v in overrides.items():
        out.append(f"{k}={v}")
    return ";".join(out) + ";"


def _is_bare(style: str) -> bool:
    """Whether the file wants the line drawn behind its label too."""
    keys = dict(p.split("=", 1) for p in style.split(";") if "=" in p)
    return keys.get("labelBackgroundColor", "").strip().lower() == "none"


def _paint_label(value: str, colour: str) -> str:
    """Give the colours inside a rich label this one colour."""
    value = re.sub(
        r"(?<![\w-])(background-color|background|color)\s*:\s*[^;\"'>]+",
        lambda m: f"{m[1]}: {colour}",
        value,
        flags=re.IGNORECASE,
    )
    return re.sub(
        r"(?<![\w-])(bgcolor|color)\s*=\s*([\"']).*?\2",
        lambda m: f"{m[1]}={m[2]}{colour}{m[2]}",
        value,
        flags=re.IGNORECASE,
    )


def _transform_drawio_xml(xml_bytes: bytes, mode: str) -> tuple[bytes, bool]:
    """Return (transformed_xml_bytes, has_edges) for mode in ('notext', 'lines')."""
    root = ET.fromstring(xml_bytes)
    models: list[ET.Element] = []
    if root.tag.endswith("mxGraphModel"):
        models.append(root)
    else:
        for child in root:
            if child.tag.endswith("diagram"):
                m = decode_diagram_element(child)
                if m is not None:
                    models.append(m)
                break  # page 0 only

    has_edges = False
    for model in models:
        # A label can stand on a wrapper with custom data around its cell.
        owners = {
            cell: owner
            for owner in model.iter()
            if owner.tag.endswith(("UserObject", "object"))
            for cell in owner
        }
        edges = {
            owners.get(cell, cell).attrib.get("id")
            for cell in model.iter()
            if cell.tag.endswith("mxCell") and cell.attrib.get("edge") == "1"
        }
        has_edges = has_edges or bool(edges)
        page = model.attrib.get("background", "")
        if not re.fullmatch(r"#[0-9a-fA-F]{6}", page):
            page = "#ffffff"
        for elem in model.iter():
            if not elem.tag.endswith("mxCell"):
                continue
            is_edge = elem.attrib.get("edge") == "1"
            is_vertex = elem.attrib.get("vertex") == "1"
            if not (is_edge or is_vertex):
                continue
            style = elem.attrib.get("style", "")
            on_line = is_edge or (
                elem.attrib.get("parent") in edges
                and re.match(r"\s*edgeLabel\s*(;|$)", style) is not None
            )
            if on_line and not _is_bare(style):
                # draw.io leaves the page free behind this label, so its line
                # has a gap there. Hide the letters and keep the gap.
                hidden = {
                    "labelBackgroundColor": page,
                    "labelBorderColor": "none",
                    "fontColor": page,
                }
                if is_vertex:
                    hidden |= {"fillColor": "none", "strokeColor": "none"}
                owner = owners.get(elem)
                for holder, key in ((elem, "value"), (owner, "label")):
                    if holder is not None and key in holder.attrib:
                        holder.attrib[key] = _paint_label(holder.attrib[key], page)
            else:
                hidden = {
                    "textOpacity": "0",
                    "labelBackgroundColor": "none",
                    "labelBorderColor": "none",
                }
                if mode == "lines" and is_vertex:
                    hidden |= {
                        "fillColor": "none",
                        "strokeColor": "none",
                        "gradientColor": "none",
                        "shadow": "0",
                        "glass": "0",
                        "opacity": "0",
                    }
            elem.attrib["style"] = _set_style_keys(style, hidden)
    return ET.tostring(root, encoding="utf-8", xml_declaration=False), has_edges


def cmd_prepare_variants(args: argparse.Namespace) -> int:
    in_dirs = [Path(d) for d in args.in_dir]
    out_dir = Path(args.out_dir)
    for sub in ("full", "notext", "lines"):
        (out_dir / sub).mkdir(parents=True, exist_ok=True)

    sources: list[Path] = []
    for d in in_dirs:
        if d.is_file():
            sources.append(d)
        elif d.is_dir():
            sources.extend(sorted(d.glob("*.drawio")))
    for extra in args.extra_file or []:
        p = Path(extra)
        if p.is_file():
            sources.append(p)

    manifest_entries = []
    seen: set[str] = set()
    for src in sources:
        stem = src.stem
        if stem == "example" and src.parent.name == "docs":
            stem = "11-docs-example"
        if stem in seen:
            continue
        seen.add(stem)
        data = src.read_bytes()
        (out_dir / "full" / f"{stem}.drawio").write_bytes(data)
        try:
            notext_xml, has_edges = _transform_drawio_xml(data, "notext")
            (out_dir / "notext" / f"{stem}.drawio").write_bytes(notext_xml)
            if has_edges:
                lines_xml, _ = _transform_drawio_xml(data, "lines")
                (out_dir / "lines" / f"{stem}.drawio").write_bytes(lines_xml)
        except Exception as exc:
            print(f"[prepare] WARN {stem}: XML transform failed ({exc}); using full copy", file=sys.stderr)
            shutil.copyfile(src, out_dir / "notext" / f"{stem}.drawio")
            has_edges = False
        manifest_entries.append({"name": stem, "source": src.name, "has_edges": has_edges})
    (out_dir / "variants.json").write_text(
        json.dumps(manifest_entries, indent=2), encoding="utf-8"
    )
    print(f"[prepare] prepared {len(manifest_entries)} diagrams in {out_dir}")
    return 0


# ---------------------------------------------------------------------------
# Pure-NumPy image processing primitives (no OpenCV/SciPy dependency)
# ---------------------------------------------------------------------------


def load_rgb(path: Path) -> np.ndarray:
    img = Image.open(path).convert("RGBA")
    arr = np.asarray(img, dtype=np.float32)
    alpha = arr[..., 3:4] / 255.0
    rgb = arr[..., :3] * alpha + 255.0 * (1.0 - alpha)
    return np.clip(rgb, 0.0, 255.0).astype(np.uint8)


def detect_background(rgb: np.ndarray) -> np.ndarray:
    h, w, _ = rgb.shape
    border = np.concatenate(
        [
            rgb[0, :, :],
            rgb[h - 1, :, :],
            rgb[:, 0, :],
            rgb[:, w - 1, :],
        ],
        axis=0,
    )
    return np.median(border, axis=0).astype(np.uint8)


def foreground_mask(rgb: np.ndarray, bg: np.ndarray, thresh: float = 12.0) -> np.ndarray:
    diff = np.abs(rgb.astype(np.float32) - bg.astype(np.float32))
    return np.max(diff, axis=2) > thresh


def sobel_magnitude(rgb: np.ndarray) -> np.ndarray:
    gray = (
        0.299 * rgb[..., 0].astype(np.float32)
        + 0.587 * rgb[..., 1].astype(np.float32)
        + 0.114 * rgb[..., 2].astype(np.float32)
    )
    p = np.pad(gray, 1, mode="edge")
    gx = (
        -p[:-2, :-2]
        + p[:-2, 2:]
        - 2.0 * p[1:-1, :-2]
        + 2.0 * p[1:-1, 2:]
        - p[2:, :-2]
        + p[2:, 2:]
    ) / 4.0
    gy = (
        -p[:-2, :-2]
        - 2.0 * p[:-2, 1:-1]
        - p[:-2, 2:]
        + p[2:, :-2]
        + 2.0 * p[2:, 1:-1]
        + p[2:, 2:]
    ) / 4.0
    return np.hypot(gx, gy)


def nearby_mean(rgb: np.ndarray) -> np.ndarray:
    """The mean color of each pixel and its eight neighbors.

    draw.io's pictures are resampled: a black line of one pixel is spread over
    two gray ones, while Rosoom draws it on one. With the pixels around it, the
    same ink has the same color, and ink of another color still differs.
    """
    p = np.pad(rgb.astype(np.float32), ((1, 1), (1, 1), (0, 0)), mode="edge")
    p = (p[:-2] + p[1:-1] + p[2:]) / 3.0
    return (p[:, :-2] + p[:, 1:-1] + p[:, 2:]) / 3.0


def dilate_rect(mask: np.ndarray, rx: int, ry: int) -> np.ndarray:
    """Separable rectangular binary dilation in O(H*W*(rx+ry))."""
    if rx == 0 and ry == 0:
        return mask.copy()
    out = mask.copy()
    if rx > 0:
        padded = np.pad(out, ((0, 0), (rx, rx)), mode="constant", constant_values=False)
        acc = np.zeros_like(out, dtype=bool)
        for dx in range(2 * rx + 1):
            acc |= padded[:, dx : dx + out.shape[1]]
        out = acc
    if ry > 0:
        padded = np.pad(out, ((ry, ry), (0, 0)), mode="constant", constant_values=False)
        acc = np.zeros_like(out, dtype=bool)
        for dy in range(2 * ry + 1):
            acc |= padded[dy : dy + out.shape[0], :]
        out = acc
    return out


def erode_rect(mask: np.ndarray, rx: int, ry: int) -> np.ndarray:
    return ~dilate_rect(~mask, rx, ry)


def close_rect(mask: np.ndarray, rx: int, ry: int) -> np.ndarray:
    return erode_rect(dilate_rect(mask, rx, ry), rx, ry)


def pad_to_canvas(rgb: np.ndarray, h: int, w: int, bg: np.ndarray) -> np.ndarray:
    canvas = np.empty((h, w, 3), dtype=np.uint8)
    canvas[:, :] = bg
    sh = min(rgb.shape[0], h)
    sw = min(rgb.shape[1], w)
    canvas[:sh, :sw] = rgb[:sh, :sw]
    return canvas


def shift_image(rgb: np.ndarray, dx: int, dy: int, bg: np.ndarray) -> np.ndarray:
    h, w, _ = rgb.shape
    out = np.empty_like(rgb)
    out[:, :] = bg
    src_x0 = max(0, -dx)
    src_y0 = max(0, -dy)
    dst_x0 = max(0, dx)
    dst_y0 = max(0, dy)
    cw = w - abs(dx)
    ch = h - abs(dy)
    if cw > 0 and ch > 0:
        out[dst_y0 : dst_y0 + ch, dst_x0 : dst_x0 + cw] = rgb[
            src_y0 : src_y0 + ch, src_x0 : src_x0 + cw
        ]
    return out


def find_best_shift(
    ref_edge: np.ndarray, mov_edge: np.ndarray, max_shift: int = 48
) -> tuple[int, int]:
    """Find integer (dx, dy) maximizing cross-correlation of edge maps via 2D FFT."""
    h, w = ref_edge.shape
    a = ref_edge.astype(np.float32)
    b = mov_edge.astype(np.float32)
    if a.sum() < 1.0 or b.sum() < 1.0:
        return (0, 0)
    fa = np.fft.rfft2(a)
    fb = np.fft.rfft2(b)
    cc = np.fft.irfft2(fa * np.conj(fb), s=(h, w))

    # Restrict search to [-max_shift, +max_shift] in both axes.
    ms_y = min(max_shift, h // 2)
    ms_x = min(max_shift, w // 2)
    best_val = -1.0
    best_dx = 0
    best_dy = 0
    ys = list(range(0, ms_y + 1)) + list(range(h - ms_y, h))
    xs = list(range(0, ms_x + 1)) + list(range(w - ms_x, w))
    sub = cc[np.ix_(ys, xs)]
    idx = int(np.argmax(sub))
    iy, ix = divmod(idx, len(xs))
    best_val = float(sub[iy, ix])
    if best_val <= 0.0:
        return (0, 0)
    dy = ys[iy] if ys[iy] <= ms_y else ys[iy] - h
    dx = xs[ix] if xs[ix] <= ms_x else xs[ix] - w
    return (int(dx), int(dy))


def boundary_f1(mask_a: np.ndarray, mask_b: np.ndarray, radius: int) -> float:
    na = int(mask_a.sum())
    nb = int(mask_b.sum())
    if na == 0 and nb == 0:
        return 1.0
    if na == 0 or nb == 0:
        return 0.0
    dil_b = dilate_rect(mask_b, radius, radius)
    dil_a = dilate_rect(mask_a, radius, radius)
    prec = float((mask_a & dil_b).sum()) / na
    rec = float((mask_b & dil_a).sum()) / nb
    if prec + rec <= 0.0:
        return 0.0
    return 2.0 * prec * rec / (prec + rec)


# ---------------------------------------------------------------------------
# Four quality metrics
# ---------------------------------------------------------------------------


def score_pair(
    rosoom_full: np.ndarray,
    rosoom_notext: np.ndarray,
    drawio_full: np.ndarray,
    drawio_notext: np.ndarray,
    rosoom_lines: np.ndarray | None = None,
    drawio_lines: np.ndarray | None = None,
) -> tuple[dict[str, Any], np.ndarray]:
    """Score Rosoom against draw.io and return (metrics_dict, aligned_overlay_rgb)."""
    bg_d = detect_background(drawio_full)
    bg_r = detect_background(rosoom_full)

    h = max(rosoom_full.shape[0], drawio_full.shape[0], rosoom_notext.shape[0], drawio_notext.shape[0])
    w = max(rosoom_full.shape[1], drawio_full.shape[1], rosoom_notext.shape[1], drawio_notext.shape[1])

    df = pad_to_canvas(drawio_full, h, w, bg_d)
    dnt = pad_to_canvas(drawio_notext, h, w, bg_d)
    rf = pad_to_canvas(rosoom_full, h, w, bg_r)
    rnt = pad_to_canvas(rosoom_notext, h, w, bg_r)

    # Align drawio_notext to drawio_full only if tight-crop dimensions differed.
    if drawio_notext.shape[:2] != drawio_full.shape[:2]:
        dnt_shift = find_best_shift(sobel_magnitude(df) > 20, sobel_magnitude(dnt) > 20, max_shift=24)
        if dnt_shift != (0, 0):
            dnt = shift_image(dnt, dnt_shift[0], dnt_shift[1], bg_d)

    # Align Rosoom (full + notext together) to draw.io using non-text structural edges.
    e_dnt_raw = sobel_magnitude(dnt) > 20.0
    e_rnt_raw = sobel_magnitude(rnt) > 20.0
    dx, dy = find_best_shift(e_dnt_raw, e_rnt_raw, max_shift=48)
    if (dx, dy) != (0, 0):
        rf = shift_image(rf, dx, dy, bg_r)
        rnt = shift_image(rnt, dx, dy, bg_r)

    # Align optional line-only layers.
    rl_mask: np.ndarray | None = None
    dl_mask: np.ndarray | None = None
    if drawio_lines is not None:
        dl = pad_to_canvas(drawio_lines, h, w, bg_d)
        dl_fg = foreground_mask(dl, bg_d, thresh=14.0)
        # Only search for an alignment shift if draw.io's tight crop differed from notext
        # AND (0,0) does not already align with the non-text render.
        if dl_fg.sum() > 20:
            dnt_fg = foreground_mask(dnt, bg_d, thresh=14.0)
            direct_overlap = float((dl_fg & dilate_rect(dnt_fg, 1, 1)).sum()) / float(dl_fg.sum())
            if drawio_lines.shape[:2] != drawio_notext.shape[:2] and direct_overlap < 0.85:
                dnt_thin = (sobel_magnitude(dnt) > 20.0) & ~erode_rect(dnt_fg, 3, 3)
                dl_shift = find_best_shift(
                    dnt_thin,
                    dl_fg,
                    max_shift=max(64, max(h, w) // 4),
                )
                if dl_shift != (0, 0):
                    dl = shift_image(dl, dl_shift[0], dl_shift[1], bg_d)
                    dl_fg = foreground_mask(dl, bg_d, thresh=14.0)
            dl_mask = dl_fg

    if rosoom_lines is not None:
        rl = pad_to_canvas(rosoom_lines, h, w, bg_r)
        if (dx, dy) != (0, 0):
            rl = shift_image(rl, dx, dy, bg_r)
        rl_mask = foreground_mask(rl, bg_r, thresh=14.0)

    # 1. Shape edges: structural edges on non-text renders, excluding pure connector interior.
    e_d = sobel_magnitude(dnt) > 22.0
    e_r = sobel_magnitude(rnt) > 22.0
    if dl_mask is not None and rl_mask is not None:
        # Exclude pixels belonging solely to connector paths (far from filled shape interiors)
        # so connector routing errors are scored in line_paths rather than double-counted.
        d_fg = foreground_mask(dnt, bg_d, thresh=12.0)
        r_fg = foreground_mask(rnt, bg_r, thresh=12.0)
        d_solid = dilate_rect(erode_rect(d_fg, 3, 3), 5, 5)
        r_solid = dilate_rect(erode_rect(r_fg, 3, 3), 5, 5)
        e_d_shapes = e_d & ~(dilate_rect(dl_mask, 1, 1) & ~d_solid)
        e_r_shapes = e_r & ~(dilate_rect(rl_mask, 1, 1) & ~r_solid)
    else:
        e_d_shapes = e_d
        e_r_shapes = e_r

    if e_d_shapes.sum() < 10 and e_r_shapes.sum() < 10:
        shape_edges_score: float | None = None
    else:
        f1_1 = boundary_f1(e_r_shapes, e_d_shapes, radius=1)
        f1_2 = boundary_f1(e_r_shapes, e_d_shapes, radius=2)
        shape_edges_score = round(100.0 * (0.5 * f1_1 + 0.5 * f1_2), 1)

    # 2. Line paths: connector strokes, bends, curves, jumps, arrowheads.
    if dl_mask is not None and int(dl_mask.sum()) >= 20:
        if rl_mask is None:
            line_paths_score: float | None = 0.0
        else:
            lf1_2 = boundary_f1(rl_mask, dl_mask, radius=2)
            lf1_4 = boundary_f1(rl_mask, dl_mask, radius=4)
            line_paths_score = round(100.0 * (0.5 * lf1_2 + 0.5 * lf1_4), 1)
    else:
        line_paths_score = None

    # 3. Text position: spatial occupancy of text-line bands (never glyph pixel-by-pixel).
    t_d = np.max(np.abs(df.astype(np.int16) - dnt.astype(np.int16)), axis=2) > 12
    t_r = np.max(np.abs(rf.astype(np.int16) - rnt.astype(np.int16)), axis=2) > 12
    if int(t_d.sum()) >= 15:
        if int(t_r.sum()) < 5:
            text_position_score: float | None = 0.0
        else:
            # Close horizontally so individual glyphs merge into word/line bands.
            band_d = close_rect(t_d, rx=7, ry=2)
            band_r = close_rect(t_r, rx=7, ry=2)
            tf1_6 = boundary_f1(band_r, band_d, radius=6)
            tf1_12 = boundary_f1(band_r, band_d, radius=12)
            text_position_score = round(100.0 * (0.5 * tf1_6 + 0.5 * tf1_12), 1)
    else:
        text_position_score = None

    # 4. Colour fidelity on non-text foreground regions.
    fg_d = foreground_mask(dnt, bg_d, thresh=12.0)
    fg_r = foreground_mask(rnt, bg_r, thresh=12.0)
    union_fg = fg_d | fg_r
    if int(union_fg.sum()) < 20:
        colour_score = 100.0
    else:
        # Exclude 1px high-gradient edge fringes to avoid double-counting AA edge shifts.
        edge_fringe = dilate_rect(e_d | e_r, 1, 1)
        interior = union_fg & ~edge_fringe
        sample_mask = interior if int(interior.sum()) >= 50 else union_fg
        near_r, near_d = nearby_mean(rnt), nearby_mean(dnt)
        diff_rgb = near_r[sample_mask] - near_d[sample_mask]
        dist = np.linalg.norm(diff_rgb, axis=1) / (255.0 * math.sqrt(3.0))
        spatial_sim = float(np.clip(1.0 - np.mean(dist), 0.0, 1.0))

        # Quantized 3D RGB palette histogram intersection (16 bins per channel).
        def color_hist(img_rgb: np.ndarray, mask: np.ndarray) -> np.ndarray:
            if int(mask.sum()) == 0:
                return np.zeros(4096, dtype=np.float64)
            px = img_rgb[mask].astype(np.int32) >> 4
            bins = (px[:, 0] << 8) | (px[:, 1] << 4) | px[:, 2]
            hvec = np.bincount(bins, minlength=4096).astype(np.float64)
            return hvec / hvec.sum()

        # The same places in both, so that ink spread over more pixels weighs
        # no more than crisp ink.
        h_r = color_hist(near_r, union_fg)
        h_d = color_hist(near_d, union_fg)
        hist_sim = float(np.minimum(h_r, h_d).sum())
        colour_score = round(100.0 * (0.65 * spatial_sim + 0.35 * hist_sim), 1)

    # Weighted overall score over available dimensions.
    weights = [
        (shape_edges_score, 0.30),
        (line_paths_score, 0.30),
        (text_position_score, 0.20),
        (colour_score, 0.20),
    ]
    w_sum = sum(wt for val, wt in weights if val is not None)
    overall = (
        round(sum(val * wt for val, wt in weights if val is not None) / w_sum, 1)
        if w_sum > 0
        else 0.0
    )

    # Build a diagnostic overlay image:
    # - Light grey: matched foreground interior
    # - Green: matched edges/lines (within 2px)
    # - Red: present in draw.io only (missing/shifted in Rosoom)
    # - Blue/Cyan: present in Rosoom only (extra/shifted)
    overlay = np.full((h, w, 3), 248, dtype=np.uint8)
    both_fg = fg_d & fg_r
    overlay[both_fg] = [226, 232, 240]
    overlay[fg_d & ~fg_r] = [254, 226, 226]
    overlay[fg_r & ~fg_d] = [207, 250, 254]
    matched_e = (e_d & dilate_rect(e_r, 2, 2)) | (e_r & dilate_rect(e_d, 2, 2))
    only_d_e = e_d & ~dilate_rect(e_r, 2, 2)
    only_r_e = e_r & ~dilate_rect(e_d, 2, 2)
    overlay[matched_e] = [22, 163, 74]
    overlay[only_r_e] = [6, 182, 212]
    overlay[only_d_e] = [220, 38, 38]

    metrics = {
        "overall": overall,
        "shape_edges": shape_edges_score,
        "line_paths": line_paths_score,
        "text_position": text_position_score,
        "colour": colour_score,
        "shift": [dx, dy],
        "rosoom_size": [int(rosoom_full.shape[1]), int(rosoom_full.shape[0])],
        "drawio_size": [int(drawio_full.shape[1]), int(drawio_full.shape[0])],
    }
    return metrics, overlay


# ---------------------------------------------------------------------------
# Side-by-side image composer
# ---------------------------------------------------------------------------


def _fmt_score(v: float | None) -> str:
    return "n/a" if v is None else f"{v:.1f}"


def make_side_by_side(
    name: str,
    rosoom_full: np.ndarray,
    drawio_full: np.ndarray,
    overlay: np.ndarray,
    metrics: dict[str, Any],
) -> Image.Image:
    pad = 16
    header_h = 44
    label_h = 24
    pw = max(rosoom_full.shape[1], drawio_full.shape[1], overlay.shape[1], 240)
    ph = max(rosoom_full.shape[0], drawio_full.shape[0], overlay.shape[0], 140)
    total_w = pad * 4 + pw * 3
    total_h = header_h + label_h + ph + pad * 2

    canvas = Image.new("RGB", (total_w, total_h), (241, 245, 249))
    draw = ImageDraw.Draw(canvas)
    font = ImageFont.load_default()

    # Header bar
    draw.rectangle([0, 0, total_w, header_h], fill=(15, 23, 42))
    title = (
        f"{name}   |   Overall: {_fmt_score(metrics['overall'])}   "
        f"Shapes: {_fmt_score(metrics['shape_edges'])}   "
        f"Lines: {_fmt_score(metrics['line_paths'])}   "
        f"Text: {_fmt_score(metrics['text_position'])}   "
        f"Colour: {_fmt_score(metrics['colour'])}"
    )
    draw.text((pad, 14), title, fill=(248, 250, 252), font=font)

    panels = [
        ("Rosoom", rosoom_full),
        ("draw.io (reference)", drawio_full),
        ("Diff (green=match, red=draw.io only, cyan=Rosoom only)", overlay),
    ]
    for idx, (label, arr) in enumerate(panels):
        x = pad + idx * (pw + pad)
        y = header_h + pad // 2
        draw.text((x, y), label, fill=(30, 41, 59), font=font)
        py = y + label_h
        draw.rectangle([x - 1, py - 1, x + pw, py + ph], fill=(255, 255, 255), outline=(203, 213, 225))
        canvas.paste(Image.fromarray(arr), (x, py))
    return canvas


# ---------------------------------------------------------------------------
# Batch scoring & markdown report
# ---------------------------------------------------------------------------


def _avg(values: list[float | None]) -> float | None:
    nums = [v for v in values if v is not None]
    return round(sum(nums) / len(nums), 1) if nums else None


def measure_stamp(drawio_dir: Path) -> dict[str, str]:
    """What the scores depend on besides Rosoom: this script with its libraries,
    and the pixels of draw.io's pictures. Only equal stamps can be compared."""
    import PIL

    tool = hashlib.sha256(Path(__file__).read_bytes().replace(b"\r\n", b"\n"))
    tool.update(f"numpy {np.__version__} pillow {PIL.__version__}".encode())
    reference = hashlib.sha256()
    for path in sorted(drawio_dir.rglob("*.png")):
        with Image.open(path) as picture:
            pixels = picture.convert("RGBA")
        reference.update(f"{path.relative_to(drawio_dir).as_posix()} {pixels.size}\n".encode())
        reference.update(pixels.tobytes())
    return {"tool": tool.hexdigest()[:12], "reference": reference.hexdigest()[:12]}


def build_report_markdown(
    results: list[dict[str, Any]],
    summary: dict[str, Any],
    baseline: dict[str, Any] | None = None,
    measure: dict[str, str] | None = None,
) -> str:
    base_by_name = {
        r["name"]: r for r in (baseline or {}).get("diagrams", [])
    }
    has_base = bool(base_by_name)
    lines = [
        "# Rosoom vs draw.io Quality Report",
        "",
        "Scores range from **0** to **100** (higher is closer to draw.io). "
        "Text is scored by spatial occupancy of text-line bands, never glyph pixel-by-pixel.",
        "",
    ]
    if measure:
        lines += [
            f"Measured with tool `{measure['tool']}` and reference `{measure['reference']}`. "
            "Scores of two runs can be compared only when both are the same.",
            "",
        ]
    if has_base:
        lines.append(
            "| Diagram | Before | After | Delta | Shapes | Lines | Text | Colour |"
        )
        lines.append("|---|---:|---:|---:|---:|---:|---:|---:|")
    else:
        lines.append("| Diagram | Overall | Shapes | Lines | Text | Colour |")
        lines.append("|---|---:|---:|---:|---:|---:|")

    for r in results:
        name = r["name"]
        if r.get("error"):
            if has_base:
                lines.append(f"| `{name}` | - | ERR | - | - | - | - | {r['error']} |")
            else:
                lines.append(f"| `{name}` | ERR | - | - | - | {r['error']} |")
            continue
        if has_base:
            prev = base_by_name.get(name, {}).get("overall")
            delta = (
                f"{r['overall'] - prev:+.1f}"
                if isinstance(prev, (int, float))
                else "new"
            )
            lines.append(
                f"| `{name}` | {_fmt_score(prev)} | **{r['overall']:.1f}** | {delta} "
                f"| {_fmt_score(r['shape_edges'])} | {_fmt_score(r['line_paths'])} "
                f"| {_fmt_score(r['text_position'])} | {_fmt_score(r['colour'])} |"
            )
        else:
            lines.append(
                f"| `{name}` | **{r['overall']:.1f}** | {_fmt_score(r['shape_edges'])} "
                f"| {_fmt_score(r['line_paths'])} | {_fmt_score(r['text_position'])} "
                f"| {_fmt_score(r['colour'])} |"
            )

    if has_base:
        prev_avg = (baseline or {}).get("summary", {}).get("overall")
        cur_avg = summary.get("overall")
        delta_avg = (
            f"{cur_avg - prev_avg:+.1f}"
            if isinstance(prev_avg, (int, float)) and isinstance(cur_avg, (int, float))
            else "-"
        )
        lines.append(
            f"| **Average ({summary['scored']}/{summary['total']})** "
            f"| **{_fmt_score(prev_avg)}** | **{_fmt_score(cur_avg)}** | **{delta_avg}** "
            f"| **{_fmt_score(summary['shape_edges'])}** | **{_fmt_score(summary['line_paths'])}** "
            f"| **{_fmt_score(summary['text_position'])}** | **{_fmt_score(summary['colour'])}** |"
        )
    else:
        lines.append(
            f"| **Average ({summary['scored']}/{summary['total']})** "
            f"| **{_fmt_score(summary['overall'])}** | **{_fmt_score(summary['shape_edges'])}** "
            f"| **{_fmt_score(summary['line_paths'])}** | **{_fmt_score(summary['text_position'])}** "
            f"| **{_fmt_score(summary['colour'])}** |"
        )
    lines.append("")
    return "\n".join(lines)


def _diagram_stem(path: Path) -> str:
    name = path.name
    for suffix in (".drawio.png", ".xml.png", ".png"):
        if name.endswith(suffix):
            return name[: -len(suffix)]
    return path.stem


def _find_png(directory: Path, stem: str) -> Path | None:
    for cand in (f"{stem}.png", f"{stem}.drawio.png", f"{stem}.xml.png"):
        p = directory / cand
        if p.exists():
            return p
    return None


def cmd_score(args: argparse.Namespace) -> int:
    rosoom_dir = Path(args.rosoom_dir)
    drawio_dir = Path(args.drawio_dir)
    out_dir = Path(args.out_dir)
    sbs_dir = out_dir / "side-by-side"
    sbs_dir.mkdir(parents=True, exist_ok=True)

    drawio_full_dir = drawio_dir / "full"
    rosoom_full_dir = rosoom_dir / "full"
    names = sorted(
        {_diagram_stem(p) for p in drawio_full_dir.glob("*.png")}
        | {_diagram_stem(p) for p in rosoom_full_dir.glob("*.png")}
    )

    results: list[dict[str, Any]] = []
    for name in names:
        d_full_p = _find_png(drawio_full_dir, name)
        r_full_p = _find_png(rosoom_full_dir, name)
        if d_full_p is None or r_full_p is None:
            results.append(
                {
                    "name": name,
                    "error": f"missing {'draw.io' if d_full_p is None else 'Rosoom'} PNG",
                }
            )
            continue

        d_notext_p = _find_png(drawio_dir / "notext", name)
        r_notext_p = _find_png(rosoom_dir / "notext", name)
        d_lines_p = _find_png(drawio_dir / "lines", name)
        r_lines_p = _find_png(rosoom_dir / "lines", name)

        df = load_rgb(d_full_p)
        dnt = load_rgb(d_notext_p) if d_notext_p is not None else df
        rf = load_rgb(r_full_p)
        rnt = load_rgb(r_notext_p) if r_notext_p is not None else rf
        dl = load_rgb(d_lines_p) if d_lines_p is not None else None
        rl = load_rgb(r_lines_p) if r_lines_p is not None else None

        metrics, overlay = score_pair(rf, rnt, df, dnt, rl, dl)
        metrics["name"] = name
        results.append(metrics)

        sbs = make_side_by_side(name, rf, df, overlay, metrics)
        sbs.save(sbs_dir / f"{name}.png")

    scored = [r for r in results if not r.get("error")]
    summary = {
        "total": len(results),
        "scored": len(scored),
        "overall": _avg([r["overall"] for r in scored]),
        "shape_edges": _avg([r["shape_edges"] for r in scored]),
        "line_paths": _avg([r["line_paths"] for r in scored]),
        "text_position": _avg([r["text_position"] for r in scored]),
        "colour": _avg([r["colour"] for r in scored]),
    }

    baseline = None
    if args.baseline and Path(args.baseline).exists():
        baseline = json.loads(Path(args.baseline).read_text(encoding="utf-8"))

    measure = measure_stamp(drawio_dir)
    payload = {"measure": measure, "summary": summary, "diagrams": results}
    (out_dir / "scores.json").write_text(json.dumps(payload, indent=2), encoding="utf-8")
    md = build_report_markdown(results, summary, baseline=baseline, measure=measure)
    (out_dir / "report.md").write_text(md, encoding="utf-8")
    print(md)

    if args.fail_on_regression and baseline is not None:
        allowed = set(
            s.strip() for s in (args.allow_regress or "").split(",") if s.strip()
        )
        base_map = {r["name"]: r for r in baseline.get("diagrams", []) if not r.get("error")}
        regressions = []
        for r in scored:
            prev = base_map.get(r["name"])
            if prev and r["name"] not in allowed:
                if r["overall"] < prev["overall"] - args.regression_tolerance:
                    regressions.append(
                        f"{r['name']}: {prev['overall']:.1f} -> {r['overall']:.1f}"
                    )
        if regressions:
            print(
                "ERROR: Quality regression detected:\n  " + "\n  ".join(regressions),
                file=sys.stderr,
            )
            return 2

    return 0 if len(scored) == len(results) and len(scored) > 0 else 1


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Rosoom vs draw.io quality harness")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_fetch = sub.add_parser("fetch", help="Fetch permissive external .drawio diagrams")
    p_fetch.add_argument("--external", required=True)
    p_fetch.add_argument("--out", required=True)
    p_fetch.set_defaults(func=cmd_fetch)

    p_prep = sub.add_parser("prepare-variants", help="Build full/notext/lines .drawio variants")
    p_prep.add_argument("--in-dir", action="append", required=True)
    p_prep.add_argument("--extra-file", action="append", default=[])
    p_prep.add_argument("--out-dir", required=True)
    p_prep.set_defaults(func=cmd_prepare_variants)

    p_score = sub.add_parser("score", help="Score Rosoom renders against draw.io renders")
    p_score.add_argument("--rosoom-dir", required=True)
    p_score.add_argument("--drawio-dir", required=True)
    p_score.add_argument("--out-dir", required=True)
    p_score.add_argument("--baseline", default=None)
    p_score.add_argument("--fail-on-regression", action="store_true")
    p_score.add_argument("--regression-tolerance", type=float, default=0.5)
    p_score.add_argument("--allow-regress", default="")
    p_score.set_defaults(func=cmd_score)

    args = parser.parse_args(argv)
    return int(args.func(args))


if __name__ == "__main__":
    raise SystemExit(main())
