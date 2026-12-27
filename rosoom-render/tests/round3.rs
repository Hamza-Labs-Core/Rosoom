// SPDX-License-Identifier: MPL-2.0
use rosoom_core::*;
use rosoom_render::*;
use std::cell::Cell;
fn svg(body: &str) -> String {
    format!("<svg xmlns='http://www.w3.org/2000/svg' width='100' height='100'>{body}</svg>")
}
fn page(s: &str) -> Page {
    parse(s.as_bytes()).unwrap().pages.remove(0)
}
fn raster(s: &str) -> sk::Pixmap {
    render(&page(&svg(s)), 100, 100, &LocalText).unwrap()
}
fn report(p: &Page, size: u32) -> Preview {
    let scale = size as f32 / p.width.max(p.height);
    viewport_report(
        p,
        size,
        size,
        Transform::from_scale(scale, scale),
        &LocalText,
        &|| false,
    )
    .unwrap()
}
// The stroke must match resvg sample for sample.
fn check_line(body: &str) {
    let pix = raster(body);
    let mut reference = sk::Pixmap::new(100, 100).unwrap();
    reference.fill(sk::Color::WHITE);
    let t = usvg::Tree::from_str(&svg(body), &local_svg_options()).unwrap();
    resvg::render(&t, Transform::identity(), &mut reference.as_mut());
    assert!(
        pix.pixels().iter().any(|p| p.red() < 255),
        "missing axis stroke"
    );
    assert!(pix.data() == reference.data(), "stroke differs from resvg");
}
#[test]
fn horizontal() {
    check_line("<line x1='5' y1='50' x2='95' y2='50' stroke='black'/>")
}
#[test]
fn vertical() {
    check_line("<line x1='50' y1='5' x2='50' y2='95' stroke='black' stroke-width='3'/>")
}
#[test]
fn path_lines() {
    check_line("<path stroke='black' d='M10 70H90'/><path stroke='black' d='M50 20V90'/>")
}
#[test]
fn opacity_lines() {
    check_line(
        "<g opacity='.5'><path stroke='black' d='M10 70H90'/><path stroke='black' d='M50 20V90'/></g>",
    )
}
#[test]
fn thin_and_wide() {
    check_line(
        "<path fill='none' stroke='black' stroke-width='.4' d='M5 5L95 60'/><path fill='none' stroke='navy' stroke-width='9' stroke-linejoin='round' d='M5 90L50 40 95 90'/>",
    )
}
#[test]
fn marker_line() {
    let pix = raster(
        "<marker id='m'><path d='M0 0L4 2 0 4Z'/></marker><line x1='5' y1='50' x2='95' y2='50' stroke='black' marker-end='url(#m)'/>",
    );
    assert!(pix.pixel(50, 50).unwrap().red() < 200, "missing arrow line")
}
#[test]
fn effect_refs() {
    for k in ["pattern", "mask", "clipPath", "marker"] {
        let d=parse(svg(&format!("<{k} id='e'><image href='https://example.test/image' style='cursor:url(https://example.test/c)'/></{k}><rect width='50' height='50' clip-path='url(https://example.test/p)'/>")).as_bytes()).unwrap();
        assert_eq!(d.external.len(), 3, "lost {k} references")
    }
}
#[test]
fn effect_script() {
    for k in ["pattern", "mask", "clipPath", "marker"] {
        assert!(
            parse(svg(&format!("<{k} id='m'><script/></{k}>")).as_bytes()).is_err(),
            "script allowed in {k}"
        )
    }
}
#[test]
fn css_comment() {
    for style in [
        "/*#*/baseline-shift:1e25",
        "fill:#abc/**/;baseline-shift:1e25",
        "/*#",
    ] {
        let s = svg(&format!("<text style='{style}' font-size='9e9'>X</text>"));
        assert!(parse(s.as_bytes()).is_err(), "unsafe CSS value {style}")
    }
    raster("<rect width='9' height='9' style='/* note #1 */fill:#abc'/>");
}
#[test]
fn no_id() {
    raster("<pattern/><rect width='40' height='50'/>");
}
#[test]
fn rewritten_size() {
    let defs = (0..1300)
        .map(|i| format!("<pattern id='p{i}'/>"))
        .collect::<String>();
    raster(&format!("{defs}<rect width='20' height='20'/>"));
}
#[test]
fn removed_use() {
    let pix = raster(
        "<clipPath id='c'><rect id='r' width='20' height='20'/></clipPath><mask id='m'><g id='g'/></mask><use href='#r'/><use href='#g'/><rect x='50' width='10' height='10'/>",
    );
    assert_eq!(pix.pixel(55, 5).unwrap().red(), 0)
}
#[test]
fn subtle_pattern() {
    let pix = raster("<pattern id='p'/><rect width='80' height='80' fill='url(#p)'/>");
    assert!(
        (200..255).contains(&pix.pixel(1, 1).unwrap().red()),
        "opaque grid"
    )
}
#[test]
fn expanded_text() {
    let s = svg(&format!(
        "<defs><text id='x'>{}</text></defs>{}",
        " ".repeat(400),
        "<use href='#x'/>".repeat(50)
    ));
    assert!(
        parse(s.as_bytes())
            .err()
            .is_some_and(|e| e.to_string().contains("text expansion")),
        "expanded text uncapped"
    )
}
fn drawing() -> Page {
    page(
        "<sp><spPr><xfrm><off x='0' y='0'/><ext cx='952500' cy='952500'/></xfrm><prstGeom prst='rect'/><solidFill><srgbClr val='000000'/></solidFill><ln><noFill/></ln></spPr></sp>",
    )
}
fn filled(fill: Fill) -> Page {
    let mut p = drawing();
    let Item::Shape(s) = &mut p.items[0] else {
        panic!()
    };
    s.fill = Some(fill);
    p
}
fn radial() -> Fill {
    Fill::Radial {
        center: (50., 50.),
        radius: 50.,
        stops: (0..256)
            .map(|i| (i as f32 / 255., [0, 0, 255, 255]))
            .collect(),
    }
}
// Thirty-five expensive fills, then a small red square that must survive.
fn shader(fill: Fill) {
    let mut p = filled(fill);
    p.items = vec![p.items[0].clone(); 35];
    p.items.push(Item::Shape(Shape {
        path: PathBuilder::from_rect(sk::Rect::from_xywh(0., 0., 5., 5.).unwrap()),
        fill: Some(Fill::Solid([255, 0, 0, 255])),
        ..Shape::clone(match &p.items[0] {
            Item::Shape(s) => s,
            _ => panic!(),
        })
    }));
    let polls = Cell::new(0);
    let r = viewport_report(
        &p,
        2800,
        2800,
        Transform::from_scale(25., 25.),
        &LocalText,
        &|| {
            polls.set(polls.get() + 1);
            false
        },
    )
    .unwrap();
    assert!(r.partial, "shader work uncharged");
    // The allowance is 800 ms of nominal work in 6 ms bands.
    assert!((60..400).contains(&polls.get()), "{} polls", polls.get());
    let top = r.pixmap.pixel(50, 50).unwrap();
    assert_eq!((top.red(), top.blue()), (255, 0), "later item lost")
}
#[test]
fn image_cost() {
    shader(Fill::Image {
        width: 1,
        height: 1,
        rgba: vec![0, 0, 255, 255].into(),
        repeat: true,
    })
}
#[test]
fn radial_cost() {
    shader(radial())
}
#[test]
fn stops() {
    let stops = (0..=700)
        .map(|i| {
            format!(
                "<stop offset='{:.3}' stop-color='#{:02x}0000'/>",
                i as f32 / 700.,
                i * 255 / 700
            )
        })
        .collect::<String>()
        .replace("0.", ".");
    let body = format!(
        "<radialGradient id='g' fx='.3' fr='.01' spreadMethod='repeat' r='.2'>{stops}</radialGradient>{}<rect width='5' height='5' fill='#0f0'/>",
        "<rect width='100' height='100' fill='url(#g)'/>".repeat(35)
    );
    assert!(svg(&body).len() <= 32768);
    let r = report(&page(&svg(&body)), 2800);
    assert!(r.partial, "gradient stops uncharged");
    assert_eq!(r.pixmap.pixel(50, 50).unwrap().green(), 255);
    // Gradients that do not fit are drawn with less detail, not dropped.
    assert_eq!(r.pixmap.pixel(2000, 2000).unwrap().green(), 0, "fill lost");
    // A long stop list is sampled, not refused: first black, last red.
    let pix = raster(&format!(
        "<linearGradient id='g'>{stops}</linearGradient><rect width='100' height='100' fill='url(#g)'/>"
    ));
    assert!(pix.pixel(1, 50).unwrap().red() < 8 && pix.pixel(98, 50).unwrap().red() > 247)
}
// Count the cancellation polls of a whole render, then stop one half way.
fn polls(p: &Page, scale: f32) -> usize {
    let size = 2800;
    let run = |limit: usize| {
        let calls = Cell::new(0);
        let r = viewport_cancellable(
            p,
            size,
            size,
            Transform::from_scale(scale, scale),
            &LocalText,
            &|| {
                calls.set(calls.get() + 1);
                calls.get() > limit
            },
        );
        (calls.get(), r.is_err())
    };
    let (all, stopped) = run(usize::MAX);
    assert!(!stopped);
    let (seen, stopped) = run(all / 2);
    assert!(stopped && seen == all / 2 + 1, "no in-flight cancellation");
    all
}
#[test]
fn native_bands() {
    // 2600 x 2600 samples of a 256-stop radial: about 0.7 s of nominal work.
    let n = polls(&filled(radial()), 26.);
    assert!(n >= 100, "{n} polls")
}
#[test]
fn drawio_bands() {
    let cells = (0..34)
        .map(|i| format!("<mxCell id='c{i}' vertex='1' parent='1' style='fillColor=#ff0000;gradientColor=#0000ff'><mxGeometry width='850' height='1100' as='geometry'/></mxCell>"))
        .collect::<String>();
    let p = page(&format!(
        "<mxGraphModel pageWidth='850' pageHeight='1100'><root><mxCell id='0'/><mxCell id='1' parent='0'/>{cells}</root></mxGraphModel>"
    ));
    let n = polls(&p, 2800. / 1100.);
    assert!(n >= 100, "{n} polls")
}
#[test]
fn native_stroke() {
    // A wide translucent edge with 2,000 waypoints across the viewport.
    let mut p = drawing();
    p.items = vec![Item::Connector {
        points: (0..2000)
            .map(|i| ((i % 2 * 100) as f32, i as f32 / 20.))
            .collect(),
        stroke: Stroke {
            width: 3.,
            color: [0, 0, 0, 128],
            ..Default::default()
        },
    }];
    let n = polls(&p, 28.);
    assert!(n >= 20, "{n} polls")
}
#[test]
fn svg_bands() {
    // More than 4096 points, translucent, over the whole viewport.
    let s = svg(&format!(
        "<path fill-opacity='.5' d='M0 0{}H100V100H0Z'/>",
        "h.01".repeat(4200)
    ));
    let n = polls(&page(&s), 28.);
    assert!(n >= 15, "{n} polls")
}
#[test]
fn layer_bands() {
    let n = polls(
        &page(&svg("<g opacity='.5'><rect width='100' height='100'/></g>")),
        28.,
    );
    assert!(n >= 20, "{n} polls")
}
#[test]
fn comb() {
    // 2,600 full-height edges: every antialiased scanline sorts all of them.
    let s = svg(&format!(
        "<path d='M0 0{}Z'/><rect width='5' height='5' fill='red'/>",
        "V100h.01V0h.01".repeat(1300)
    ));
    let r = report(&page(&s), 2800);
    assert_eq!(r.pixmap.pixel(50, 50).unwrap().red(), 255)
}
#[test]
fn nested() {
    let p = svg(&format!(
        "{}<rect width='90' height='90'/>{}",
        "<g opacity='.99'>".repeat(30),
        "</g>".repeat(30)
    ));
    let r = report(&page(&p), 100);
    let v = r.pixmap.pixel(20, 20).unwrap().red();
    // 0.99^30 of black over white.
    assert!(!r.partial && (60..72).contains(&v), "{v}")
}
#[test]
fn tiny_groups() {
    let p = page(&svg(
        &"<g opacity='.5'><rect width='2' height='2'/></g>".repeat(400)
    ));
    let r = report(&p, 2800);
    assert!(!r.partial, "tiny layers charged as the canvas");
    assert!(r.pixmap.pixel(10, 10).unwrap().red() < 5)
}
#[test]
fn hidden_groups() {
    let mut p = drawing();
    p.items = vec![
        Item::Group {
            items: p.items,
            transform: Transform::from_translate(500., 500.),
            opacity: 0.5,
            clip: None
        };
        4000
    ];
    let polls = Cell::new(0);
    let r = viewport_report(
        &p,
        2600,
        2600,
        Transform::from_scale(26., 26.),
        &LocalText,
        &|| {
            polls.set(polls.get() + 1);
            false
        },
    )
    .unwrap();
    assert!(!r.partial, "off-screen layers charged");
    // One poll per item and one at the end: no layer was allocated.
    assert_eq!(polls.get(), 4001)
}
#[test]
fn many_layers() {
    // Sixty full-page layers are more than the allowance. The render keeps
    // what fits, folds opacity when a layer no longer does, and reports it.
    let p = page(&svg(
        &"<g opacity='.1'><rect width='100' height='100' fill='blue'/></g>".repeat(60),
    ));
    let r = report(&p, 2800);
    let px = r.pixmap.pixel(1400, 1400).unwrap();
    assert!(r.partial && px.red() < 200 && px.blue() == 255, "{px:?}");
    // The same stack fits a small canvas completely: little white remains.
    let r = report(&p, 300);
    let px = r.pixmap.pixel(150, 150).unwrap();
    assert!(!r.partial && px.red() < 8 && px.blue() == 255, "{px:?}")
}
#[test]
fn partial() {
    // An item beyond the per-path limit is skipped; the page is kept.
    let mut p = drawing();
    let mut b = PathBuilder::new();
    b.move_to(0., 0.);
    for i in 0..200000 {
        b.line_to((i % 100) as f32, (i % 7) as f32)
    }
    let Item::Shape(first) = p.items[0].clone() else {
        panic!()
    };
    p.items.insert(
        0,
        Item::Shape(Shape {
            path: b.finish().unwrap(),
            fill: Some(Fill::Solid([0, 255, 0, 255])),
            ..first
        }),
    );
    let r = report(&p, 500);
    assert!(r.partial, "limit not reported");
    assert_eq!(r.pixmap.pixel(20, 20).unwrap().green(), 0, "page lost")
}
#[test]
fn zoomed_budget() {
    // Ten times the fit zoom of a busy page still yields a raster.
    let cells = (0..40)
        .map(|i| format!("<mxCell id='c{i}' vertex='1' parent='1' value='example.test' style='fillColor=#ff0000;gradientColor=#0000ff'><mxGeometry x='{}' y='{}' width='800' height='1000' as='geometry'/></mxCell>", i % 5, i / 5))
        .collect::<String>();
    let p = page(&format!(
        "<mxGraphModel pageWidth='850' pageHeight='1100'><root><mxCell id='0'/><mxCell id='1' parent='0'/>{cells}</root></mxGraphModel>"
    ));
    let scale = 2800. / 1100. * 10.;
    let r = viewport_report(
        &p,
        2164,
        2800,
        Transform::from_scale(scale, scale),
        &LocalText,
        &|| false,
    )
    .unwrap();
    assert!(r.partial);
    assert!(r.pixmap.pixel(1000, 1000).unwrap().green() < 250)
}
struct Count(Cell<usize>);
impl TextEngine for Count {
    fn layout(&self, _: &TextBox) -> anyhow::Result<Vec<Item>> {
        self.0.set(self.0.get() + 1);
        Ok(vec![])
    }
}
#[test]
fn hidden_text() {
    let cells = (0..600)
        .map(|i| format!("<mxCell id='c{i}' vertex='1' parent='1' value='test'><mxGeometry x='{}' y='20' width='80' height='40' as='geometry'/></mxCell>", if i == 0 { 10 } else { 5000 + i }))
        .collect::<String>();
    let p = page(&format!(
        "<mxGraphModel><root><mxCell id='0'/><mxCell id='1' parent='0'/>{cells}</root></mxGraphModel>"
    ));
    let count = Count(Cell::new(0));
    viewport(&p, 100, 100, Transform::identity(), &count).unwrap();
    assert_eq!(count.0.get(), 1, "off-screen layout")
}
#[cfg(feature = "bundled-fonts")]
#[test]
fn long_word() {
    // One path per line kept every glyph edge active on each scanline.
    let outlines = LocalText
        .layout(&TextBox {
            bounds: Box2::new(0., 0., 4000., 40.),
            text: "x".repeat(300),
            size: 12.,
            ..Default::default()
        })
        .unwrap();
    assert!(outlines.len() >= 6, "{} paths", outlines.len())
}

