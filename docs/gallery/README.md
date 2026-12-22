# Editable diagram gallery

Each file contains four 1440 × 900 pages. The first two pages use a light background and the next two use a dark background. Each pair starts with English and follows with Arabic.

| File | What to inspect |
| --- | --- |
| [Company structure](organization.drawio) | Three departments, shared branch lines and two-line role labels |
| [Online shopping](uml.drawio) | An actor, three use cases and three classes with separate attributes and methods |
| [Order management](database.drawio) | Primary and foreign keys and five one-to-many relationships |
| [Issue resolution](swimlanes.drawio) | Eight steps across three teams with mirrored lane headers |

The Arabic pages mirror the diagram. Identifiers and method names keep their original spelling. Labels, table rows and dividers are individually editable cells. To move a whole table, select its cells together.

The gallery example accepts an output directory and writes one PNG per page. It loads the local variable Alexandria font, checks that the editor can reopen the saved files and fails if the renderer reports a partial frame. The gallery regression test also checks connector clearance and the saved relationship markers.
