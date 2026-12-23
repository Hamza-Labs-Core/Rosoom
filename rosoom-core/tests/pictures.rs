// SPDX-License-Identifier: MPL-2.0
//! Cropping, even resizing, and pictures put into a diagram.
use rosoom_core::{Box2, edit::DiagramSession, photo::Photo, write};

/// A picture of 40×20, red on the left and see-through on the right.
fn photo() -> Photo {
    let rgba = (0..40 * 20)
        .flat_map(|i| {
            if i % 40 < 20 {
                [200, 30, 30, 255]
            } else {
                [0; 4]
            }
        })
        .collect();
    Photo::from_rgba(40, 20, rgba).unwrap()
}

/// draw.io's style of that picture.
fn style() -> String {
    let xml = write::write_drawio(&photo().document().unwrap()).unwrap();
    let from = xml.find("shape=image;").unwrap();
    xml[from..].split('"').next().unwrap().to_owned()
}

/// A file with a turned picture, and a shape with things Rosoom keeps as they are.
fn file(turn: f32) -> String {
    format!(
        r#"<mxfile host="Electron" version="27.0.1">
  <diagram id="d" name="Page-1">
    <mxGraphModel dx="800" dy="600" pageWidth="800" pageHeight="600">
      <root>
        <mxCell id="0" />
        <mxCell id="1" parent="0" />
        <mxCell id="photo-1" value="Site" style="{};rotation={turn};myKey=7;" parent="1" vertex="1">
          <mxGeometry x="100" y="100" width="200" height="100" as="geometry" />
        </mxCell>
        <mxCell id="keep-1" value="Keep" style="rounded=1;whiteSpace=wrap;html=1;otherKey=a;" parent="1" vertex="1" unknown="x">
          <mxGeometry x="400" y="100" width="120" height="60" as="geometry" />
        </mxCell>
      </root>
    </mxGraphModel>
  </diagram>
</mxfile>
"#,
        style().trim_end_matches(';')
    )
}

fn open(xml: &str) -> DiagramSession {
    DiagramSession::from_drawio(xml.as_bytes()).unwrap()
}

fn near(a: Box2, b: Box2) {
    let same = |a: f32, b: f32| (a - b).abs() < 0.05;
    assert!(
        same(a.x, b.x) && same(a.y, b.y) && same(a.w, b.w) && same(a.h, b.h),
        "{a:?} is not {b:?}"
    );
}

#[test]
fn a_crop_changes_only_the_picture_in_the_file() {
    let mut doc = open(&file(0.));
    let before = write::write_drawio(&doc).unwrap();
    let id = doc.pages()[0].nodes[0].id;
    let whole = Box2::new(100., 100., 200., 100.);
    near(doc.pages()[0].crop_boxes(id).unwrap().0, whole);
    let part = Box2::new(150., 110., 100., 60.);
    assert!(doc.crop_picture(0, id, part).unwrap());
    assert!(!doc.crop_picture(0, id, part).unwrap());
    let after = write::write_drawio(&doc).unwrap();
    let changed: Vec<_> = before
        .lines()
        .zip(after.lines())
        .filter(|(a, b)| a != b)
        .collect();
    assert_eq!(before.lines().count(), after.lines().count());
    assert_eq!(changed.len(), 2, "{changed:?}");
    assert!(changed[0].1.contains("clipPath=inset("), "{}", changed[0].1);
    assert!(changed[0].1.contains("myKey=7;"));
    assert!(changed[1].1.contains("mxGeometry"));

    let mut again = open(&after);
    let id2 = again.pages()[0].nodes[0].id;
    let (all, shown) = again.pages()[0].crop_boxes(id2).unwrap();
    near(all, whole);
    near(shown, part);
    // All of it comes back.
    assert!(again.crop_picture(0, id2, all).unwrap());
    assert!(!write::write_drawio(&again).unwrap().contains("clipPath"));
    near(again.pages()[0].nodes[0].bounds, whole);

    doc.undo();
    assert_eq!(write::write_drawio(&doc).unwrap(), before);
    doc.redo();
    assert_eq!(write::write_drawio(&doc).unwrap(), after);
}

