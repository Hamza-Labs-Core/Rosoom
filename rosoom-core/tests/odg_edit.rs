// SPDX-License-Identifier: MPL-2.0
//! Editable OpenDocument Drawing (`.odg`) import tests (`Closes #116`):
//! pages, master layouts, layers, shapes, groups, attached connectors, styles,
//! Arabic/RTL text, `.drawio` round-trip, and honest unsupported-feature reporting.
use rosoom_core::{
    Align, Arrow, Box2, ConnectorCurve, Fill, Item, Part,
    edit::{DiagramSession, NodeKind, Port},
    parse,
    write::write_drawio,
};
use std::io::{Cursor, Write};

fn zip_odg(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = zip::ZipWriter::new(Cursor::new(vec![]));
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    out.start_file("mimetype", stored).unwrap();
    out.write_all(b"application/vnd.oasis.opendocument.graphics")
        .unwrap();
    let deflated = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in parts {
        out.start_file(*name, deflated).unwrap();
        out.write_all(bytes).unwrap();
    }
    out.finish().unwrap().into_inner()
}

#[test]
fn editable_odg_imports_pages_layers_styles_connectors_groups_images_and_arabic_rtl() {
    let png_bytes = {
        let mut px = tiny_skia::Pixmap::new(4, 4).unwrap();
        px.fill(tiny_skia::Color::from_rgba8(14, 116, 144, 255));
        px.encode_png().unwrap()
    };

    let styles_xml = r##"<?xml version="1.0" encoding="UTF-8"?>
<office:document-styles
    xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
    xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
    xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"
    xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
    xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0">
  <office:styles>
    <draw:marker draw:name="Arrow" svg:viewBox="0 0 20 30" svg:d="M10 0l-10 30h20z"/>
    <draw:marker draw:name="Diamond" svg:viewBox="0 0 20 20" svg:d="M10 0l10 10-10 10-10-10z"/>
    <draw:stroke-dash draw:name="Fine_20_Dashed" draw:dots1="1" draw:dots1-length="0.2cm" draw:distance="0.15cm"/>
    <draw:gradient draw:name="CyanGrad" draw:style="linear" draw:start-color="#CFFAFE" draw:end-color="#0E7490" draw:angle="900"/>
    <style:style style:name="BaseShape" style:family="graphic">
      <style:graphic-properties draw:fill="solid" draw:fill-color="#E0F2FE" svg:stroke-color="#0369A1" svg:stroke-width="2px"/>
      <style:text-properties fo:font-size="14pt" fo:color="#0F172A"/>
    </style:style>
  </office:styles>
  <office:automatic-styles>
    <style:page-layout style:name="PM1">
      <style:page-layout-properties fo:page-width="10in" fo:page-height="7.5in" fo:background-color="#F8FAFC"/>
    </style:page-layout>
    <style:page-layout style:name="PM2">
      <style:page-layout-properties fo:page-width="8in" fo:page-height="6in"/>
    </style:page-layout>
  </office:automatic-styles>
  <office:master-styles>
    <draw:layer-set>
      <draw:layer draw:name="layout" draw:display="always"/>
      <draw:layer draw:name="شبكة خلفية" draw:display="always" draw:protected="true"/>
      <draw:layer draw:name="ملاحظات مخفية" draw:display="none"/>
    </draw:layer-set>
    <style:master-page style:name="Default" style:page-layout-name="PM1"/>
    <style:master-page style:name="Compact" style:page-layout-name="PM2"/>
  </office:master-styles>
</office:document-styles>"##;

    let content_xml = r##"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content
    xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
    xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
    xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
    xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"
    xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
    xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"
    xmlns:xlink="http://www.w3.org/1999/xlink">
  <office:automatic-styles>
    <style:style style:name="StartBox" style:family="graphic" style:parent-style-name="BaseShape">
      <style:graphic-properties draw:fill-color="#BAE6FD"/>
      <style:paragraph-properties style:writing-mode="rl-tb" fo:text-align="start"/>
      <style:text-properties fo:font-weight="bold"/>
    </style:style>
    <style:style style:name="DecisionStyle" style:family="graphic" style:parent-style-name="BaseShape">
      <style:graphic-properties draw:fill="gradient" draw:fill-gradient-name="CyanGrad"/>
    </style:style>
    <style:style style:name="FlowEdge" style:family="graphic">
      <style:graphic-properties draw:stroke="dash" draw:stroke-dash="Fine_20_Dashed" svg:stroke-color="#0E7490" svg:stroke-width="2px" draw:marker-start="Diamond" draw:marker-end="Arrow"/>
      <style:paragraph-properties style:writing-mode="rl-tb"/>
    </style:style>
  </office:automatic-styles>
  <office:body>
    <office:drawing>
      <draw:page draw:name="مسار الطلب" draw:master-page-name="Default">
        <draw:rect draw:id="s1" draw:layer="layout" draw:style-name="StartBox" draw:corner-radius="8px"
                   svg:x="1in" svg:y="1in" svg:width="2in" svg:height="1in">
          <text:p>استلام الطلب</text:p>
        </draw:rect>
        <draw:custom-shape draw:id="s2" draw:layer="layout" draw:style-name="DecisionStyle"
                           svg:x="5in" svg:y="1in" svg:width="2in" svg:height="1in">
          <text:p>فحص الاعتماد</text:p>
          <draw:enhanced-geometry draw:type="flowchart-decision"/>
        </draw:custom-shape>
        <draw:connector draw:layer="layout" draw:style-name="FlowEdge" draw:type="standard"
                        draw:start-shape="s1" draw:start-glue-point="3"
                        draw:end-shape="s2" draw:end-glue-point="1"
                        svg:x1="3in" svg:y1="1.5in" svg:x2="5in" svg:y2="1.5in">
          <text:p>انتقال فوري</text:p>
        </draw:connector>
        <draw:g draw:layer="شبكة خلفية">
          <draw:ellipse svg:x="1in" svg:y="3in" svg:width="1in" svg:height="1in" draw:style-name="BaseShape">
            <text:p>A</text:p>
          </draw:ellipse>
          <draw:frame svg:x="2.5in" svg:y="3in" svg:width="1.5in" svg:height="0.75in">
            <draw:text-box>
              <text:p>عنوان فرعي</text:p>
            </draw:text-box>
          </draw:frame>
        </draw:g>
        <draw:a xlink:href="#تفاصيل">
          <draw:frame draw:layer="layout" svg:x="5in" svg:y="3in" svg:width="1in" svg:height="1in">
            <draw:image xlink:href="Pictures/icon.png"/>
          </draw:frame>
        </draw:a>
        <draw:rect draw:layer="ملاحظات مخفية" svg:x="1in" svg:y="5in" svg:width="1.5in" svg:height="0.75in">
          <text:p>مسودة داخلية</text:p>
        </draw:rect>
      </draw:page>
      <draw:page draw:name="تفاصيل" draw:master-page-name="Compact">
        <draw:line svg:x1="0.5in" svg:y1="0.5in" svg:x2="3.5in" svg:y2="2.5in" draw:style-name="FlowEdge"/>
      </draw:page>
    </office:drawing>
  </office:body>
</office:document-content>"##;

    let bytes = zip_odg(&[
        ("styles.xml", styles_xml.as_bytes()),
        ("content.xml", content_xml.as_bytes()),
        ("Pictures/icon.png", &png_bytes),
    ]);

    let (mut session, unshown) = DiagramSession::from_odg(&bytes).unwrap();
    assert!(unshown.is_empty(), "unexpected unshown: {unshown:?}");
    assert!(
        !session.import_simplified(),
        "clean ODG should not set import_simplified"
    );
    assert_eq!(session.pages().len(), 2);

    let p0 = &session.pages()[0];
    assert_eq!(p0.name, "مسار الطلب");
    assert_eq!((p0.width, p0.height), (960., 720.));
    assert_eq!(p0.background.as_deref(), Some("#F8FAFC"));

    // Layers preserve visibility and protection.
    assert_eq!(p0.layers.len(), 3);
    assert_eq!(p0.layers[0].name, "layout");
    assert!(!p0.layers[0].hidden && !p0.layers[0].locked);
    assert_eq!(p0.layers[1].name, "شبكة خلفية");
    assert!(!p0.layers[1].hidden && p0.layers[1].locked);
    assert_eq!(p0.layers[2].name, "ملاحظات مخفية");
    assert!(p0.layers[2].hidden);

    // StartBox: rounded rect, inherited stroke #0369A1 width 2px, overridden fill #BAE6FD, bold RTL start-aligned (= Right).
    let start = p0.nodes.iter().find(|n| n.label == "استلام الطلب").unwrap();
    assert_eq!(start.kind, NodeKind::RoundedRect);
    assert_eq!(start.bounds, Box2::new(96., 96., 192., 96.));
    assert_eq!(start.fill, Some([0xBA, 0xE6, 0xFD, 255]));
    assert_eq!(start.stroke, [0x03, 0x69, 0xA1, 255]);
    assert!((start.stroke_width - 2.).abs() < 0.01);
    assert_eq!(start.rtl, Some(true));
    assert!(start.headline);

    // Grouped ellipse and text-box frame labels are preserved without XML indentation noise.
    assert!(
        p0.nodes
            .iter()
            .any(|n| n.label == "A" && n.group_id.is_some())
    );
    assert!(
        p0.nodes.iter().any(|n| n.label == "عنوان فرعي"
            && n.kind == NodeKind::TextBox
            && n.group_id.is_some())
    );

    // Decision custom-shape maps to Diamond with gradient fill.
    let decision = p0.nodes.iter().find(|n| n.label == "فحص الاعتماد").unwrap();
    assert_eq!(decision.kind, NodeKind::Diamond);

    // Attached connector between s1 (East, glue 3) and s2 (West, glue 1), dashed, Diamond->Arrow, RTL label.
    assert_eq!(p0.edges.len(), 1);
    let edge = &p0.edges[0];
    assert_eq!(edge.from_node, Some((start.id, Port::East)));
    assert_eq!(edge.to_node, Some((decision.id, Port::West)));
    assert_eq!(edge.label, "انتقال فوري");
    assert_eq!(edge.rtl, Some(true));
    assert!(edge.orthogonal);
    assert!(!edge.stroke.dash.is_empty());
    assert!(edge.stroke.start_arrow);
    assert_eq!(edge.stroke.start_kind, Arrow::Diamond);
    assert!(edge.stroke.end_arrow);
    assert_eq!(edge.stroke.end_kind, Arrow::Triangle);

    // Lowered scene preserves linear gradient, RTL right alignment, and bold text.
    let lowered = session.to_document().unwrap();
    assert!(lowered.pages[0].items.iter().any(|item| matches!(
        item,
        Item::Shape(s) if matches!(s.fill, Some(Fill::Linear { .. }))
    )));
    assert!(lowered.pages[0].items.iter().any(|item| matches!(
        item,
        Item::Text(t) if t.text == "استلام الطلب" && t.align == Align::Right && t.bold && t.rtl == Some(true)
    )));

    // Page 2 has Compact dimensions and 1 line edge.
    let p1 = &session.pages()[1];
    assert_eq!(p1.name, "تفاصيل");
    assert_eq!((p1.width, p1.height), (768., 576.));
    assert_eq!(p1.edges.len(), 1);
    assert!(!p1.edges[0].orthogonal);
    assert_eq!(p1.edges[0].stroke.curve, ConnectorCurve::Straight);

    // Edit the imported node and round-trip cleanly through .drawio!
    let start_id = start.id;
    session
        .set_node_label(0, start_id, "استلام وتوثيق الطلب", Some(true))
        .unwrap();
    let drawio_xml = write_drawio(&session).unwrap();
    let parsed_drawio = parse(drawio_xml.as_bytes()).unwrap();
    assert!(
        parsed_drawio.pages[0]
            .links
            .iter()
            .any(|(_, url)| url == "data:page/id,odg-1")
    );
    let reopened = DiagramSession::from_drawio(drawio_xml.as_bytes()).unwrap();
    assert_eq!(reopened.pages().len(), 2);
    let reopened_start = reopened.pages()[0]
        .nodes
        .iter()
        .find(|n| n.label == "استلام وتوثيق الطلب")
        .unwrap();
    assert_eq!(reopened_start.rtl, Some(true));
    assert_eq!(
        reopened.pages()[0].edges[0].from_node.map(|(_, p)| p),
        Some(Port::East)
    );
    assert_eq!(
        reopened.pages()[0].edges[0].to_node.map(|(_, p)| p),
        Some(Port::West)
    );

    // Existing view-only parse(&bytes) also remains valid.
    assert_eq!(parse(&bytes).unwrap().pages.len(), 2);
}

