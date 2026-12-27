// SPDX-License-Identifier: MPL-2.0
//! Entity tables: the lines between rows and columns, and rows that stay
//! together while they are added, removed, moved and resized.
use rosoom_core::{
    Box2, Item, Page,
    edit::{DiagramPage, DiagramSession, RouteKind, TableText, Terminal, new_table_size},
    write::{write_drawio, write_svg},
};

const ROWS: [[&str; 3]; 3] = [
    ["PK", "id", "integer"],
    ["", "name", "text"],
    ["FK", "city_id", "integer"],
];

fn with_table(rtl: bool) -> (DiagramSession, u64) {
    let mut s = DiagramSession::new_blank(800., 600.).unwrap();
    let text = TableText {
        title: "Customer",
        rows: &ROWS,
        rtl,
    };
    let id = s.insert_table(0, 0, (100., 80.), &text).unwrap();
    (s, id)
}

fn node(p: &DiagramPage, id: u64) -> &rosoom_core::edit::DiagramNode {
    p.nodes.iter().find(|n| n.id == id).unwrap()
}

/// The texts of every row, from left to right.
fn texts(p: &DiagramPage, table: u64) -> Vec<Vec<String>> {
    let cells = |row| {
        let cells = p.table_cells(row).into_iter();
        cells.map(|c| node(p, c).label.clone()).collect()
    };
    p.table_rows(table).into_iter().map(cells).collect()
}

/// The rows fill the table below its title without a gap.
fn check_stack(p: &DiagramPage, table: u64) {
    let t = node(p, table).bounds;
    let mut y = t.y + 30.;
    for row in p.table_rows(table) {
        let b = node(p, row).bounds;
        assert!((b.y - y).abs() < 0.01, "{b:?} at {y}");
        assert_eq!((b.x, b.w), (t.x, t.w));
        let mut x = b.x;
        for cell in p.table_cells(row) {
            let c = node(p, cell).bounds;
            assert!(
                (c.y - b.y).abs() < 0.01 && (c.h - b.h).abs() < 0.01,
                "{c:?}"
            );
            assert!((c.x - x).abs() < 0.01, "{c:?} at {x}");
            x += c.w;
        }
        assert!((x - b.x - b.w).abs() < 0.01);
        y += b.h;
    }
    assert!((t.y + t.h - y).abs() < 0.01, "{t:?} ends at {y}");
}

fn reopened(s: &DiagramSession) -> DiagramSession {
    DiagramSession::from_drawio(write_drawio(s).unwrap().as_bytes()).unwrap()
}

fn table_of(p: &DiagramPage) -> u64 {
    let is_table = |n: &&rosoom_core::edit::DiagramNode| {
        p.table_part(n.id).is_some_and(|part| part.row.is_none())
    };
    p.nodes.iter().find(is_table).unwrap().id
}

/// The level and upright pieces of every shape that is only a line.
fn lines(page: &Page) -> Vec<[(f32, f32); 2]> {
    use rosoom_core::usvg::tiny_skia_path::PathSegment;
    let mut found = Vec::new();
    for item in &page.items {
        let Item::Shape(s) = item else { continue };
        if s.fill.is_some() || s.stroke.is_none() {
            continue;
        }
        let mut from = (0., 0.);
        for segment in s.path.segments() {
            match segment {
                PathSegment::MoveTo(p) => from = (p.x, p.y),
                PathSegment::LineTo(p) => {
                    found.push([from, (p.x, p.y)]);
                    from = (p.x, p.y);
                }
                _ => {}
            }
        }
    }
    found
}

fn has(lines: &[[(f32, f32); 2]], a: (f32, f32), b: (f32, f32)) -> bool {
    let near = |p: (f32, f32), q: (f32, f32)| (p.0 - q.0).abs() < 0.01 && (p.1 - q.1).abs() < 0.01;
    lines
        .iter()
        .any(|l| near(l[0], a) && near(l[1], b) || near(l[0], b) && near(l[1], a))
}

#[test]
fn a_new_table_has_rows_with_a_key_a_name_and_a_type() {
    for rtl in [false, true] {
        let (s, id) = with_table(rtl);
        let p = &s.pages()[0];
        check_stack(p, id);
        let mut first = ROWS[0].map(String::from).to_vec();
        if rtl {
            first.reverse();
        }
        assert_eq!(texts(p, id)[0], first);
        assert_eq!(node(p, id).label, "Customer");
        let (w, h) = new_table_size(3);
        assert_eq!(node(p, id).bounds, Box2::new(100., 80., w, h));
        // Rows and cells go with their table when everything is selected.
        assert_eq!(p.selectable(), [id]);
        let xml = write_drawio(&s).unwrap();
        for part in [
            "shape=table;",
            "childLayout=tableLayout;",
            "shape=tableRow;",
            "shape=partialRectangle;",
        ] {
            assert!(xml.contains(part), "{part}");
        }
        let again = reopened(&s);
        let p = &again.pages()[0];
        check_stack(p, table_of(p));
        assert_eq!(texts(p, table_of(p))[0], first);
    }
}

#[test]
fn one_undo_takes_a_new_table_away() {
    let (mut s, _) = with_table(false);
    assert!(s.undo());
    assert!(s.pages()[0].nodes.is_empty());
    assert!(!s.can_undo());
}