#[test]
fn gradients_and_sketch_are_visible_in_both_views() {
    let draw = |style: &str, editor: bool| {
        let xml = format!(
            r##"<mxGraphModel pageWidth="100" pageHeight="100"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="s" vertex="1" parent="1" style="fillColor=#FF0000;gradientColor=#0000FF;{style}"><mxGeometry x="10" y="10" width="80" height="80" as="geometry"/></mxCell></root></mxGraphModel>"##
        );
        let p = if editor {
            edit::DiagramSession::from_drawio(xml.as_bytes())
                .unwrap()
                .to_document()
                .unwrap()
                .pages
                .remove(0)
        } else {
            page(&xml)
        };
        render(&p, 100, 100, &LocalText).unwrap()
    };
    for editor in [false, true] {
        for (direction, x, y) in [
            ("south", 50, 25),
            ("north", 50, 75),
            ("east", 25, 50),
            ("west", 75, 50),
        ] {
            let pix = draw(&format!("gradientDirection={direction};"), editor);
            let start = pix.pixel(x, y).unwrap();
            let end = pix.pixel(100 - x, 100 - y).unwrap();
            assert!(
                start.red() > start.blue() && end.blue() > end.red(),
                "{direction}"
            );
        }
        let hidden = draw("fillOpacity=0;glass=1;sketch=1;fillStyle=hachure;", editor);
        assert_eq!(hidden.pixel(50, 25), hidden.pixel(0, 0));
        let plain = draw("", editor);
        for style in [
            "glass=1;",
            "shadow=1;",
            "dashed=1;dashPattern=1 3;",
            "sketch=1;jiggle=3;",
            "sketch=1;fillStyle=hachure;",
        ] {
            let pix = draw(style, editor);
            assert!(pix.data() != plain.data(), "{style}");
            assert!(pix.data() == draw(style, editor).data());
        }
    }
}

