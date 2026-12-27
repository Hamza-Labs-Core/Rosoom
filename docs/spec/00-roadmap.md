# Rosoom — Multi-Phase Product Roadmap (Maktab Suite Diagram & Vector Editor)

**License:** MPL-2.0 (`cargo-deny` enforced; permissive-only dependencies)  
**Security Posture:** `#![forbid(unsafe_code)]` across core/render crates, zero network/script execution, bounded XML/ZIP/path/raster budgets, full Arabic/RTL & Latin shaping via `nosos-text`.

## Architecture Overview
- `rosoom-core` — Hardened parser, document/scene IR (`Scene`, shapes, connectors, groups, layers, styles), format serializers (`.vsdx`/`.vsdm`, `.drawio`/`.mxfile`, `.svg`, Office DrawingML), pure-Rust offline migration importers (`Excalidraw`, `GraphML`, `Gliffy`, `Lucidchart`, `Miro`), non-destructive multi-page version comparison (`compare`), and inert plug-in/VBA macro detection (`policy`). See `02-plugins-and-automation-policy.md`.
- `rosoom-render` — Deterministic CPU vector & text renderer (tiny-skia + `nosos-text` BiDi/Arabic shaping), hit-testing, snap guides, and high-DPI PNG/SVG/PDF export.
- `rosoom-slint` — Embeddable Slint canvas widget + standalone diagramming UI (Fluent-inspired dark/light & RTL/LTR chrome).
- `fuzz` — Cargo-fuzz targets for untrusted `.vsdx`, `.drawio`, `.svg`, and DrawingML inputs.

## Phases

| Phase | Milestone | Status | Scope |
|---|---|---|---|
| **Phase 1** | Hardened Read-Only Viewer & Renderer | **SHIPPED (`main`)** | `.vsdx`, `.drawio`, `.svg`, Office DrawingML read/render, strict ZIP/XML/recursion/pixel budgets, fuzz targets, 100% green cross-platform CI. |
| **Phase 2** | Interactive Diagram Editing & Native Save/Export | **NEXT** | Editable scene graph (`EditSession`, undo/redo), shape/connector/text creation & direct manipulation (move, resize, rotate, group, align, snap, z-order, style inspector), native `.drawio` & sanitized `.svg` save, high-DPI PNG/SVG export, CLI subcommands. |
| **Phase 3** | Smart Connectors, Stencil Libraries & Auto-Layout | Planned | Orthogonal/curved auto-routing connectors with port attachment & obstacle avoidance, flowchart/UML/cloud/org-chart stencil packs, Sugiyama/tree/grid auto-layout, multi-page tabs. |
| **Phase 4** | Round-Trip `.vsdx` Authoring & Vector Precision Tools | Planned | Native `.vsdx` OPC package writer preserving untouched Visio masters/themes, Bezier pen/node editing, boolean path operations (union/subtract/intersect), layers panel, grids/rulers. |
| **Phase 5** | Suite Integration & Print/Export Parity | Planned | Embeddable live diagrams in `Nosos`, `Shara2e7`, and `Wathaeq`; PDF vector export; presentation/print tiling; keyboard-first accessibility & full Arabic UI localization. |
