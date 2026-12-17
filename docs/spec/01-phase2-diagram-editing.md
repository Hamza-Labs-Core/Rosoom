# Rosoom — Phase 2 Specification: Interactive Diagram Editing & Export

## Goals
Transform Rosoom from a hardened read-only viewer into a fast, secure, Visio/diagrams.net-class diagram editor while keeping `#![forbid(unsafe_code)]`, strict resource budgets, and full Arabic/RTL fidelity.

## 1. Core Editing Engine (`rosoom-core::edit`)
- **`DiagramSession`**: Wraps a parsed or blank `Scene` with bounded undo/redo history (`VecDeque<Snapshot>`, default 100 steps, memory-capped).
- **Primitive & Shape Operations**:
  - Insert shapes: Rectangle, Rounded Rectangle, Ellipse, Diamond, Parallelogram, Cylinder, Callout, Text Box, Line/Arrow.
  - Transform: Translate (`dx, dy`), Resize (8-handle bounding box with aspect-ratio lock), Rotate (free or 15° snap), Flip H/V.
  - Arrange: Bring Forward / Send Backward / Bring to Front / Send to Back, Group / Ungroup, Lock / Unlock.
  - Alignment & Distribution: Align Left/Center/Right/Top/Middle/Bottom, Distribute Horizontally/Vertically, Snap-to-Grid & Smart Alignment Guides.
- **Connectors**:
  - Straight & orthogonal elbow connectors attached to shape anchor ports (`N/S/E/W/Center`) that update automatically when endpoints move.
  - Start/end arrowhead styles, stroke dash patterns, and centered connector labels.
- **Rich Text & Styling**:
  - Inline shape/connector text editing with UTF-8 + Arabic/RTL BiDi support (`nosos-text`), font family/size/weight/italic/alignment/color.
  - Fill color/opacity, stroke color/width/dash, corner radius, drop shadow toggle.
- **Multi-Page Support**: Add, duplicate, rename, reorder, and delete diagram pages.

## 2. Deterministic Writers & Exporters (`rosoom-core::write`, `rosoom-render::export`)
- **Sanitized SVG Writer (`.svg`)**: Deterministic, injection-safe XML serializer (strictly escaped text/attributes, zero `<script>`, zero `javascript:`/`data:` external links, zero external entity refs).
- **Native diagrams.net Writer (`.drawio` / `.mxfile`)**: Multi-page XML export preserving shapes, styles, geometry, labels, and connector endpoints with round-trip parity.
- **Raster Export**: High-DPI PNG export (72–600 DPI, optional transparent background, bounded pixel cap) via `rosoom-render`.
- **Atomic File Safety**: Temp-file + rename atomic writes; refuse to clobber contributing inputs unless explicitly confirmed.

## 3. Interactive Canvas & Chrome (`rosoom-slint`)
- **Tool Palette**: Select (`V`), Pan (`H`), Rectangle (`R`), Ellipse (`O`), Diamond (`D`), Connector (`C`), Text (`T`).
- **Hit-Testing & Selection**: Spatial hit-testing for shapes/connectors/handles, Shift+click multi-select, marquee box selection, keyboard nudging (`Arrow` / `Shift+Arrow`), Copy/Paste/Duplicate (`Ctrl+C/V/D`), Delete, Undo/Redo (`Ctrl+Z/Y`).
- **Inspector Panel**: Compact properties sidebar for Geometry (`X/Y/W/H/Rot`), Style (Fill/Stroke/Opacity), Text (Font/Size/Align/RTL), and Page settings.
- **Bilingual LTR/RTL UI**: Full English & Arabic labels, zero raw error echoing, zero path/content logging (`tracing` structured diagnostics only).

## 4. Verification & Acceptance Gates
- TDD unit tests in `rosoom-core` for every edit command, undo/redo round-trip, port-attached connector movement, and `.svg`/`.drawio` round-trip reload.
- Security regression tests: XML injection escaping in labels/IDs, coordinate NaN/Inf rejection, undo stack & page/shape count budgets, fuzz corpus coverage for emitted files.
- 100% green GitHub Actions CI across `ubuntu-latest`, `macos-latest`, `windows-latest`, `fuzz`, and `CodeQL`, followed by independent dual/Astra review to `SHIP`.
