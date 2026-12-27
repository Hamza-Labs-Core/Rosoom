# Not supported yet

Rosoom does not have these features in this version.

- **Save as another file type.** Saving writes `.drawio` or Visio packages. SVG, PNG, JPEG and WebP are for export. See [Open and save](02-open-and-save.md).
- **Run third-party plug-ins, scripts or VBA macros.** Rosoom never executes draw.io JavaScript plug-ins, `<script>` tags or Visio VBA macros, and keeps them untouched in the file when you save. See [Plug-ins, macros and safe automation](02-open-and-save.md#plug-ins-macros-and-safe-automation).
- **Import vendor-only embeds from whiteboard tools.** Web embeds, hosted videos and proprietary smart tables in Excalidraw, Gliffy, Lucidchart or Miro exports are skipped and listed when you open the file.
- **Edit or save a view-only drawing.** SVG files without an embedded diagram and some `.drawio` files open for viewing. See [A file opens view only](11-fix-problems.md#a-file-opens-view-only).
- **Show everything in a Visio drawing.** Square gradients and some arrowheads look simpler than in Visio. Text shows without bullets, indents, spacing between paragraphs, raised or lowered letters, and lines through words. Justified text is not stretched, and text that Visio shows in capitals only by its format appears as it was typed: "ORDER" can show as "Order". A shadow that leans shows as one straight behind the shape. Shadows of text and pictures, shadows inside a shape, and other effects are not shown. Pictures in EMF or WMF format, objects of other programs and ink are not shown.
- **Open FODG files** (`.fodg`). The **Open** dialog does not offer them.
- **Open a file larger than 80 MB, or make more than 64 pages.**
- **Format only a part of a label.** Changes under [Text](04-change-properties.md#text) are for the whole label.
- **Replace text in the diagram.** You can [find](05-select-copy-and-align.md#find-a-shape-or-a-connector) it.
- **Show the date in a form of your own**, such as `%date{dd.mm.yyyy}%`. It stays in the label as it is written.
- **A list of recent files.**
- **Change the words of a very long label with formatting.** Rosoom reads the first 4,096 bytes of its text. The label stays as it is in the file.
- **Format only some words in the label of a connector or in a table cell.** The whole text changes.
- **Checking the spelling of languages other than Arabic and English, and grammar.** Only Arabic and English words are checked.
- **Accessibility tags in a PDF.** A PDF made from the print window has none.