#[test]
fn paint_alpha_reaches_screen_png_svg_and_pdf() {
    use std::io::Read;
    let input = r##"<mxGraphModel pageWidth="100" pageHeight="100"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="s" vertex="1" parent="1" style="fillColor=#ff0000;gradientColor=#ff0000;opacity=50;fillOpacity=50;strokeColor=none;"><mxGeometry x="10" y="10" width="80" height="80" as="geometry"/></mxCell></root></mxGraphModel>"##;
    let drawing = edit::DiagramSession::from_drawio(input.as_bytes()).unwrap();
    let p = &drawing.pages()[0];
    let screen = render(
        &drawing.to_document().unwrap().pages[0],
        100,
        100,
        &LocalText,
    )
    .unwrap();
    let centre = screen.pixel(50, 50).unwrap();
    assert_eq!(centre.red(), 255);
    assert!(centre.green().abs_diff(191) <= 1);
    let png = picture_png(
        p,
        Default::default(),
        p.picture_bounds(),
        (100, 100),
        &LocalText,
    )
    .unwrap();
    let decoded = sk::Pixmap::decode_png(&png).unwrap();
    assert!(decoded.pixel(50, 50).unwrap().alpha().abs_diff(64) <= 1);
    let svg = write::write_svg(&drawing, 0).unwrap();
    assert_eq!(svg.matches(r#"stop-opacity="0.251""#).count(), 2);
    let pdf = export_pdf(p, Default::default(), &LocalText).unwrap();
    let start = pdf.windows(7).position(|w| w == b"stream\n").unwrap() + 7;
    let mut pixels = Vec::new();
    flate2::read::ZlibDecoder::new(&pdf[start..])
        .read_to_end(&mut pixels)
        .unwrap();
    assert!(
        pixels
            .as_chunks::<3>()
            .0
            .iter()
            .any(|&[r, g, b]| r == 255 && g.abs_diff(191) <= 1 && g == b)
    );
}
