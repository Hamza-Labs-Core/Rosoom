# Not supported yet

Rosoom does not have these features in this version.

- **Save directly in OpenDocument or legacy Visio formats.** Saving writes `.drawio` (or `.vsdx` for Visio XML drawings). Imported `.odg`, `.vsd`, `.vstx` and `.vstm` diagrams save as `.drawio` without modifying the original file. SVG, PNG, JPEG and WebP are for export. See [Open and save](02-open-and-save.md).
- **Run macros.** VBA and Basic macros in `.vssm`, `.vstm`, `.vsd` and `.odg` files are never executed. Rosoom shows a notice when unexecuted macros are present.
- **Edit or save a view-only drawing.** SVG files without an embedded diagram and some `.drawio` files open for viewing. See [A file opens view only](11-fix-problems.md#a-file-opens-view-only).
- **Show everything in a Visio or OpenDocument drawing.** Square gradients and some arrowheads look simpler than in Visio or LibreOffice Draw. Text shows without bullets, indents, spacing between paragraphs, raised or lowered letters, and lines through words. Justified text is not stretched, and text that Visio shows in capitals only by its format appears as it was typed: "ORDER" can show as "Order". A shadow that leans shows as one straight behind the shape. Shadows of text and pictures, shadows inside a shape, and other effects are not shown. Pictures in EMF, WMF or SVM format, external linked pictures, 3D scenes, animations and media, form controls, custom shape equations, skewed transforms, objects of other programs, ink and unreadable legacy binary records are omitted and listed in the status bar.
- **Open FODG files** (`.fodg`). The **Open** dialog does not offer them.
- **Open a file larger than 80 MB, or make more than 64 pages.**
- **Format only a part of a label.** Changes under [Text](04-change-properties.md#text) are for the whole label.
- **Replace text in the diagram.** You can [find](05-select-copy-and-align.md#find-a-shape-or-a-connector) it.
- **Show the date in a form of your own**, such as `%date{dd.mm.yyyy}%`. It stays in the label as it is written.
- **A list of recent files.**
- **Change the words of a very long label with formatting.** Rosoom reads the first 4,096 bytes of its text. The label stays as it is in the file.
- **Format only some words in the label of a connector or in a table cell.** The whole text changes.
- **Accessibility tags in a PDF.** A PDF made from the print window has none.
