# Editable diagram gallery

Each file contains four 1440 × 900 pages. The first two pages use a light background and the next two use a dark background. Each pair starts with English and follows with Arabic.

| File | What to inspect |
| --- | --- |
| [Company structure](organization.drawio) | Three departments, shared branch lines and two-line role labels |
| [Online shopping](uml.drawio) | An actor, three use cases and three classes with separate attributes and methods |
| [Order management](database.drawio) | Primary and foreign keys and five one-to-many relationships |
| [Issue resolution](swimlanes.drawio) | Eight steps across three teams with mirrored lane headers |
| [Request review](flowchart.drawio) | Approval decision and revision loop |
| [Appointment booking](sequence.drawio) | Four participants and eight ordered messages |
| [Workshop planning](mind-map.drawio) | Four topics and eight supporting ideas |
| [Shared workspace](floor-plan.drawio) | Office layout with movable furniture and open doorways |
| [Product launch](timeline.drawio) | Six milestones in reading order |
| [Orders network](network.drawio) | Public and private subnets with separate data stores |
| [Orders cluster](kubernetes.drawio) | Ingress, service and three pod replicas |

The Arabic pages mirror the diagram. Identifiers and method names keep their original spelling. Labels, table rows and dividers are individually editable cells. Drag a database table by its header to move its keys and fields together. Relationships stay attached.

Run `cargo run -p rosoom-render --example gallery -- pictures 2` to render all variants at 2880 × 1800. Omit the last argument for the original size. The gallery example accepts an output directory and writes one PNG per page. It loads the local variable Alexandria font, checks that the editor can reopen the saved files and fails if the renderer reports a partial frame. The gallery regression test also checks connector clearance and the saved relationship markers.

Use `rosoom_core::templates::BUILTINS` to search the offline catalog. Each entry exposes `drawio(arabic, dark)` for a preview and `instantiate(arabic, dark)` for a fresh one-page editing session. The host owns the untitled document and its save destination.
