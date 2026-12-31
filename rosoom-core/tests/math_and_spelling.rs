// SPDX-License-Identifier: MPL-2.0
//! Core regression tests for `#113` (spelling in labels) and `#121` (mathematics in labels).

use rosoom_core::{
    Box2, TextBox,
    edit::{DiagramSession, Lettering, NodeKind, Port},
    math::{has_math, layout_math_box, math_ranges, scan_math_spans, spoken_label},
    write::{write_drawio, write_svg},
};

#[test]
fn drawio_math_round_trip_preserves_exact_source_and_model_attribute() {
    let input = r##"<mxfile host="Rosoom"><diagram id="p1" name="Equations"><mxGraphModel dx="900" dy="700" grid="1" gridSize="10" page="1" pageScale="1" pageWidth="850" pageHeight="1100" math="1"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="n1" value="$$E = mc^2$$" style="rounded=1;whiteSpace=wrap;html=0;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="180" height="70" as="geometry"/></mxCell><mxCell id="n2" value="القيمة \(\frac{\alpha + 1}{\beta}\) موجبة" style="rounded=0;whiteSpace=wrap;html=0;" vertex="1" parent="1"><mxGeometry x="280" y="40" width="240" height="80" as="geometry"/></mxCell><mxCell id="n3" value="`sum_(i=1)^n i^2` and \[A = \begin{pmatrix} 1 &amp; 0 \\ 0 &amp; 1 \end{pmatrix}\]" style="rounded=0;whiteSpace=wrap;html=0;" vertex="1" parent="1"><mxGeometry x="40" y="160" width="280" height="100" as="geometry"/></mxCell><mxCell id="n4" value="Literal `code` with $10-$20 budget" style="rounded=0;whiteSpace=wrap;html=0;math=0;" vertex="1" parent="1"><mxGeometry x="360" y="160" width="220" height="70" as="geometry"/></mxCell><mxCell id="e1" value="`f(x) = sqrt(x)`" style="endArrow=classic;html=0;" edge="1" parent="1" source="n1" target="n2"><mxGeometry relative="1" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"##;

    let mut session =
        DiagramSession::from_drawio(input.as_bytes()).expect("parse drawio with math=1");
    assert!(session.page_math(0));
    let page = &session.pages()[0];
    assert!(page.nodes[0].cell_math(page.paper.math));
    assert!(page.nodes[1].cell_math(page.paper.math));
    assert!(page.nodes[2].cell_math(page.paper.math));
    assert!(
        !page.nodes[3].cell_math(page.paper.math),
        "cell style math=0 must override page math=1"
    );
    assert!(page.edges[0].cell_math(page.paper.math));

    // Exact source text must survive round-trip unchanged.
    let saved = write_drawio(&session).expect("round-trip save");
    assert!(saved.contains(r#"math="1""#), "{saved}");
    assert!(saved.contains("$$E = mc^2$$"), "{saved}");
    assert!(
        saved.contains(r"القيمة \(\frac{\alpha + 1}{\beta}\) موجبة"),
        "{saved}"
    );
    assert!(saved.contains("`sum_(i=1)^n i^2`"), "{saved}");
    assert!(saved.contains("`f(x) = sqrt(x)`"), "{saved}");

    // Toggling page math off and undoing/redoing updates `<mxGraphModel>` cleanly.
    assert!(session.set_page_math(0, false).unwrap());
    assert!(!session.page_math(0));
    let saved_off = write_drawio(&session).unwrap();
    assert!(!saved_off.contains(r#"math="1""#), "{saved_off}");
    assert!(session.undo());
    assert!(session.page_math(0));
    assert!(write_drawio(&session).unwrap().contains(r#"math="1""#));
    assert!(session.redo());
    assert!(!session.page_math(0));
}

#[test]
fn plain_drawio_without_math_stays_untouched_until_enabled() {
    let plain = r#"<mxfile><diagram id="d1" name="Page 1"><mxGraphModel pageWidth="800" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" value="Cost $10 to $20" style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry x="20" y="20" width="140" height="60" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"#;
    let mut session = DiagramSession::from_drawio(plain.as_bytes()).unwrap();
    assert!(!session.page_math(0));
    let untouched = write_drawio(&session).unwrap();
    assert!(!untouched.contains("math="), "{untouched}");
    assert!(!has_math("Cost $10 to $20"));
    assert!(scan_math_spans("Unclosed $$x + 1 and \\(y").is_empty());

    session.set_page_math(0, true).unwrap();
    let enabled = write_drawio(&session).unwrap();
    assert!(enabled.contains(r#"math="1""#), "{enabled}");
}

#[test]
fn standalone_svg_exports_offline_vector_math_without_scripts_or_network() {
    let mut session = DiagramSession::new_blank(800., 600.).unwrap();
    session.set_page_math(0, true).unwrap();
    let a = session
        .add_node(
            0,
            NodeKind::RoundedRect,
            Box2::new(60., 60., 220., 90.),
            r"$$\frac{\alpha + \beta}{\sqrt{x^2 + 1}}$$",
        )
        .unwrap();
    let b = session
        .add_node(
            0,
            NodeKind::Rectangle,
            Box2::new(420., 60., 220., 90.),
            "`a/b <= c_0`",
        )
        .unwrap();
    session
        .add_edge(0, (a, Port::East), (b, Port::West), true, r"\(k \ge 1\)")
        .unwrap();

    let svg = write_svg(&session, 0).expect("write_svg with math");
    roxmltree::Document::parse(&svg).expect("valid XML SVG");
    assert!(!svg.contains("<script"), "SVG must contain zero scripts");
    let svg_without_xmlns = svg
        .replace("http://www.w3.org/2000/svg", "")
        .replace("http://www.w3.org/1999/xlink", "")
        .replace("http://www.inkscape.org/namespaces/inkscape", "");
    assert!(
        !svg_without_xmlns.contains("http://") && !svg_without_xmlns.contains("https://"),
        "SVG must perform zero external network fetches: {svg}"
    );
    assert!(
        svg.contains("<rect "),
        "fraction bar rect expected in SVG: {svg}"
    );
    assert!(
        svg.contains("<path "),
        "radical stroke path expected in SVG: {svg}"
    );
    assert!(
        svg.contains("α") && svg.contains("β") && svg.contains("≤"),
        "{svg}"
    );
    assert!(
        svg.contains(r"<title>$$\frac{\alpha + \beta}{\sqrt{x^2 + 1}}$$</title>"),
        "original math source retained in accessible SVG title"
    );
}

#[test]
fn fontless_math_layout_and_bilingual_spoken_descriptions_work_cleanly() {
    let tb = TextBox {
        bounds: Box2::new(0., 0., 300., 120.),
        text: r"النتيجة \(\frac{a}{b}\) جاهزة".into(),
        size: 16.,
        math: true,
        ..TextBox::default()
    };
    let layout = layout_math_box(&tb).expect("layout_math_box");
    assert_eq!(layout.lines.len(), 1);
    assert_eq!(layout.lines[0].equations.len(), 1);
    assert!(layout.lines[0].equations[0].equation.height > 16.);

    let en = spoken_label(r"Speed \(v = \frac{d}{t}\)", false);
    assert!(en.contains("fraction") && en.contains("over"), "{en}");
    let ar = spoken_label(r"السرعة \(v = \frac{d}{t}\)", true);
    assert!(ar.contains("كسر") && ar.contains("على"), "{ar}");
}

#[test]
fn spell_passages_skip_math_placeholders_urls_and_replace_ordinary_text_cleanly() {
    let xml = r##"<mxfile><diagram id="p1" name="One"><mxGraphModel pageWidth="800" pageHeight="600" math="1"><root><mxCell id="0"/><mxCell id="1" parent="0"/><object label="Server %host_name% has teh $$\frac{x_1}{y_2}$$ https://example.com/teh" placeholders="1" host_name="prod-01" id="n1"><mxCell style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="240" height="80" as="geometry"/></mxCell></object><mxCell id="n2" value="&lt;b&gt;Helo&lt;/b&gt; الميناا" style="rounded=0;html=1;" vertex="1" parent="1"><mxGeometry x="340" y="40" width="180" height="70" as="geometry"/></mxCell><mxCell id="n_locked" value="lokced" style="rounded=0;html=0;locked=1;" vertex="1" parent="1"><mxGeometry x="40" y="200" width="120" height="60" as="geometry"/></mxCell><mxCell id="e1" value="conector `alpha_1`" style="endArrow=classic;html=0;" edge="1" parent="1" source="n1" target="n2"><mxGeometry relative="1" as="geometry"/></mxCell></root></mxGraphModel></diagram><diagram id="p2" name="Two"><mxGraphModel pageWidth="800" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="p2n1" value="Secnd page" style="rounded=0;html=0;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="160" height="60" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"##;

    let mut session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let passages = session.all_spell_passages();
    // Locked shape `n_locked` is excluded; n1, n2, e1 on page 0 and p2n1 on page 1 are included.
    assert_eq!(passages.len(), 4);
    assert_eq!(passages[0].page, 0);
    assert_eq!(passages[3].page, 1);

    // Check skip ranges on `n1`: `%host_name%`, `$$\frac{x_1}{y_2}$$`, and `https://example.com/teh` are all skipped!
    let p0 = &passages[0];
    let skipped_slices: Vec<&str> = p0.skip.iter().map(|r| &p0.text[r.clone()]).collect();
    assert!(
        skipped_slices.contains(&"%host_name%"),
        "{skipped_slices:?}"
    );
    assert!(
        skipped_slices.contains(&r"$$\frac{x_1}{y_2}$$"),
        "{skipped_slices:?}"
    );
    assert!(
        skipped_slices.contains(&"https://example.com/teh"),
        "{skipped_slices:?}"
    );
    assert_eq!(math_ranges("`alpha_1`").len(), 1);

    // Plain-text replacement writes ordinary text in `.drawio` round-trip (zero HTML tags added).
    let teh_pos = p0.text.find("teh ").unwrap();
    assert!(
        session
            .replace_label_range(0, p0.place, teh_pos..teh_pos + 3, "teh", "the")
            .unwrap()
    );
    let saved = write_drawio(&session).unwrap();
    assert!(
        saved.contains(
            r#"label="Server %host_name% has the $$\frac{x_1}{y_2}$$ https://example.com/teh""#
        ),
        "{saved}"
    );

    // Rich HTML label replacement preserves `<b>...</b>` formatting AND Arabic letters!
    let p1 = &passages[1];
    assert!(
        session
            .replace_label_range(0, p1.place, 0..4, "Helo", "Hello")
            .unwrap()
    );
    let ar_text = &session.pages()[0].nodes[1].label;
    let ar_pos = ar_text.find("الميناا").unwrap();
    assert!(
        session
            .replace_label_range(
                0,
                p1.place,
                ar_pos..ar_pos + "الميناا".len(),
                "الميناا",
                "الميناء",
            )
            .unwrap()
    );
    assert_eq!(session.pages()[0].nodes[1].label, "Hello الميناء");
    assert!(
        session.pages()[0].nodes[1]
            .html_label
            .as_deref()
            .unwrap()
            .contains("<b>Hello</b>"),
        "inline bold markup preserved"
    );

    // Connector label replacement + undo/redo round-trip.
    let pe = &passages[2];
    assert!(matches!(pe.place, Lettering::Line(_, None)));
    assert!(
        session
            .replace_label_range(0, pe.place, 0..8, "conector", "connector")
            .unwrap()
    );
    assert_eq!(session.pages()[0].edges[0].label, "connector `alpha_1`");
    assert!(session.undo());
    assert_eq!(session.pages()[0].edges[0].label, "conector `alpha_1`");
    assert!(session.redo());
    assert_eq!(session.pages()[0].edges[0].label, "connector `alpha_1`");
}

#[test]
fn shown_page_with_raw_node_exposes_raw_formula_while_inline_editing() {
    let mut session = DiagramSession::new_blank(600., 400.).unwrap();
    session.set_page_math(0, true).unwrap();
    let id = session
        .add_node(
            0,
            NodeKind::Rectangle,
            Box2::new(50., 50., 200., 80.),
            "$$x^2 + y^2 = r^2$$",
        )
        .unwrap();

    let rendered_view = session.shown_page_with(0, None);
    assert!(rendered_view.nodes[0].cell_math(rendered_view.paper.math));

    let editing_view = session.shown_page_with(0, Some(id));
    assert!(
        !editing_view.nodes[0].cell_math(editing_view.paper.math),
        "active inline-edited node temporarily disables math typesetting so caret offsets are 1:1"
    );
    // Underlying session node style remains completely untouched.
    assert!(session.pages()[0].nodes[0].cell_math(session.page_math(0)));
}