/// A table as draw.io writes it, with every line on, colored, and a stray
/// field nobody knows.
const FILE: &str = r##"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="t" value="T" style="shape=table;startSize=30;container=1;collapsible=0;childLayout=tableLayout;strokeColor=#FF0000;fillColor=#FFFFFF;own=7;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="200" height="110" as="geometry"/></mxCell><mxCell id="a" value="" style="shape=tableRow;horizontal=0;startSize=0;top=0;left=0;bottom=0;right=0;fillColor=none;strokeColor=inherit;own=1;" vertex="1" parent="t"><mxGeometry y="30" width="200" height="40" as="geometry"/></mxCell><mxCell id="a1" value="A1" style="shape=partialRectangle;top=0;left=0;bottom=0;right=0;fillColor=none;" vertex="1" parent="a"><mxGeometry width="80" height="40" as="geometry"><mxRectangle width="80" height="40" as="alternateBounds"/></mxGeometry></mxCell><mxCell id="a2" value="A2" style="shape=partialRectangle;top=0;left=0;bottom=0;right=0;fillColor=none;" vertex="1" parent="a"><mxGeometry x="80" width="120" height="40" as="geometry"/></mxCell><mxCell id="b" value="" style="shape=tableRow;horizontal=0;startSize=0;top=0;left=0;bottom=0;right=0;fillColor=none;strokeColor=inherit;" vertex="1" parent="t"><mxGeometry y="70" width="200" height="40" as="geometry"/></mxCell><mxCell id="b1" value="B1" style="shape=partialRectangle;top=0;left=0;bottom=0;right=0;fillColor=none;" vertex="1" parent="b"><mxGeometry width="80" height="40" as="geometry"/></mxCell><mxCell id="b2" value="B2" style="shape=partialRectangle;top=0;left=0;bottom=0;right=0;fillColor=none;" vertex="1" parent="b"><mxGeometry x="80" width="120" height="40" as="geometry"/></mxCell></root></mxGraphModel>"##;

#[test]
fn a_table_draws_the_lines_between_its_rows_and_columns() {
    let level = ((40., 110.), (240., 110.));
    let upright = ((120., 70.), (120., 150.));
    for (rows, columns) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut xml = FILE.to_owned();
        if !rows {
            xml = xml.replace("own=7;", "own=7;rowLines=0;");
        }
        if !columns {
            xml = xml.replace("own=7;", "own=7;columnLines=0;");
        }
        let s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        for page in [
            s.pages()[0].lower().unwrap(),
            rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0),
        ] {
            let lines = lines(&page);
            assert_eq!(has(&lines, level.0, level.1), rows, "{lines:?}");
            assert_eq!(has(&lines, upright.0, upright.1), columns, "{lines:?}");
            // None below the last row or beside the last column, and the rows
            // and cells draw no sides of their own.
            let inner = usize::from(rows) + usize::from(columns);
            let title = usize::from(has(&lines, (40., 70.), (240., 70.)));
            // The outline of the table is a line too.
            let side = |l: &&[(f32, f32); 2]| {
                let [a, b] = **l;
                a.0 == b.0 && [40., 240.].contains(&a.0) || a.1 == b.1 && [40., 150.].contains(&a.1)
            };
            let sides = lines.iter().filter(side).count();
            assert!(sides <= 4, "{lines:?}");
            assert_eq!(lines.len() - sides, inner + title, "{lines:?}");
            for item in &page.items {
                if let Item::Shape(s) = item
                    && let Some(stroke) = &s.stroke
                    && s.fill.is_none()
                {
                    assert_eq!(stroke.color, [255, 0, 0, 255]);
                }
            }
        }
        let svg = write_svg(&s, 0).unwrap();
        // One path holds both, so the next line or the end of the path follows.
        let drawn = |line: &str| {
            ["\"", "M"]
                .iter()
                .any(|end| svg.contains(&format!("{line}{end}")))
        };
        assert_eq!(drawn("M40 110L240 110"), rows, "{svg}");
        assert_eq!(drawn("M120 70L120 150"), columns, "{svg}");
    }
}