#[test]
fn odg_reports_unsupported_features_honestly_and_rejects_hostile_inputs() {
    let content_xml = r##"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content
    xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
    xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"
    xmlns:dr3d="urn:oasis:names:tc:opendocument:xmlns:dr3d:1.0"
    xmlns:anim="urn:oasis:names:tc:opendocument:xmlns:animation:1.0"
    xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
    xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"
    xmlns:xlink="http://www.w3.org/1999/xlink">
  <office:body>
    <office:drawing>
      <draw:page draw:name="تحذيرات">
        <office:forms><form:form xmlns:form="urn:oasis:names:tc:opendocument:xmlns:form:1.0"/></office:forms>
        <dr3d:scene draw:name="مجسم"><dr3d:cube/></dr3d:scene>
        <draw:frame draw:name="جدول مضمن" svg:x="1in" svg:y="1in" svg:width="2in" svg:height="1in">
          <draw:object xlink:href="./Object 1"/>
        </draw:frame>
        <draw:frame draw:name="صورة بعيدة" svg:x="4in" svg:y="1in" svg:width="2in" svg:height="1in">
          <draw:image xlink:href="https://example.invalid/remote.png"/>
        </draw:frame>
        <draw:custom-shape draw:name="معادلة" svg:x="1in" svg:y="3in" svg:width="2in" svg:height="1in">
          <text:p>شكل معادلة</text:p>
          <draw:enhanced-geometry draw:type="non-primitive" draw:enhanced-path="M ?f0 0 L 100 100 Z">
            <draw:equation draw:name="f0" draw:formula="$0 + 10"/>
          </draw:enhanced-geometry>
        </draw:custom-shape>
        <draw:frame draw:name="مائل" draw:transform="skewX(0.4)" svg:x="4in" svg:y="3in" svg:width="1.5in" svg:height="1in">
          <draw:text-box><text:p>نص محفوظ</text:p></draw:text-box>
        </draw:frame>
        <anim:par/>
      </draw:page>
    </office:drawing>
  </office:body>
</office:document-content>"##;

    let bytes = zip_odg(&[
        ("content.xml", content_xml.as_bytes()),
        ("Basic/Standard/Module1.xml", b"<script:module/>"),
    ]);
    let (session, unshown) = DiagramSession::from_odg(&bytes).unwrap();
    assert_eq!(session.pages().len(), 1);
    // Editable shapes and text still came through despite unsupported neighbours.
    assert!(
        session.pages()[0]
            .nodes
            .iter()
            .any(|n| n.label == "نص محفوظ")
    );
    assert!(
        session.pages()[0]
            .nodes
            .iter()
            .any(|n| n.label == "شكل معادلة")
    );

    let parts: Vec<&Part> = unshown.iter().map(|u| &u.part).collect();
    assert!(parts.contains(&&Part::Macros), "missing Macros: {parts:?}");
    assert!(parts.contains(&&Part::ThreeD), "missing ThreeD: {parts:?}");
    assert!(parts.contains(&&Part::Object), "missing Object: {parts:?}");
    assert!(
        parts.contains(&&Part::ExternalPicture),
        "missing ExternalPicture: {parts:?}"
    );
    assert!(
        parts.contains(&&Part::CustomGeometry),
        "missing CustomGeometry: {parts:?}"
    );
    assert!(
        parts.contains(&&Part::SkewTransform),
        "missing SkewTransform: {parts:?}"
    );
    assert!(
        parts.contains(&&Part::Animation),
        "missing Animation: {parts:?}"
    );
    assert!(
        parts.contains(&&Part::FormControl),
        "missing FormControl: {parts:?}"
    );

    // Hostile cyclic styles must terminate cleanly without stack overflow.
    let cyclic_styles = r##"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content
    xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
    xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
    xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"
    xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0">
  <office:automatic-styles>
    <style:style style:name="S1" style:family="graphic" style:parent-style-name="S2"/>
    <style:style style:name="S2" style:family="graphic" style:parent-style-name="S1"/>
  </office:automatic-styles>
  <office:body><office:drawing><draw:page draw:name="P1">
    <draw:rect draw:style-name="S1" svg:x="10px" svg:y="10px" svg:width="80px" svg:height="40px"/>
  </draw:page></office:drawing></office:body>
</office:document-content>"##;
    let (cyclic_session, _) =
        DiagramSession::from_odg(&zip_odg(&[("content.xml", cyclic_styles.as_bytes())])).unwrap();
    assert_eq!(cyclic_session.pages()[0].nodes.len(), 1);
}
