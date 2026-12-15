# Review reproductions

Baseline commit `9a322ba`. The original 30 review tests produced 19 failures in core and four in render. The remaining seven already passed. The additional render regressions and the ZIP size fixture failed separately. The selected messages below are from those baseline runs.

| Case | Failure or observed result |
|---|---|
| SVG transform | `alpha_runs.rs:189:51` and `called Option::unwrap() on a None value` |
| Numeric scan and local references | `accepted <text dx='1e30'>a</text>` and `reference chain` |
| Device work | `uncharged SVG coverage` and `uncharged horizontal strokes` |
| ZIP | `forged compressed size accepted` and, with strict duplicate rejection, `duplicate central directory filename accepted` |
| Coordinates | `extreme EMU`, `subpixel page accepted`, Visio left 18384 instead of 144 |
| Connectors | `horizontal line preset: invalid preset frame` and `edge attached to an edge: missing endpoint` |
| DrawingML | `two pictures: duplicate or excessive shape geometry`, `unexpected default markers`, `gradient angle ignored`, `noFill shape painted as Some(Solid([255, 0, 0, 255]))` |
| Vertex and text | `zero-width text cell: invalid vertex`, `a long label should be truncated, not fatal: invalid label`, `one overflowing label should not blank the page: line limit` |
| Stroke and markers | `long dashed edge: dash budget`, `clamp hostile line widths instead of failing the page: invalid stroke`, `arrow drawn pointing the wrong way (wings beyond the tip)` |
| Edge labels | `edge label lost` and `edge label rendered as an extra shape` |
| Shape adjustments | `ignored adjustments ["curvedConnector3", "curvedConnector4", "curvedConnector5", "leftRightArrow", "upDownArrow"]` |
| Flowcharts | `plain rectangles ["AlternateProcess", "PredefinedProcess", "InternalStorage", "Preparation", "MagneticTape", "MagneticDisk", "MagneticDrum", "Display"]` |
| Paragraphs and links | `paragraphs merged: ["مرحبابالعالم"]`, `root link leaked`, `internal part listed as external: ["rId2"]`, `package-internal picture reported external: ["Pictures/1.png"]` |
| Visio and ODF placement | `group child placed at local coordinates`, `shape at top of A4 page lands above the canvas`, `draw:transform ignored` |
| API and Slint compile tests | `cannot find function preset_geometry in this scope`, `no field role on type &mut rosoom_core::Shape`, `no method named get_zoom found for struct ViewerWindow` |

Run `cargo test --release --locked -j 4 --no-fail-fast` to exercise the review tests, bounded inputs, raster comparisons, geometry and UI interactions. The security fixtures use reduced input sizes when the same budget can be reached with less work. The SVG scale test accepts a parse or render error and fails on an escaping panic.
