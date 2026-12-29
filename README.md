<img src="assets/logo.svg" alt="Rosoom logo" width="64" height="64">

# Rosoom · رسوم

[![Made with Slint](https://slint.dev/logo/MadeWithSlint-logo-light.svg)](https://slint.dev)

رسوم means “drawings”. Rosoom is a Rust diagram editor and attachment viewer for Arabic and mixed-direction documents. The first host is Bareed desktop. The attachment viewer is also designed for Bareed Mobile. The scene model is shared with slide and chart consumers.

![Rosoom showing an Arabic review flow in light mode](docs/light.png)
[Dark mode](docs/dark.png) · [Sample diagram](docs/example.drawio)

## Run

```sh
cargo build --release --locked -j 4
cargo test --release --locked -j 4
cargo run --release --locked --bin rosoom -- docs/example.drawio
```

The file opens in the editor. Omit the filename for a blank diagram. A file the editor cannot take, such as a Visio drawing or a plain SVG, opens in the same window as view only: its pages, zoom and dark appearance work, and nothing can change or save it. A link in it shows its whole address and asks before the browser opens it. A file marked as locked in draw.io opens the same way, and **Edit** asks before you change it. It stays locked after you save. **Open** in the File menu (Ctrl+O) opens another file, and asks first when there are unsaved changes. To write a picture of the window instead, append an output PNG path and optionally `dark`.

## Desktop editor

Run `rosoom` for a blank diagram or `rosoom docs/example.drawio` to edit a copy. `rosoom edit` and `rosoom --edit` do the same.

* Click a preset to insert it. Drag the selection or one of its eight handles, or enter precise values in the inspector. Labels update as you type. Press Enter to commit a numeric field. Shift-click additional shapes to align them.
* Choose **Connect** and click a source port and a target port. Click the line to change its stroke, label or arrowheads. Click either arrowhead control to cycle through none, triangle, open, diamond and oval. The orthogonal router accounts for both endpoint boxes. Other shapes may intersect the route.
* Use **V** to select, **C** to connect, **R/O/D/T** to add a rectangle, ellipse, diamond or text box, and **Delete** to remove a selection. Use **Ctrl+Z** and **Ctrl+Y** or **Ctrl+Shift+Z** for history.
* The window has the Maktab title bar. Its app button switches to other Maktab apps on this device, **File** starts, opens and saves diagrams, and the command field (**Ctrl+K**) searches and runs the editor's commands. **Help** (**F1**) opens the user guide in the app, and **Settings** (**Ctrl+,**) has the language, the theme and dark pages, one choice for all Maktab apps that use the shared Settings. Drag the empty bar to move the window and double-click it to maximize or restore. On Windows 11, hovering the maximize button shows the snap layouts.
* The rail toggles the shape and page library, grid and inspector. Use the wheel or zoom stepper to zoom, then click the percentage to fit.
* Labels with draw.io placeholders such as `%project%` show their values, from the shape, the layer or the file, on screen and in SVG and PNG exports. The name stays in the label when you edit it. `%page%`, `%pagenumber%` and `%pagecount%` work too. `%date%`, `%time%` and `%filename%` are not filled yet. Rosoom keeps the variables and settings of a file when it saves.
* **Ctrl+S** saves all pages to the open file, in its own format (`.drawio`, `.dio`, `.xml`, `.vsdx`, `.odg`, `.fodg`, `.svg`, `.mmd` or `.dot`). The new version is written beside the file, read back and only then put in its place. **Ctrl+Shift+S** or **F12** opens **Save as** for a new filename in any of these formats. If saving would discard something, a dialog names it, and you can save a copy, replace the file or cancel. The same dialog asks when another program changed the file. If a save was cut short, Rosoom offers the other version once, the next time you open the file. **Export** creates a new file and leaves the dirty state alone. Choose a `.drawio` or `.odg` extension for the whole diagram or `.svg` or `.png` for the current page. `rosoom plan.odg plan.mmd` converts a file without a window. Relative paths use the working directory.
* **Print** (**Ctrl+P**) shows the sheets before they are printed or saved as a PDF. Print this page or all of them, on one sheet or as a poster of several sheets, with an overlap for gluing. The PDF keeps text that can be searched and copied, shapes, links and the colors of the drawing, also when the window is dark.

Editable import accepts diagrams.net XML with supported presets, including compressed pages. In the editor, HTML labels appear as plain text, gradient fills use their base color and unconstrained endpoints attach to nearby cardinal ports. Nested shapes are positioned in page coordinates. Saving keeps untouched cells, groups, styles, tooltips and page backgrounds. A group keeps its own label, which can be edited, and its turn. A drawing with parts outside these limits opens view only, and the window says why. New files never replace one that is already there, also on USB sticks without hard links.

## Architecture

* **rosoom-core** owns the parsers and the ordered display list. `parse(&[u8])` returns a `Document` with pages and inert external references. Page coordinates are CSS pixels measured from the top left. Items can be paths, connectors, text, transformed groups, unresolved resources or validated usvg trees. There is no windowing dependency.
* **rosoom-render** paints onto tiny-skia pixmaps. It delegates SVG subtrees to resvg. `render` fits the page and `viewport` accepts a device transform for a fixed-size surface. `TextEngine::layout` returns positioned vector items. `LocalText` uses nosos-text for bidirectional layout, shaping, wrapping and glyph outlines. The default `bundled-fonts` feature supplies the desktop fonts.
  * For a WASM build without embedded fonts, disable default features on `rosoom-render`. Before laying out labels, use `rosoom_render::FontRegistry::default().register(...)` to register trusted Carlito and Noto Naskh Arabic bytes at weight 400. Registration is process-wide. With an empty registry, `LocalText.layout` returns an error and page rendering skips affected labels.
  * SVG text uses a separate usvg font database. On WASM, supply trusted bytes through `rosoom_core::SvgFonts::from_bytes` and parse the SVG with `SvgFonts::parse`.
* **rosoom-slint** uses Slint 1.19.1 with the software renderer. `editor(path)` opens the window of the app. To show drawings inside another app, import [RosoomViewer](rosoom-slint/src/viewer.slint) in a host component and paint its pages with `frame(page)`. The viewer uses Maktab-Kit controls, so compile it with the kit as the `@maktab-kit` library path (see `rosoom-slint/build.rs`) and put a `TooltipLayer` last in the host window. Supply an image, zero-based `page`, and labels in document order. Respond to `request-page` and map normalized `hit-link` coordinates through `Page::hit`. Treat all returned strings as untrusted. Cached frames stay visible during pan and zoom. `frame` runs on the calling thread. For sharp zoom, handle `request-detail` with `viewport_cancellable` and set `detail` to the new canvas raster. Call `fit()` after successful page changes.

## Shape API for Shara2e7 and Jadawel

Use `rosoom-core` alone for geometry. Preset names are case-sensitive DrawingML tokens. Keep all layers in order, including detail strokes. The [catalogue fixture](rosoom-render/tests/presets.txt) covers 187 names. Rosoom uses betteroffice-drawingml and embedded ECMA-376 guides. `preset_geometry` returns the layers, `text_rect`, and `sites` with coordinates and outward angles. The guide and path data in [presets.xml](rosoom-core/src/presets.xml) is a subset of presetShapeDefinitions.xml from rust-office-art 0.1.9 ([notice](docs/preset-data-license.txt)). Adjustments are raw DrawingML guide values. For example, 25000 means 25% on a fractional guide. Distances in Office XML convert at 9525 EMU per pixel.

```rust
use rosoom_core::{Box2, Item, Page, preset};

fn slide() -> anyhow::Result<Page> {
    let mut page = Page::new("مخطط", 960., 540.);
    let bounds = Box2::new(64., 84., 240., 90.);
    for mut layer in preset("roundRect", bounds, &[("adj", 25000.)])? {
        layer.recolor([194, 236, 226, 255]);
        page.items.push(Item::Shape(layer));
    }
    Ok(page)
}
```

Use `Item::Connector` with endpoints and intermediate points for routed lines. `Stroke` controls width, caps, joins, miter limit, dash phase and lengths. Enable `start_arrow` or `end_arrow` and set the corresponding kind. `arrow_size` is a multiple of the stroke width. `Shape::recolor` preserves the `PresetPathFill` shading role. `Shape::rule` selects the winding or even-odd fill rule. `Fill` supports solid RGBA, linear gradients (`Fill::angled` takes degrees), radial gradients, hatching and premultiplied RGBA images, tiled or stretched. Wrap children in `Item::Group` to apply an affine transform with `opacity` and an optional path clip. `TextBox` supports horizontal alignment, vertical anchor, insets, font selection, emphasis, bidi direction, eastern digits and clipped layout. For imported slide or spreadsheet content, pass a namespace-complete shape XML fragment to `parse`. Pass a fragment and its relationship part to `parse_drawingml` when resolving external links. The host owns theme resolution.

## Format coverage

| Input | Working subset | Limits |
|---|---|---|
| SVG | usvg paths, basic geometry, transforms, text, linear and radial gradients, bounded local `use` and gradient references, basic rectangular link bounds | Group opacity uses bounded layers. Clip paths, masks and markers are omitted. Patterns use a neutral solid approximation. Stylesheets, filters, dashed strokes and nested viewports are unsupported. Images become placeholders. |
| draw.io | mxGraphModel, mxfile, multiple pages, raw DEFLATE + Base64, embedded SVG content and PNG mxfile tEXt/zTXt chunks, common vertices, labels, links, gradients, dashed edges, arrows and waypoints | HTML stripped to text. Approximate perimeter routing, limited group offsets and style support. Unknown stencils can become placeholders. |
| Visio VSDX | Pages by their links, backgrounds, drawing scale and hidden layers. Shapes with what they take from masters and style sheets, all geometry rows (lines, arcs, ellipses, splines, NURBS, Bezier curves), turns, flips and nested groups, connectors with their own route, the colors, fills, lines and text looks of the theme with its variants, gradients, the hatch patterns 2 to 24, shadows of shapes and groups, dashes and arrowheads, PNG, JPEG, GIF and BMP pictures, text blocks whose words keep their own font, size, color, bold, italic and underline and whose paragraphs keep their own alignment and direction, with the Latin and Arabic fonts of the theme | Written values are used; only products of a width or height are calculated for shapes that take them from a master. Square gradients are round, and arrowheads are the nearest of Rosoom's. Bullets, indents, paragraph spacing, letter case, raised and struck-through letters are left out, and justified text is not stretched. Oblique shadows are plain ones, and a soft shadow is made of a few outlines. A page has at most 2,000 shadows, which have a limit of their own, so no shape is left out for one. Shadows of text and pictures, inner shadows and other effects are left out. A theme that the file names but does not have, EMF and WMF pictures, embedded objects and ink are left out and listed in `Document::unshown`. |
| ODG, OTG, FODG | Read and written. ZIP packages and flat files, pages, layers, groups, metric dimensions, affine transforms, styles, shapes, connectors with glue points and markers, pictures, right-to-left text. A file written here also has the draw.io diagram, which is used while the drawing is unchanged, so nothing is lost | Text of a shape has one look. A drawing from another program loses what only that program knows when it is written anew. |
| Mermaid (`.mmd`) and Graphviz (`.dot`, `.gv`) | Read and written. Shapes, groups, labels, colors, links, connectors and arrows, one group or graph for each page. Graphviz keeps positions | No positions in Mermaid. Pictures, data, comments, layers and part of the look are left out. Lines that are not known are counted and listed. |
| DrawingML | prstGeom, sp, cxnSp, spPr, grpSp, spTree and wsDr fragments, val adjustments, extents, flips and rotation, sRGB fills, gradient stops and angle, hatch and arrows | No custom paths from custGeom, inherited themes, rich runs, complete group transforms or full PPTX/XLSX import. Some styles and preset shading are approximated. |

## Attachment boundaries

Inputs are capped at 80 MiB, PNG files at 8 MiB. Draw.io XML allows 16 MiB of structure and 144,000 XML nodes, with 24,000 cells per page plus the root and default layer. The default XML budget for other formats is 2 MiB and 30,000 nodes. XML depth is limited to 64 levels and DTDs are disabled. Standalone SVG has a 32 KiB, 2,000-node profile. Both usvg image resolvers are disabled. No referenced file, remote font, stencil or URL is fetched. The host can inspect `Document::external`, `Item::Placeholder` and page links. Unsupported active content is rejected. One XML element can have 4,096 attributes and know 64 namespaces. A page or master of a Visio drawing can have 32 MiB, a page 3 million nodes and attributes, all masters and backgrounds together 4 million, the whole file 12 million, and a picture 16 MiB. Up to 20,000 shapes of a Visio file are drawn, and up to 2,000 more as plain boxes.

A ZIP entry is unpacked when it is needed. Limits include 20,000 entries, 256 MiB unpacked for one file and 64 pages. Absolute paths, parent traversal, backslashes, symlinks and drive prefixes are rejected. The renderer limits a surface to 8,388,608 pixels and either side to 8192. It bounds clip nesting, tile sizes, path work and visible coverage. Costly dashes fall back to solid strokes. Excessive outline work returns an error. Text clips use only the visible area of the text box. Cancellation is cooperative between items and SVG nodes. Panic recovery requires unwinding. Imported SVG filters and blur are disabled. Hosts should parse and rasterize attachments off the UI thread. Public scene constructors are for trusted application code.

Run `cargo +nightly fuzz run attachment` with cargo-fuzz on a supported sanitizer platform. The target parses bytes and renders bounded previews. The PNG goldens use synthetic XML. The Arabic golden uses fonts bundled by nosos-text. Set `ROSOOM_BLESS=1` only when intentionally refreshing them. CI builds and tests on Windows, macOS and Linux and runs a bounded attachment fuzz job on Linux. See the [review reproductions](docs/review.md) and [follow-up regressions](docs/rereview.md).

## New version

1. Set the same `version` in the `Cargo.toml` of `rosoom-core`, `rosoom-render`, `rosoom-sets` and `rosoom-slint`.
2. Update both lock files. `fuzz` has its own, and CI stops when either is out of date:

   ```sh
   cargo update --workspace
   cargo update --workspace --manifest-path fuzz/Cargo.toml
   ```

3. Write the release notes in English and Arabic as `packaging/notes/vX.Y.Z.md`. The release takes its text from there.
4. After the merge, tag the commit on `main` as `vX.Y.Z`. The tag builds, signs and publishes the release.

## License

Rosoom is licensed under [MPL-2.0](LICENSE). Slint is used under its royalty-free license. Applications embedding rosoom-slint must comply with Slint’s license terms. Dependencies retain their own licenses. Include the [SIL Open Font License notices](docs/font-licenses) for the fonts bundled by nosos-text when distributing the viewer. The Linux build also contains the Cantarell typeface ([SIL Open Font License](docs/font-licenses/Cantarell-OFL.txt)), for the title of a window that the system draws no frame for. The app interface embeds the Alexandria typeface ([SIL Open Font License](docs/font-licenses/Alexandria-OFL.txt)), which is used only for menus, toolbars, panels and dialogs; diagram content keeps its own fonts. Some icons of the window are adapted from Tabler Icons ([MIT License](packaging/TABLER-LICENSE.txt)). The optional license choices for r-efi include MIT and Apache-2.0. Rosoom uses the permissive option.

The bundled Kubernetes resource icons are distributed under the [Apache License 2.0](assets/kubernetes/LICENSE). See the [icon source register](docs/icon-sources.md). Run `rosoom --kubernetes-license` to print the license from the installed executable. The general, arrow, basic and flowchart shapes follow the proportions of [draw.io](https://github.com/jgraph/drawio), which has the same license. Right-angled lines without bends in draw.io files follow its routes.
