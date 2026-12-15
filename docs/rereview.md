# Follow-up review of 81498d2

The initial release run failed 33 of 35 parsing and rendering checks. The PNG and worker regressions failed separately. The first two label cases depended on font wrapping and passed on this machine. A deterministic TextEngine that emits an outline extending 20 page units beyond the parsed box made both fail. The tests now exercise the same clip path on every platform.

| Regression | Observed before the fix |
| --- | --- |
| Duplicate local references | `duplicate SVG id accepted` |
| One wide 320-waypoint edge | `wide zigzag work unbounded` |
| Padded PNG metadata | `padded zTXt accepted` |
| Overflow at group depth three and 64 labels | `clip memory budget`, `overflowing labels silently dropped` |
| draw.io, ODG, Visio and DrawingML siblings | `invalid number`, `invalid float literal`, `ODF transform`, `extreme aspect`, `inch limit`, `EMU limit`, `invalid digit found in string` |
| Gradient composition | `accepted scale(10000) scale(10000)` |
| Hidden opacity groups and interruption inside a large fill | `render coverage limit`, `no cancellation inside large gradient` |
| Zoom and large SVG frames | `render coverage limit` |
| SVG scanning | `invalid SVG number`, `external cursor hidden`, `accepted rotate` |
| SVG export effects | `SVG compositing layer disabled`, `unsupported SVG element clipPath`, `unsupported SVG element marker`, `unsupported SVG element mask`, `unsupported SVG element pattern` |
| Connector paint | `painted invisible line` |
| Slint worker | `stale detail status` |
| Nosos interface | `expected Caret, found usize`, `expected Option<usize>, found usize`, missing `max_lines` |

Run `cargo test --release --locked -j 4 --test rereview --test worker --test zip_bounds` to repeat the focused checks. The stroke fixture exercises the per-operation limit with a single edge. The cancellation test uses a callback counter during SVG painting to avoid machine-dependent timing assertions.
