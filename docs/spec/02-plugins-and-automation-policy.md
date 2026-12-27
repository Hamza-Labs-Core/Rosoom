# ADR 02 — Third-Party Plug-ins, Visio VBA Macros, and Rosoom's Safe Offline Automation Boundary

**Status:** Accepted & Shipped (`#127`, alongside `#122` & `#123`)  
**Applies to:** `rosoom-core` (`policy`, `formats::drawio`, `formats::visio`, `preserve`, `import`, `compare`) and `rosoom-slint`

## Context

Enterprise and engineering diagrams created in **diagrams.net / draw.io** or **Microsoft Visio** occasionally carry embedded executable extension hooks:

1. **draw.io / diagrams.net files (`.drawio`, `.dio`, `.xml`, embedded `.svg` / `.png`):**
   - Root `<mxfile>` or `<diagram>` attributes such as `plugins="sql;replay"` or `customPlugins="https://..."`.
   - Child `<plugin .../>` elements inside `<mxfile>`.
   - Inline HTML `<script>` blocks inside `html=1` cell labels (`value="..."` / `label="..."`), or `javascript:` pseudo-URLs on cell `link` attributes.
2. **Macro-enabled Visio OPC packages (`.vsdm`, `.vssm`, `.vstm`, or `.vsdx` containing VBA streams):**
   - Binary OLE/VBA streams (`visio/vbaProject.bin`, `visio/vbaProjectSignature.bin`, `visio/vbaData.xml`, and `visio/_rels/vbaProject.bin.rels`) advertised via `application/vnd.ms-office.vbaProject` content types and `http://schemas.microsoft.com/office/2006/relationships/vbaProject` relationships.

Users opening shared diagrams expect three guarantees simultaneously:
- **Zero arbitrary code execution or network exfiltration:** Opening, viewing, comparing, or editing an untrusted diagram must never run JavaScript, VBA, shell commands, or remote script fetches.
- **Transparent honesty:** Users should never wonder why a plug-in behavior or Visio macro button did not run; Rosoom must explicitly tell them in English or Arabic.
- **Non-destructive round-trip collaboration:** Teams working across draw.io, Visio, and Rosoom need to edit shapes, labels, and connectors in Rosoom and save without silently stripping colleagues' plug-in declarations or signed `vbaProject.bin` streams.

## Decision

### 1. Never Execute Arbitrary Plug-ins, Scripts, or VBA Macros

Rosoom **permanently declines** embedding a JavaScript runtime (V8/QuickJS/WebView) or a VBA interpreter, and never fetches external plug-in URLs:

- All XML parsers disable DTDs (`allow_dtd: false`) and enforce strict byte, node-count, and ancestor-depth budgets.
- HTML labels are parsed exclusively by Rosoom's allow-listed structural/text formatter (`rosoom_core::label`), never evaluated in a DOM or browser engine.
- Cell hyperlinks are restricted to validated `http://` and `https://` web addresses (`web_link` in `rosoom-slint`) and require explicit user confirmation before opening in the OS browser; `javascript:`, `data:`, and `file:` URIs are inert.
- Visio `vbaProject.bin` streams are treated strictly as opaque bytes.

### 2. Detect, Announce Accessibly in EN/AR, and Preserve Losslessly on Save

When opening any file, `rosoom_core::policy::ScriptNotice::detect` performs a zero-network, memory-bounded scan:

- **Fast path:** A zero-allocation ASCII case-insensitive byte pre-scan skips clean `.drawio` files (including 2,000-shape benchmark diagrams) in microseconds.
- **Deep inspection (when candidate tokens are present):** Unpacks `<svg content="...">` wrappers and deflate-compressed `<diagram>` payloads within `formats::USUAL` budgets to extract `plugins`, `customPlugins`, `<plugin>`, HTML `<script>`, and `javascript:` links; inspects ZIP central directories and `[Content_Types].xml` for `vbaProject.bin` and macro-enabled Visio extensions (`.vsdm`, `.vssm`, `.vstm`).
- **Accessible bilingual UI notice:** When inert plug-ins, scripts, or macros are present, `EditorWindow` displays `PolicyNotice` in English or Arabic (with Unicode First-Strong BiDi isolates `\u{2068}...\u{2069}`, live screen-reader announcement via `AccessibleLiveness.polite`, and `<kbd>F6</kbd>` / `<kbd>Esc</kbd>` keyboard dismissal) stating clearly that **plug-ins and macros are kept untouched in the file on save and never executed**.
- **Byte- and attribute-preserving round-trip:**
  - For `.drawio`, `preserve::Around` and `preserve::Origin` retain `<mxfile>` attributes (`plugins=...`, `customPlugins=...`), child `<plugin>` elements, and untouched cell attributes verbatim on save.
  - For Visio packages (`.vsdx`, `.vsdm`, `.vssm`, `.vstm`), `DiagramSession::write_vsdx` copies `visio/vbaProject.bin`, `visio/vbaProjectSignature.bin`, `visio/vbaData.xml`, and `visio/_rels/vbaProject.bin.rels` byte-for-byte from the original archive, preserves `macroEnabled` main content types, and emits the `vbaProject` relationship and content-type declarations intact.

### 3. Safe Built-In Offline Automation Boundary

Instead of untrusted imperative plug-in code, Rosoom ships audited, deterministic, memory-bounded **pure-Rust offline automation** compiled directly into `rosoom-core` (`#![forbid(unsafe_code)]`, WASM `< 4.00 MiB` compatible):

| Need commonly solved by draw.io plug-ins / macros | Safe built-in Rosoom capability |
|---|---|
| Generating diagrams from schemas or text specs (`sql`, `mermaid`, `plantuml` plug-ins) | Built-in **Diagram from text** (`SQL`, `PlantUML`, `Mermaid`) in `rosoom-core` |
| Dynamic metadata templating (`placeholders` / `tags` plug-ins) | Built-in `%variable%` shape/page/file data placeholders (`Ctrl+M`) and multi-layer visibility/locking |
| Bulk label refactoring & accessibility auditing | Multi-page **Find and replace** (`Ctrl+H`) and **Read diagram and check accessibility** (`Shift+F9`) |
| Automatic graph arrangement | Deterministic Sugiyama layered, tree, org-chart, and RTL/LTR **Auto-layout** (`Ctrl+Shift+A`) |
| Revision diffing (`replay` / external diff scripts) | Non-destructive multi-page **Compare diagram versions** (`rosoom_core::compare`, `Ctrl+Shift+B`) |
| Migrating boards from other tools | Pure-Rust offline importers (`rosoom_core::import`) for **Excalidraw**, **GraphML** (yEd & standard), **Gliffy**, **Lucidchart**, and **Miro** |

## Consequences

- **Security & privacy:** Zero attack surface from malicious diagram scripts, macro viruses, or remote plug-in beacons; 100% offline execution.
- **Interoperability:** Files authored with draw.io plug-ins or Visio VBA macros remain intact after editing and saving in Rosoom.
- **Maintainability & binary size:** Zero scripting engine dependencies; `rosoom-core` continues compiling cleanly for `wasm32-unknown-unknown --no-default-features` well under the `4.00 MiB` WASM budget.