#[test]
fn a_crop_never_shows_more_than_there_is() {
    let mut doc = open(&file(0.));
    let id = doc.pages()[0].nodes[0].id;
    let far = Box2::new(-900., -900., 5000., 5000.);
    assert!(!doc.crop_picture(0, id, far).unwrap());
    assert!(
        doc.crop_picture(0, id, Box2::new(290., 190., 0.5, 0.5))
            .unwrap()
    );
    near(
        doc.pages()[0].nodes[0].bounds,
        Box2::new(290., 190., 8., 8.),
    );
    // Only a picture can be cropped.
    let shape = doc.pages()[0].nodes[1].id;
    assert!(doc.pages()[0].crop_boxes(shape).is_none());
    assert!(doc.crop_picture(0, shape, far).is_err());
}

#[test]
fn a_turned_picture_stays_where_it_is() {
    let mut doc = open(&file(90.));
    let id = doc.pages()[0].nodes[0].id;
    // The left half, which is the upper half once turned.
    assert!(
        doc.crop_picture(0, id, Box2::new(100., 100., 100., 100.))
            .unwrap()
    );
    let node = &doc.pages()[0].nodes[0];
    near(node.bounds, Box2::new(150., 50., 100., 100.));
    assert_eq!(node.rotation_deg, 90.);
}

#[test]
fn a_copy_keeps_the_crop() {
    let mut doc = open(&file(0.));
    let id = doc.pages()[0].nodes[0].id;
    doc.crop_picture(0, id, Box2::new(100., 100., 80., 100.))
        .unwrap();
    let xml = doc.pages()[0].clipboard_xml(&[id], None).unwrap();
    let copy = open(&xml);
    let (all, shown) = copy.pages()[0]
        .crop_boxes(copy.pages()[0].nodes[0].id)
        .unwrap();
    assert!((all.w - 200.).abs() < 0.05 && (shown.w - 80.).abs() < 0.05);
    let source = copy.pages()[0].clone();
    let pasted = doc.paste_page(0, 0, &source, 300., 300.).unwrap();
    let (all, _) = doc.pages()[0].crop_boxes(pasted[0]).unwrap();
    assert!((all.w - 200.).abs() < 0.05);
}

#[test]
fn an_exported_picture_is_cropped_too() {
    let mut doc = open(&file(0.));
    let id = doc.pages()[0].nodes[0].id;
    assert!(!write::write_svg(&doc, 0).unwrap().contains("clip-path"));
    doc.crop_picture(0, id, Box2::new(100., 100., 80., 100.))
        .unwrap();
    let svg = write::write_svg(&doc, 0).unwrap();
    assert!(svg.contains("<clipPath id=\"crop"), "{svg}");
    assert!(svg.contains("clip-path=\"url(#crop"), "{svg}");
}

#[test]
fn proportions_are_locked_in_the_file() {
    let mut doc = open(&file(0.));
    let ids: Vec<_> = doc.pages()[0].nodes.iter().map(|n| n.id).collect();
    assert!(doc.pages()[0].nodes[0].keeps_ratio());
    assert!(!doc.pages()[0].nodes[1].keeps_ratio());
    assert!(doc.keep_ratio(0, &ids, true).unwrap());
    assert!(!doc.keep_ratio(0, &ids, true).unwrap());
    let xml = write::write_drawio(&doc).unwrap();
    let line = xml.lines().find(|l| l.contains("keep-1")).unwrap();
    assert!(line.contains("aspect=fixed") && line.contains("otherKey=a"));
    let mut again = open(&xml);
    assert!(again.pages()[0].nodes.iter().all(|n| n.keeps_ratio()));
    let ids: Vec<_> = again.pages()[0].nodes.iter().map(|n| n.id).collect();
    assert!(again.keep_ratio(0, &ids, false).unwrap());
    let open_again = open(&write::write_drawio(&again).unwrap());
    assert!(!open_again.pages()[0].nodes.iter().any(|n| n.keeps_ratio()));
    again.undo();
    assert!(again.pages()[0].nodes.iter().all(|n| n.keeps_ratio()));
}

#[test]
fn a_new_shape_can_keep_its_proportions() {
    use rosoom_core::edit::NodeKind;
    let mut doc = DiagramSession::new_blank(800., 600.).unwrap();
    let id = doc
        .insert_node(0, 0, NodeKind::Diamond, Box2::new(10., 10., 90., 60.), "")
        .unwrap();
    assert!(doc.keep_ratio(0, &[id], true).unwrap());
    let again = open(&write::write_drawio(&doc).unwrap());
    let node = &again.pages()[0].nodes[0];
    assert!(node.keeps_ratio());
    assert_eq!(node.kind, NodeKind::Diamond);
}
