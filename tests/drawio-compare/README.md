<!-- SPDX-License-Identifier: MPL-2.0 -->
# Rosoom vs draw.io Quality Comparison Suite

This directory defines the fixed `.drawio` benchmark suite used by the Linux CI job (`drawio-compare`) to measure how closely Rosoom's headless renderer matches official draw.io Desktop exports.

## Contents

- `fixtures/`: Self-contained `.drawio` files authored for this repository (MPL-2.0), covering basic shapes, connector routing styles, obstacle avoidance, parallel edges, line jumps, arrowheads, edge labels, gradients, shadows, glass/sketch effects, opacity, crisp thin lines, embedded data-URI images, Arabic RTL workflows, `light-dark` / adaptive colours, entity tables and pools as Rosoom writes them, straight lines between shapes that only partly face each other, and short and long thick arrows, markers without a fill, and a rounded line that jumps over another.
- `external.json`: Pinned URLs and SHA-256 digests for real-world diagrams from [`jgraph/drawio-diagrams`](https://github.com/jgraph/drawio-diagrams) (Apache-2.0). These files are fetched at test time and are never committed to this repository.
- `docs/example.drawio` is also included in every comparison run.

## Scoring Metrics (0 to 100)

Each diagram is rendered at 1:1 scale with a 16 px border by both Rosoom (`rosoom-render` example `render_drawio`) and official draw.io Desktop (`drawio --export --format png`), aligned by bounded integer translation without rescaling, and scored on four dimensions:

1. **Shape edges (`shape_edges`)**: Boundary F1 (1 px and 2 px tolerance) on non-text, non-connector shape edges.
2. **Line paths (`line_paths`)**: Boundary F1 (2 px and 4 px tolerance) on isolated connector strokes, curves, jumps, and arrowheads. The draw.io picture for it keeps the gap that a line has at its label (unless the file says `labelBackgroundColor=none`), without the letters.
3. **Text position (`text_position`)**: Spatial occupancy F1 of horizontally closed text-line bands (6 px and 12 px tolerance). Glyphs are never compared pixel-by-pixel because fonts differ across renderers.
4. **Colour (`colour`)**: Per-pixel colour accuracy in non-edge foreground interiors blended with quantized 3D RGB palette histogram intersection.

## Running Locally

```bash
python3 tools/drawio-compare/test_compare.py -v
python3 tools/drawio-compare/compare.py fetch --external tests/drawio-compare/external.json --out /tmp/drawio-cmp/external
python3 tools/drawio-compare/compare.py prepare-variants \
  --in-dir tests/drawio-compare/fixtures \
  --in-dir /tmp/drawio-cmp/external \
  --extra-file docs/example.drawio \
  --out-dir /tmp/drawio-cmp/variants
cargo run --release --locked -p rosoom-render --example render_drawio -- \
  --batch /tmp/drawio-cmp/variants/full /tmp/drawio-cmp/rosoom --border 16 --scale 1
```

Then run `drawio --export --recursive --format png --border 16 --scale 1` on each variant folder (`full`, `notext`, `lines`) and score with:

```bash
python3 tools/drawio-compare/compare.py score \
  --rosoom-dir /tmp/drawio-cmp/rosoom \
  --drawio-dir /tmp/drawio-cmp/drawio \
  --out-dir /tmp/drawio-cmp/report
```