#[test]
fn an_untouched_table_is_written_back_as_it_was() {
    let mut s = DiagramSession::from_drawio(FILE.as_bytes()).unwrap();
    let body = &FILE["<mxGraphModel>".len()..];
    assert!(write_drawio(&s).unwrap().contains(body));
    // A new row adds cells and makes the table higher. The rest stays exact.
    let table = table_of(&s.pages()[0]);
    s.add_table_row(0, table, true, false).unwrap();
    let saved = write_drawio(&s).unwrap();
    for cell in body.split_inclusive("</mxCell>") {
        let table = cell.contains(r#"id="t""#);
        assert_eq!(saved.contains(cell), !table, "{cell}");
    }
    assert!(saved.contains("own=7;") && saved.contains(r#"height="150""#));
    s.undo();
    assert!(write_drawio(&s).unwrap().contains(body));
}

#[test]
fn rows_are_added_below_above_and_at_the_end() {
    let (mut s, id) = with_table(false);
    let key = s.pages()[0].table_rows(id)[0];
    let below = s.add_table_row(0, key, true, false).unwrap();
    let above = s.add_table_row(0, key, false, false).unwrap();
    let last = s.add_table_row(0, id, true, false).unwrap();
    let p = &s.pages()[0];
    check_stack(p, id);
    let rows = p.table_rows(id);
    assert_eq!(rows.len(), 6);
    assert_eq!(
        (rows[0], rows[1], rows[2], rows[5]),
        (above, key, below, last)
    );
    for row in [above, below, last] {
        assert!(
            p.table_cells(row)
                .iter()
                .all(|c| node(p, *c).label.is_empty())
        );
        // The line below the key belongs to the key only.
        assert!(node(p, row).source_style.contains("bottom=0;"));
        let name = node(p, p.table_cells(row)[1]);
        assert!(!name.source_style.contains("fontStyle=5"));
    }
    assert!(node(p, key).source_style.contains("bottom=1;"));
    // A cell adds a row too, and a copy keeps the words.
    let cell = p.table_cells(key)[1];
    let copy = s.add_table_row(0, cell, true, true).unwrap();
    let p = &s.pages()[0];
    assert_eq!(node(p, p.table_cells(copy)[1]).label, "id");
    let again = reopened(&s);
    let q = &again.pages()[0];
    assert_eq!(texts(q, table_of(q)), texts(p, id));
    check_stack(q, table_of(q));
    for _ in 0..4 {
        assert!(s.undo());
    }
    assert_eq!(s.pages()[0].table_rows(id).len(), 3);
    check_stack(&s.pages()[0], id);
}

#[test]
fn a_removed_row_closes_up_and_a_table_keeps_its_last_row() {
    let (mut s, id) = with_table(false);
    let rows = s.pages()[0].table_rows(id);
    s.remove_selection(0, &[rows[1]]).unwrap();
    let p = &s.pages()[0];
    check_stack(p, id);
    assert_eq!(p.table_rows(id), [rows[0], rows[2]]);
    assert_eq!(node(p, id).bounds.h, 90.);
    // Both that are left: one stays, without its words.
    s.remove_selection(0, &[rows[0], rows[2]]).unwrap();
    let p = &s.pages()[0];
    check_stack(p, id);
    assert_eq!(p.table_rows(id), [rows[0]]);
    assert_eq!(texts(p, id), [["", "", ""]]);
    s.undo();
    s.undo();
    check_stack(&s.pages()[0], id);
    // Deleting a cell clears it, and the table goes whole.
    let cell = s.pages()[0].table_cells(rows[2])[1];
    s.remove_selection(0, &[cell]).unwrap();
    assert_eq!(texts(&s.pages()[0], id)[2], ["FK", "", "integer"]);
    s.undo();
    s.remove_selection(0, &[id]).unwrap();
    assert!(s.pages()[0].nodes.is_empty());
}

#[test]
fn the_lines_of_a_deleted_row_go_with_it() {
    let end = |id| Terminal::Node(id, rosoom_core::edit::Port::Floating);
    let (mut s, a) = with_table(false);
    let text = TableText {
        title: "City",
        rows: &ROWS[..2],
        rtl: false,
    };
    let b = s.insert_table(0, 0, (460., 300.), &text).unwrap();
    let [row, other] = [1, 2].map(|i| s.pages()[0].table_rows(a)[i]);
    let to = s.pages()[0].table_rows(b)[0];
    let cell = s.pages()[0].table_cells(row)[1];
    for from in [row, cell, other] {
        s.connect(0, 0, end(from), end(to), RouteKind::RightAngled, "")
            .unwrap();
    }
    let kept = s.pages()[0].edges[2].id;
    let before = s.pages()[0].clone();
    s.remove_selection(0, &[row]).unwrap();
    let p = &s.pages()[0];
    assert_eq!(p.edges.iter().map(|e| e.id).collect::<Vec<_>>(), [kept]);
    check_stack(p, a);
    assert_eq!(reopened(&s).pages()[0].edges.len(), 1);
    assert!(s.undo());
    assert_eq!(s.pages()[0], before);
    // Clearing a cell keeps the lines. Taking the last row, which stays, does not.
    s.remove_selection(0, &[cell]).unwrap();
    assert_eq!(s.pages()[0].edges.len(), 3);
    let rows = s.pages()[0].table_rows(b);
    s.remove_selection(0, &rows).unwrap();
    assert_eq!(s.pages()[0].table_rows(b), [to]);
    assert!(s.pages()[0].edges.is_empty());
}

/// What Copy and Paste bring from this selection.
fn copied(s: &DiagramSession, ids: &[u64]) -> DiagramPage {
    let xml = s.pages()[0].clipboard_xml(ids, None).unwrap();
    let s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    s.pages()[0].clone()
}

#[test]
fn a_copied_row_is_pasted_below_the_selected_one() {
    let (mut s, a) = with_table(false);
    let text = TableText {
        title: "City",
        rows: &ROWS,
        rtl: false,
    };
    let b = s.insert_table(0, 0, (460., 300.), &text).unwrap();
    // The other table has its own columns.
    let wide = node(&s.pages()[0], b).bounds;
    s.resize_node(0, b, Box2 { w: 400., ..wide }).unwrap();
    let key = s.pages()[0].table_rows(a)[0];
    let copy = copied(&s, &[key]);
    let rows = s.pages()[0].table_rows(b);
    let before = s.pages()[0].clone();
    let made = s.paste_in_table(0, rows[1], &copy).unwrap().unwrap();
    let p = &s.pages()[0];
    assert_eq!(p.table_rows(b), [rows[0], rows[1], made, rows[2]]);
    assert_eq!(texts(p, b)[2], ["PK", "id", "integer"]);
    check_stack(p, b);
    let columns = |row| {
        let cells = p.table_cells(row).into_iter();
        cells
            .map(|c| (node(p, c).bounds.x, node(p, c).bounds.w))
            .collect::<Vec<_>>()
    };
    assert_eq!(columns(made), columns(rows[0]));
    // The line below the key stays with the key.
    assert!(node(p, made).source_style.contains("bottom=0;"));
    let again = reopened(&s);
    let q = &again.pages()[0];
    let table = q.table_part(q.nodes.iter().find(|n| n.label == "City").unwrap().id);
    assert_eq!(texts(q, table.unwrap().table), texts(p, b));
    assert!(s.undo());
    assert_eq!(s.pages()[0], before);
    // With the table selected it comes last.
    let made = s.paste_in_table(0, b, &copy).unwrap().unwrap();
    assert_eq!(s.pages()[0].table_rows(b)[3], made);
    // The text of a cell goes in the selected cell, and a shape beside the table.
    let from = s.pages()[0].table_cells(key)[1];
    let word = copied(&s, &[from]);
    let cell = s.pages()[0].table_cells(rows[2])[1];
    let count = s.pages()[0].nodes.len();
    assert_eq!(s.paste_in_table(0, cell, &word).unwrap(), Some(cell));
    assert_eq!(texts(&s.pages()[0], b)[2][1], "id");
    assert_eq!(s.pages()[0].nodes.len(), count);
    let whole = copied(&s, &[a]);
    assert_eq!(s.paste_in_table(0, cell, &whole).unwrap(), None);
    assert_eq!(s.pages()[0].nodes.len(), count);
}

#[test]
fn a_row_is_copied_to_where_it_is_let_go() {
    for (dy, place) in [(12., 2), (45., 3), (-6., 1), (-40., 0)] {
        let (mut s, id) = with_table(false);
        let rows = s.pages()[0].table_rows(id);
        let copy = s.copy_table_row(0, rows[1], dy).unwrap();
        let p = &s.pages()[0];
        check_stack(p, id);
        assert_eq!(
            p.table_rows(id).iter().position(|r| *r == copy),
            Some(place)
        );
        assert_eq!(texts(p, id)[place], ["", "name", "text"]);
        assert!(s.undo());
        assert_eq!(s.pages()[0].table_rows(id), rows);
    }
}

#[test]
fn a_table_alone_places_and_turns_its_rows() {
    use rosoom_core::edit::Order;
    let (mut s, id) = with_table(false);
    let before = s.pages()[0].clone();
    let row = before.table_rows(id)[0];
    let cell = before.table_cells(row)[0];
    for order in [Order::Front, Order::Forward, Order::Backward, Order::Back] {
        assert!(!s.order_nodes(0, &[row], order).unwrap());
        assert!(!s.order_nodes(0, &[cell], order).unwrap());
    }
    s.rotate_nodes(0, &[id], 30.).unwrap();
    s.rotate_nodes(0, &[row], 30.).unwrap();
    let b = node(&before, row).bounds;
    s.resize_node(0, row, Box2 { x: b.x + 50., ..b }).unwrap();
    assert_eq!(s.pages()[0], before);
    // Not even an empty step: undo takes the table away.
    assert!(s.undo());
    assert!(s.pages()[0].nodes.is_empty());
}

#[test]
fn a_dragged_row_takes_the_place_it_is_dropped_at() {
    let (mut s, id) = with_table(false);
    let rows = s.pages()[0].table_rows(id);
    // A little is not enough to pass the next row.
    s.move_selection(0, &[rows[0]], 40., 12.).unwrap();
    assert_eq!(s.pages()[0].table_rows(id), rows);
    s.move_selection(0, &[rows[0]], 300., 40.).unwrap();
    let p = &s.pages()[0];
    check_stack(p, id);
    assert_eq!(p.table_rows(id), [rows[1], rows[0], rows[2]]);
    // The order in the file is the order in the table.
    let xml = write_drawio(&s).unwrap();
    let at = |word: &str| xml.find(&format!("value=\"{word}\"")).unwrap();
    assert!(at("name") < at("id") && at("id") < at("city_id"));
    assert!(s.undo());
    assert_eq!(s.pages()[0].table_rows(id), rows);
    // Dropped on the last row, it takes that place, and the same upward.
    for (row, dy, order) in [(0, 60., [1, 2, 0]), (2, -60., [2, 0, 1])] {
        s.move_selection(0, &[rows[row]], 0., dy).unwrap();
        assert_eq!(s.pages()[0].table_rows(id), order.map(|i| rows[i]));
        assert!(s.undo());
    }
    assert!(s.nudge_table_row(0, rows[2], false).unwrap());
    assert!(!s.nudge_table_row(0, rows[0], false).unwrap());
    assert_eq!(s.pages()[0].table_rows(id), [rows[0], rows[2], rows[1]]);
    // A table moves with all that is in it.
    s.move_selection(0, &[id], 50., 20.).unwrap();
    check_stack(&s.pages()[0], id);
    assert_eq!(node(&s.pages()[0], id).bounds.x, 150.);
}

#[test]
fn rows_and_columns_follow_a_new_size() {
    let (mut s, id) = with_table(false);
    let b = node(&s.pages()[0], id).bounds;
    // Wider and higher: the last column and all rows take the room.
    s.resize_node(0, id, Box2::new(b.x, b.y, b.w + 60., b.h + 45.))
        .unwrap();
    let p = &s.pages()[0];
    check_stack(p, id);
    assert_eq!(
        node(p, id).bounds,
        Box2::new(b.x, b.y, b.w + 60., b.h + 45.)
    );
    let first = p.table_rows(id)[0];
    let widths = |p: &DiagramPage| {
        let cells = p.table_cells(p.table_rows(id)[2]).into_iter();
        cells.map(|c| node(p, c).bounds.w).collect::<Vec<_>>()
    };
    assert_eq!(widths(p), [44., 120., 156.]);
    assert_eq!(node(p, first).bounds.h, 45.);
    s.undo();
    // One cell wider: its whole column, and the table with it.
    let cell = s.pages()[0].table_cells(first)[1];
    let c = node(&s.pages()[0], cell).bounds;
    s.resize_node(0, cell, Box2::new(c.x, c.y, c.w + 30., c.h + 10.))
        .unwrap();
    let p = &s.pages()[0];
    check_stack(p, id);
    assert_eq!(widths(p), [44., 150., 96.]);
    assert_eq!(node(p, first).bounds.h, 40.);
    assert_eq!(
        node(p, id).bounds,
        Box2::new(b.x, b.y, b.w + 30., b.h + 10.)
    );
    s.undo();
    // Much too small in both directions still leaves a table.
    s.resize_node(0, id, Box2::new(b.x + 100., b.y, 20., 8.))
        .unwrap();
    check_stack(&s.pages()[0], id);
    let again = reopened(&s);
    check_stack(&again.pages()[0], table_of(&again.pages()[0]));
}

#[test]
fn cardinalities_and_field_names_survive_between_ltr_and_rtl_rows() {
    use rosoom_core::{
        Arrow,
        edit::{Port, Restyle},
    };
    let (mut s, customer) = with_table(false);
    let city = s
        .insert_table(
            0,
            0,
            (460., 80.),
            &TableText {
                title: "مدينة",
                rows: &ROWS[..2],
                rtl: true,
            },
        )
        .unwrap();
    let end = |id| Terminal::Node(id, Port::Floating);
    let fk = s.pages()[0].table_rows(customer)[2];
    let pk = s.pages()[0].table_rows(city)[0];
    let edge = s
        .connect(0, 0, end(fk), end(pk), RouteKind::RightAngled, "")
        .unwrap();
    s.move_table_row(0, fk, 0).unwrap();
    for (kind, xml) in [
        (Arrow::ErOne, "ERone"),
        (Arrow::ErMany, "ERmany"),
        (Arrow::ErOneToMany, "ERoneToMany"),
        (Arrow::ErZeroToOne, "ERzeroToOne"),
        (Arrow::ErZeroToMany, "ERzeroToMany"),
        (Arrow::ErMandOne, "ERmandOne"),
    ] {
        let head = |start| Restyle::Head {
            start,
            kind: Some((kind, false)),
        };
        let before = write_drawio(&s).unwrap();
        s.restyle(0, &[edge], &[head(true), head(false)]).unwrap();
        let saved = write_drawio(&s).unwrap();
        for side in ["start", "end"] {
            assert!(saved.contains(&format!("{side}Arrow={xml};")));
        }
        assert!(s.undo());
        assert_eq!(write_drawio(&s).unwrap(), before);
        assert!(s.redo());
        let again = reopened(&s);
        let page = &again.pages()[0];
        let line = &page.edges[0];
        assert_eq!((line.stroke.start_kind, line.stroke.end_kind), (kind, kind));
        for (endpoint, fields) in [
            (line.from_node, ["FK", "city_id", "integer"]),
            (line.to_node, ["integer", "id", "PK"]),
        ] {
            let row = endpoint.unwrap().0;
            let actual: Vec<_> = page
                .table_cells(row)
                .into_iter()
                .map(|id| node(page, id).label.as_str())
                .collect();
            assert_eq!(actual, fields);
        }
    }
}

#[test]
fn lines_between_rows_leave_at_the_sides_and_stay_on_their_rows() {
    let (mut s, a) = with_table(false);
    let text = TableText {
        title: "City",
        rows: &ROWS[..2],
        rtl: false,
    };
    let b = s.insert_table(0, 0, (460., 300.), &text).unwrap();
    let from = s.pages()[0].table_rows(a)[2];
    let to = s.pages()[0].table_rows(b)[0];
    let end = |id| Terminal::Node(id, rosoom_core::edit::Port::Floating);
    let edge = s
        .connect(0, 0, end(from), end(to), RouteKind::RightAngled, "")
        .unwrap();
    let check = |s: &DiagramSession| {
        let p = &s.pages()[0];
        let points = p.route(edge).unwrap().points;
        for (id, end, next) in [
            (from, points[0], points[1]),
            (to, points[points.len() - 1], points[points.len() - 2]),
        ] {
            let b = node(p, id).bounds;
            let sides = [b.x, b.x + b.w];
            assert!(sides.iter().any(|x| (x - end.0).abs() < 1.), "{points:?}");
            assert!((end.1 - b.center().1).abs() < 0.5, "{points:?} {b:?}");
            assert!((next.1 - end.1).abs() < 0.01, "{points:?}");
        }
    };
    check(&s);
    // The row goes to the top and the table to the other side.
    s.move_table_row(0, from, 0).unwrap();
    check(&s);
    s.move_selection(0, &[a], 400., 380.).unwrap();
    check(&s);
    s.add_table_row(0, to, false, false).unwrap();
    check(&s);
    let again = reopened(&s);
    let p = &again.pages()[0];
    let e = &p.edges[0];
    let words = |end: Option<(u64, rosoom_core::edit::Port)>| {
        let row = end.unwrap().0;
        node(p, p.table_cells(row)[1]).label.clone()
    };
    assert_eq!(
        (words(e.from_node), words(e.to_node)),
        ("city_id".into(), "id".into())
    );
}

#[test]
fn a_list_of_fields_keeps_its_rows_together() {
    let row = |id: &str, y: i32| {
        format!(
            r#"<mxCell id="{id}" value="{id}" style="text;strokeColor=none;fillColor=none;align=left;verticalAlign=top;" vertex="1" parent="t"><mxGeometry y="{y}" width="140" height="26" as="geometry"/></mxCell>"#
        )
    };
    let xml = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="t" value="Class" style="swimlane;childLayout=stackLayout;horizontal=1;startSize=26;horizontalStack=0;resizeParent=1;" vertex="1" parent="1"><mxGeometry x="100" y="100" width="140" height="104" as="geometry"/></mxCell>{}{}{}</root></mxGraphModel>"#,
        row("one", 26),
        row("two", 52),
        row("three", 78)
    );
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let id = table_of(&s.pages()[0]);
    let names = |s: &DiagramSession| {
        let p = &s.pages()[0];
        let rows = p.table_rows(id).into_iter();
        rows.map(|r| (node(p, r).label.clone(), node(p, r).bounds.y))
            .collect::<Vec<_>>()
    };
    let rows = s.pages()[0].table_rows(id);
    s.move_selection(0, &[rows[2]], 0., -30.).unwrap();
    assert_eq!(
        names(&s),
        [
            ("one".into(), 126.),
            ("three".into(), 152.),
            ("two".into(), 178.)
        ]
    );
    s.remove_selection(0, &[rows[0]]).unwrap();
    assert_eq!(names(&s), [("three".into(), 126.), ("two".into(), 152.)]);
    s.add_table_row(0, rows[2], true, false).unwrap();
    assert_eq!(names(&s).len(), 3);
    assert_eq!(names(&s)[1], (String::new(), 152.));
    // Its copy goes in the list too.
    let copy = copied(&s, &[rows[1]]);
    s.paste_in_table(0, rows[2], &copy).unwrap().unwrap();
    assert_eq!(names(&s)[1], ("two".into(), 152.));
    assert_eq!(names(&s).len(), 4);
    assert!(s.undo());
    let b = node(&s.pages()[0], id).bounds;
    assert_eq!(b, Box2::new(100., 100., 140., 104.));
    s.resize_node(0, id, Box2 { w: 200., ..b }).unwrap();
    let p = &s.pages()[0];
    assert!(
        p.table_rows(id)
            .iter()
            .all(|r| node(p, *r).bounds.w == 200.)
    );
}

#[test]
fn the_lanes_of_a_pool_are_not_rows() {
    let cell = |id: &str, parent: &str, style: &str, [x, y, w, h]: [i32; 4]| {
        format!(
            r#"<mxCell id="{id}" value="{id}" style="{style}" vertex="1" parent="{parent}"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
        )
    };
    let pool = "swimlane;childLayout=stackLayout;resizeParent=1;resizeParentMax=0;horizontal=1;startSize=20;horizontalStack=0;";
    let xml = format!(
        r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{}{}{}{}</root></mxGraphModel>"#,
        cell("pool", "1", pool, [40, 40, 400, 220]),
        cell(
            "a",
            "pool",
            "swimlane;startSize=20;horizontal=0;",
            [0, 20, 400, 100]
        ),
        cell(
            "b",
            "pool",
            "swimlane;startSize=20;horizontal=0;",
            [0, 120, 400, 100]
        ),
        cell("step", "a", "rounded=1;", [60, 30, 100, 40]),
    );
    let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let id = |s: &DiagramSession, name: &str| {
        let nodes = &s.pages()[0].nodes;
        nodes.iter().find(|n| n.label == name).unwrap().id
    };
    let [pool, a, step] = ["pool", "a", "step"].map(|name| id(&s, name));
    let p = &s.pages()[0];
    assert!([pool, a, step].iter().all(|id| p.table_part(*id).is_none()));
    assert!(p.table_insides().is_empty() && p.linkable_rows(pool).is_empty());
    assert!(s.add_table_row(0, a, true, false).is_err());
    // A taller lane leaves its shapes as they are.
    let was = node(&s.pages()[0], step).bounds;
    let b = node(&s.pages()[0], a).bounds;
    s.resize_node(0, a, Box2 { h: 160., ..b }).unwrap();
    assert_eq!(node(&s.pages()[0], step).bounds, was);
}

#[test]
fn a_locked_table_does_not_change() {
    let (mut s, id) = with_table(false);
    let rows = s.pages()[0].table_rows(id);
    let mut layer = s.pages()[0].layers[0].clone();
    layer.locked = true;
    s.change_layer(0, 0, layer).unwrap();
    let before = s.pages()[0].clone();
    assert!(s.add_table_row(0, rows[0], true, false).is_err());
    assert!(s.move_table_row(0, rows[0], 1).is_err());
    assert!(s.remove_selection(0, &[rows[0]]).is_err());
    assert!(s.move_selection(0, &[rows[0]], 0., 60.).is_err());
    assert_eq!(s.pages()[0], before);
}

/// draw.io fills the title. The body has a color of its own, or none.
#[test]
fn the_fill_of_a_table_or_a_lane_is_for_its_title() {
    let cell = |style: &str| {
        format!(
            r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" style="{style}fillColor=#112233;strokeColor=#FF0000;" vertex="1" parent="1"><mxGeometry x="100" y="50" width="200" height="120" as="geometry"/></mxCell></root></mxGraphModel>"#
        )
    };
    let title = [17, 34, 51, 255];
    let body = [170, 187, 204, 255];
    let (upper, left) = ([100., 50., 200., 40.], [100., 50., 40., 120.]);
    for (style, first, rest) in [
        ("swimlane;startSize=40;", upper, [100., 90., 200., 80.]),
        ("shape=table;startSize=40;", upper, [100., 90., 200., 80.]),
        (
            "swimlane;startSize=40;rounded=1;",
            upper,
            [100., 90., 200., 80.],
        ),
        (
            "swimlane;startSize=40;horizontal=0;",
            left,
            [140., 50., 160., 120.],
        ),
        (
            "swimlane;startSize=40;horizontal=0;flipH=1;",
            [260., 50., 40., 120.],
            [100., 50., 160., 120.],
        ),
    ] {
        for own in ["", "swimlaneFillColor=#AABBCC;", "swimlaneFillColor=none;"] {
            let xml = cell(&format!("{style}{own}"));
            let s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
            for page in [
                s.pages()[0].lower().unwrap(),
                rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0),
            ] {
                let mut found = Vec::new();
                for item in &page.items {
                    if let Item::Shape(s) = item
                        && let Some(rosoom_core::Fill::Solid(c)) = s.fill
                    {
                        let b = s.path.compute_tight_bounds().unwrap();
                        found.push((c, [b.left(), b.top(), b.width(), b.height()]));
                    }
                }
                let mut wanted = vec![(title, first)];
                if own.contains('#') {
                    wanted.insert(0, (body, rest));
                }
                assert_eq!(found.len(), wanted.len(), "{style}{own}");
                for (a, b) in found.iter().zip(&wanted) {
                    assert_eq!(a.0, b.0, "{style}{own}");
                    let same = a.1.iter().zip(&b.1).all(|(a, b)| (a - b).abs() < 0.1);
                    assert!(same, "{style}{own}: {a:?} {b:?}");
                }
            }
            let n = &s.pages()[0].nodes[0];
            let at = |[x, y, w, h]: [f32; 4]| n.fill_at(x + w / 2., y + h / 2.);
            assert_eq!(at(first), Some(title));
            assert_eq!(at(rest), own.contains('#').then_some(body));
            assert!(write_drawio(&s).unwrap().contains(own));
        }
    }
}

/// The usual line between two tables leaves them sideways, as in draw.io.
#[test]
fn an_entity_line_leaves_its_tables_sideways() {
    let xml = |style: &str, x: i32| {
        format!(
            r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" vertex="1" parent="1"><mxGeometry x="200" y="0" width="100" height="40" as="geometry"/></mxCell><mxCell id="b" vertex="1" parent="1"><mxGeometry x="{x}" y="200" width="100" height="40" as="geometry"/></mxCell><mxCell id="e" style="edgeStyle=entityRelationEdgeStyle;rounded=0;{style}" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry"/></mxCell></root></mxGraphModel>"#
        )
    };
    let right = "exitX=1;exitY=0.5;entryX=1;entryY=0.5;";
    for (style, x, want) in [
        // Side by side, on either side.
        (
            "",
            500,
            vec![(300., 20.), (330., 20.), (470., 220.), (500., 220.)],
        ),
        (
            "",
            0,
            vec![(200., 20.), (170., 20.), (130., 220.), (100., 220.)],
        ),
        // Above each other, around the right side.
        (
            "",
            240,
            vec![(300., 20.), (370., 20.), (370., 220.), (340., 220.)],
        ),
        (
            right,
            200,
            vec![(300., 20.), (330., 20.), (330., 220.), (300., 220.)],
        ),
        // Too close for both stubs.
        (
            "",
            320,
            vec![
                (300., 20.),
                (330., 20.),
                (330., 120.),
                (290., 120.),
                (290., 220.),
                (320., 220.),
            ],
        ),
    ] {
        let xml = xml(style, x);
        let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        for page in [
            s.pages()[0].lower().unwrap(),
            rosoom_core::parse(xml.as_bytes()).unwrap().pages.remove(0),
        ] {
            let points = page.items.iter().find_map(|i| match i {
                Item::Connector { points, .. } => Some(points.clone()),
                _ => None,
            });
            assert_eq!(points.unwrap(), want, "{style} {x}");
        }
        let id = s.pages()[0].edges[0].id;
        assert_eq!(s.pages()[0].edges[0].route_kind(), RouteKind::RightAngled);
        // It stays one when a table moves, and only a bend by hand ends that.
        s.move_node(0, s.pages()[0].nodes[0].id, 0., 5.).unwrap();
        assert!(
            write_drawio(&s)
                .unwrap()
                .contains("entityRelationEdgeStyle")
        );
        let grip = s.pages()[0].grips(id)[1].0;
        assert!(s.bend(0, id, grip, (400., 400.), 0., false).unwrap());
        let saved = write_drawio(&s).unwrap();
        assert!(!saved.contains("entityRelationEdgeStyle"), "{saved}");
        assert!(saved.contains("mxPoint"), "{saved}");
    }
}

#[test]
fn column_edits_preserve_identity_widths_and_colours() {
    use rosoom_core::edit::TableEdit::*;
    let (mut s, t) = with_table(false);
    let p = &s.pages()[0];
    let rows = p.table_rows(t);
    let id = p.table_cells(rows[0])[0];
    let added = s.edit_table(0, id, AddColumn, false).unwrap();
    assert_eq!(texts(&s.pages()[0], t)[0], ["PK", "", "id", "integer"]);
    s.edit_table(0, added, MoveRight, false).unwrap();
    assert_eq!(texts(&s.pages()[0], t)[1], ["", "name", "", "text"]);
    s.edit_table(0, added, MoveLeft, false).unwrap();
    s.edit_table(0, added, RemoveColumn, false).unwrap();
    s.edit_table(0, id, Header, false).unwrap();
    let blue = Some([207, 240, 250, 255]);
    let green = Some([206, 244, 214, 255]);
    s.edit_table(0, id, RowFill(blue), false).unwrap();
    s.edit_table(0, id, ColumnFill(green), false).unwrap();
    let again = reopened(&s);
    let p = &again.pages()[0];
    let t = table_of(p);
    check_stack(p, t);
    for (i, row) in p.table_rows(t).into_iter().enumerate() {
        let cells = p.table_cells(row);
        assert_eq!(node(p, cells[0]).fill, green);
        if i == 0 {
            assert_eq!(node(p, cells[1]).fill, blue);
            assert!(node(p, row).source_style.contains("rosoomHeader=1"));
        }
        assert_eq!(texts(p, t)[i], ROWS[i]);
    }
}

#[test]
fn merge_and_split_survive_drawio_in_both_directions() {
    use rosoom_core::edit::TableEdit::*;
    for rtl in [false, true] {
        let (mut s, t) = with_table(rtl);
        let p = &s.pages()[0];
        let id = p.table_cells(p.table_rows(t)[0])[if rtl { 2 } else { 0 }];
        s.edit_table(0, id, MergeNext, !rtl).unwrap();
        assert_eq!(node(&s.pages()[0], id).label, "PK id");
        assert_eq!(node(&s.pages()[0], id).bounds.w, 164.);
        assert!(s.edit_table(0, id, RemoveColumn, rtl).is_err());
        assert!(write_svg(&s, 0).unwrap().contains("<svg"));
        let mut again = reopened(&s);
        let p = &again.pages()[0];
        let t = table_of(p);
        check_stack(p, t);
        assert_eq!(p.table_rtl(t, !rtl), rtl);
        let merged = p.table_cells(p.table_rows(t)[0])[usize::from(rtl)];
        again.edit_table(0, merged, Split, !rtl).unwrap();
        check_stack(&again.pages()[0], t);
        assert!((node(&again.pages()[0], merged).bounds.w - 44.).abs() < 0.01);
        assert!(s.undo());
        assert_eq!(node(&s.pages()[0], id).label, "PK");
    }
}

#[test]
fn spreadsheet_expands_at_the_last_cell_as_one_edit() {
    use rosoom_core::edit::TableEdit::Paste;
    for rtl in [false, true] {
        let (mut s, t) = with_table(rtl);
        let p = &s.pages()[0];
        let before = texts(p, t);
        let id = p.table_cells(p.table_rows(t)[2])[if rtl { 0 } else { 2 }];
        s.edit_table(0, id, Paste("بلد\tعدد\r\nمصر\t3\r\n"), !rtl)
            .unwrap();
        let again = reopened(&s);
        let p = &again.pages()[0];
        let table = table_of(p);
        check_stack(p, table);
        let words = texts(p, table);
        assert_eq!(words.len(), 4);
        assert_eq!(
            words[3],
            if rtl {
                ["3", "مصر", "", ""]
            } else {
                ["", "", "مصر", "3"]
            }
        );
        assert!(s.undo());
        assert_eq!(texts(&s.pages()[0], t), before);
    }
}

#[test]
fn deleting_or_cutting_a_nested_list_closes_each_stack() {
    for (shape, dir, cut) in [("", "ltr", false), ("swimlane;", "rtl", true)] {
        let list = format!(
            "{shape}childLayout=stackLayout;horizontalStack=0;resizeParent=1;startSize=20;resizeLast=0;textDirection={dir};"
        );
        let cell = |id: &str, parent: &str, y: i32, h: i32, style: &str| {
            format!(
                r#"<mxCell id="{id}" parent="{parent}" value="{id}" vertex="1" style="{style}"><mxGeometry y="{y}" width="120" height="{h}" as="geometry"/></mxCell>"#
            )
        };
        let xml = format!(
            "<mxGraphModel>\n  <root>\n    <mxCell id=\"0\"/><mxCell id=\"1\" parent=\"0\"/>{}{}{}{}{}{}\n  </root>\n</mxGraphModel>",
            cell("outer", "1", 10, 120, &list),
            cell("middle", "outer", 20, 80, &list),
            cell("inner", "middle", 20, 40, &list),
            cell("child", "inner", 20, 20, "text;"),
            cell("next", "middle", 60, 20, "text;"),
            cell("last", "outer", 100, 20, "text;")
        );
        let mut s = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let before = write_drawio(&s).unwrap();
        let id = s.pages()[0]
            .nodes
            .iter()
            .find(|n| n.label == "inner")
            .unwrap()
            .id;
        if cut {
            s.cut_selection(0, &[id], [], |fragment| {
                assert!(fragment.contains(r#"value="child""#));
                Ok(())
            })
            .unwrap();
        } else {
            s.remove_selection(0, &[id]).unwrap();
        }
        let check = |s: &DiagramSession| {
            let nodes = &s.pages()[0].nodes;
            assert_eq!(nodes.len(), 4);
            let bounds = |label: &str| nodes.iter().find(|n| n.label == label).unwrap().bounds;
            assert_eq!((bounds("outer").h, bounds("middle").h), (80., 40.));
            assert_eq!((bounds("next").y, bounds("last").y), (50., 70.));
        };
        check(&s);
        let after = write_drawio(&s).unwrap();
        assert!(after.contains("<mxGraphModel>\n  <root>\n    "));
        check(&DiagramSession::from_drawio(after.as_bytes()).unwrap());
        assert!(s.undo());
        assert_eq!(write_drawio(&s).unwrap(), before);
        assert!(s.redo());
        assert_eq!(write_drawio(&s).unwrap(), after);
        assert!(s.undo());
        s.delete_node(0, id).unwrap();
        check(&s);
    }
}
