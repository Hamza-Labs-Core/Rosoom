// SPDX-License-Identifier: MPL-2.0
//! Printing and "Save as PDF" from the editor. The printers only take notes.
use i_slint_backend_testing::ElementHandle;
use maktab_kit::files::{self, Answer};
use maktab_kit::print::{
    Cancel, Error, Printout, Result, Setup, Source,
    preview::Preview,
    session::Printers,
    setup::{Margins, Orientation, Paper as Sized, Scale},
    system::{JobOptions, Printer},
};
use rosoom_core::{
    edit::DiagramSession,
    picture::{Background, PictureOptions},
};
use rosoom_render::{LocalText, picture_region};
use rosoom_slint::print::{self, Desktop, Paper};
use rosoom_slint::{EditorWindow, PrintState, editor};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, Model, PhysicalSize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[path = "support/view_only.rs"]
mod view_only;

fn sample(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../docs")
        .join(name)
}

fn session(name: &str) -> DiagramSession {
    print::use_fonts().unwrap();
    DiagramSession::from_drawio(&std::fs::read(sample(name)).unwrap()).unwrap()
}

/// Large slanted labels, whose font has no letters of its own for them.
fn slanted() -> DiagramSession {
    print::use_fonts().unwrap();
    let cell = |id: u8, y: u32, text: &str| {
        format!(
            r#"<mxCell id="{id}" value="{text}" style="rounded=0;fontFamily=Alexandria;fontSize=90;fontStyle=2" vertex="1" parent="1"><mxGeometry x="20" y="{y}" width="620" height="160" as="geometry"/></mxCell>"#
        )
    };
    // One word with a line under it, among others.
    let words = r#"<mxCell id="4" value="One &lt;u&gt;word&lt;/u&gt; only" style="html=1;fontSize=60" vertex="1" parent="1"><mxGeometry x="20" y="420" width="620" height="120" as="geometry"/></mxCell>"#;
    let cells = cell(2, 20, "Hillside") + &cell(3, 220, "الطلبات") + words;
    let xml = format!(
        r#"<mxfile><diagram id="a" name="A"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel></diagram></mxfile>"#
    );
    DiagramSession::from_drawio(xml.as_bytes()).unwrap()
}

fn build(paper: &Paper, setup: &Setup) -> Printout {
    paper.build(setup, &Cancel::default()).unwrap()
}

/// Keeps the file for other PDF readers, with the text they must find.
fn keep(name: &str, job: &Printout, pages: &[&[&str]]) {
    let Some(folder) = std::env::var_os("ROSOOM_PRINT_OUT") else {
        return;
    };
    let folder = PathBuf::from(folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(name).with_extension("pdf"), &job.pdf).unwrap();
    let mut pages: Vec<String> = pages.iter().map(|lines| lines.join("\n")).collect();
    pages.resize(job.sheets.len(), String::new());
    let text = pages.join("\n\u{c}\n");
    std::fs::write(folder.join(name).with_extension("txt"), text).unwrap();
}

/// The fonts in a PDF, without the letters that mark a part of a font.
fn fonts(pdf: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(pdf);
    let names = text.split("/BaseFont").skip(1).map(|rest| {
        let name = rest.trim_start().trim_start_matches('/');
        let end = name.find(|c: char| !c.is_ascii_alphanumeric() && !"+-_".contains(c));
        let name = &name[..end.unwrap_or(name.len())];
        name.split_once('+').map_or(name, |(_, name)| name).into()
    });
    let mut names: Vec<String> = names.collect();
    names.sort();
    names.dedup();
    names
}

/// A drawing is on paper what it is on screen, text and arrows included.
#[test]
fn a_page_is_the_drawing_on_screen() {
    for (name, words) in [
        ("orders-en", &["Orders cluster", "Load balancer"][..]),
        ("orders-ar", &["عنقود الطلبات", "موازن الحمل"][..]),
        ("web-ar", &[][..]),
        ("example", &[][..]),
        ("slanted", &["Hillside", "الطلبات", "One word only"][..]),
    ] {
        let drawing = match name {
            "slanted" => slanted(),
            _ => session(&format!("{name}.drawio")),
        };
        let page = &drawing.pages()[0];
        let paper = Paper::new(&drawing, 0, name).unwrap();
        // One sheet, as large as the drawing.
        let mut setup = paper.config(false).setup;
        setup.paper = Sized::Document;
        setup.margins = Margins::Document;
        setup.scale = Scale::Actual;
        let job = build(&paper, &setup);
        assert_eq!(job.sheets.len(), 1);
        let pdf = Preview::open(Arc::new(job.pdf.clone())).unwrap();
        let printed = pdf.page(0, 100. / 72., &Cancel::default()).unwrap();
        let (w, h) = (printed.width, printed.height);
        let options = PictureOptions {
            target: Background::White,
        };
        let area = page.picture_bounds();
        let shown = picture_region(page, options, area, w, h, &LocalText).unwrap();
        // The picture has no paper of its own.
        let shade = |x: u32, y: u32| {
            let p = shown.pixel(x, y).unwrap();
            let bare = 3 * (255 - i32::from(p.alpha()));
            i32::from(p.red()) + i32::from(p.green()) + i32::from(p.blue()) + bare
        };
        let at = |x: u32, y: u32| {
            let i = ((y * w + x) * 4) as usize;
            let rgb = &printed.rgba[i..i + 3];
            rgb.iter().map(|&v| i32::from(v)).sum::<i32>()
        };
        let (mut far, mut ink) = (0, 0);
        for y in 2..h - 2 {
            for x in 2..w - 2 {
                let here = shade(x, y);
                ink += u32::from(here < 600);
                let near = (y - 2..=y + 2)
                    .flat_map(|y| (x - 2..=x + 2).map(move |x| (x, y)))
                    .map(|(x, y)| (at(x, y) - here).abs())
                    .min()
                    .unwrap();
                far += u32::from(near > 200);
            }
        }
        assert!(ink > 500, "{name} is empty");
        assert!(far * 300 < w * h, "{name}: {far} pixels of {}", w * h);
        keep(name, &job, &[words]);
    }
}

/// `%name%` in a label is printed as the value it stands for.
#[test]
fn printed_figure_carries_shape_description() -> anyhow::Result<()> {
    let xml = r#"<mxfile><diagram name="Plan"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><object id="a" label="A" description="رسم"><mxCell vertex="1" parent="1"><mxGeometry x="20" y="20" width="100" height="60" as="geometry"/></mxCell></object></root></mxGraphModel></diagram></mxfile>"#;
    let drawing = DiagramSession::from_drawio(xml.as_bytes())?;
    let paper = Paper::new(&drawing, 0, "Plan")?;
    let job = build(&paper, &paper.config(false).setup);
    let pdf = lopdf::Document::load_mem(&job.pdf)?;
    let content = pdf.get_page_content(pdf.page_iter().next().unwrap());
    assert!(String::from_utf8_lossy(&content).contains("/Alt <FEFF0041003A0020063106330645>"));
    Ok(())
}

#[test]
fn placeholders_are_printed_as_their_values() {
    let file = |label: &str| {
        let shape = format!(
            r#"<object id="a" label="{label}" placeholders="1"><mxCell style="rounded=0;" vertex="1" parent="1"><mxGeometry x="20" y="20" width="260" height="60" as="geometry"/></mxCell></object>"#
        );
        let xml = format!(
            r#"<mxfile vars='{{"team":"Harbour"}}'><diagram id="p" name="Plan"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{shape}</root></mxGraphModel></diagram></mxfile>"#
        );
        let drawing = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let paper = Paper::new(&drawing, 0, "Plan").unwrap();
        build(&paper, &paper.config(false).setup)
    };
    let job = file("%team% %page%");
    assert!(
        job.pdf == file("Harbour Plan").pdf,
        "the names were printed"
    );
    keep("placeholders", &job, &[&["Harbour Plan"]]);
}

#[test]
fn poster_guides_describe_the_print_controls() {
    let drawing = session("orders-en.drawio");
    let paper = Paper::new(&drawing, 0, "Orders").unwrap();
    let config = paper.with_diagram(&drawing).config(false);
    for (arabic, guide, example) in [
        (
            false,
            include_str!("../../docs/guide/en/02-open-and-save.md"),
            "B2",
        ),
        (
            true,
            include_str!("../../docs/guide/ar/02-open-and-save.md"),
            "ب٢",
        ),
    ] {
        assert!(guide.contains(example));
        for id in ["labels", "marks", "overlap", "diagram"] {
            let extra = config.extras.iter().find(|e| e.id == id).unwrap();
            assert!(guide.contains(if arabic { extra.label.1 } else { extra.label.0 }));
        }
    }
}

#[test]
fn sheets_follow_the_choices() {
    let drawing = session("orders-ar.drawio");
    let paper = Paper::new(&drawing, 0, "الطلبات").unwrap();
    let mut setup = paper.config(true).setup;
    setup.paper = Sized::A4;
    let one = build(&paper, &setup);
    assert_eq!(one.sheets.len(), 1);
    setup.orientation = Orientation::Portrait;
    setup.options.insert("sheets", 2);
    setup.options.insert("overlap", 1);
    let poster = build(&paper, &setup);
    assert!(poster.sheets.len() >= 3 && poster.sheets.len().is_multiple_of(3));
    assert!(poster.sheets.iter().all(|s| s.0 < s.1));
    // The same letters as on one sheet, all in the font of the drawing.
    assert_eq!(fonts(&one.pdf), ["Alexandria-Regular"]);
    assert_eq!(fonts(&poster.pdf), fonts(&one.pdf));
    keep("poster-ar", &poster, &[]);
    let render = |job: &Printout| {
        Preview::open(Arc::new(job.pdf.clone()))
            .unwrap()
            .page(0, 1., &Cancel::default())
            .unwrap()
    };
    let plain = render(&poster);
    setup.options.insert("marks", 1);
    setup.pages = "1".into();
    let cuts = render(&build(&paper, &setup));
    assert!(plain.rgba != cuts.rgba, "missing cut marks");
    for (language, expected) in [(1, "A1"), (2, "أ١")] {
        setup.options.insert("labels", language);
        let marked = build(&paper, &setup);
        assert_eq!(marked.sheets.len(), 1);
        let labeled = render(&marked);
        let top = 29 * labeled.width as usize * 4;
        assert!(cuts.rgba[..top] != labeled.rgba[..top], "missing label");
        assert!(
            cuts.rgba[top..] == labeled.rgba[top..],
            "label outside margin"
        );
        keep(&format!("poster-label-{language}"), &marked, &[&[expected]]);
    }
    setup.pages = "999".into();
    let cancel = Cancel::default();
    assert_eq!(paper.build(&setup, &cancel), Err(Error::NoPages));
    cancel.cancel();
    setup.pages.clear();
    assert_eq!(paper.build(&setup, &cancel), Err(Error::Cancelled));
}

/// A drawing Rosoom can only show prints all the same, with its links.
#[test]
fn a_viewed_drawing_prints_every_page() {
    for (name, arabic, words) in [
        ("viewed-en", false, ["Order", "Shipping"]),
        ("viewed-ar", true, ["الطلب", "الشحن"]),
    ] {
        let file = view_only::drawing(arabic, view_only::LINK);
        let pages: Vec<_> = rosoom_core::parse(file.as_bytes())
            .unwrap()
            .pages
            .into_iter()
            .map(Arc::new)
            .collect();
        let paper = Paper::viewed(&pages, 0, name).unwrap();
        let mut setup = paper.config(arabic).setup;
        assert_eq!(build(&paper, &setup).sheets.len(), 1);
        setup.options.insert("what", 1);
        let job = build(&paper, &setup);
        assert_eq!(job.sheets.len(), 3);
        assert!(!job.partial);
        keep(name, &job, &[&words]);
    }
}

/// The links of shapes and of words are in the PDF of a drawing that is
/// edited, where the shape or the word is, and only if they are web links.
#[test]
fn an_edited_drawing_keeps_its_links() {
    print::use_fonts().unwrap();
    let shape = |id: &str, link: &str, x: u32| {
        format!(
            r#"<UserObject id="{id}" label="{id}" link="{link}"><mxCell style="rounded=0" vertex="1" parent="1"><mxGeometry x="{x}" y="20" width="100" height="50" as="geometry"/></mxCell></UserObject>"#
        )
    };
    let words = r#"<mxCell id="w" value="Read &lt;a href=&quot;https://example.com/words&quot;&gt;this&lt;/a&gt; first" style="html=1" vertex="1" parent="1"><mxGeometry x="20" y="120" width="300" height="60" as="geometry"/></mxCell>"#;
    let cells = shape("a", "https://example.com/shape", 20)
        + &shape("b", "javascript:alert(1)", 160)
        + &shape("c", "file:///C:/secret.txt", 300)
        + &shape("d", "data:text/html,unsafe", 440)
        + &shape("e", "mailto:user@example.org", 580)
        + &shape("f", "http://example.org", 720)
        + words;
    let xml = format!(
        r#"<mxfile><diagram id="p" name="Plan"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel></diagram></mxfile>"#
    );
    let mut drawing = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    let links = drawing.pages()[0].links();
    assert_eq!(links.len(), 6);
    let first = drawing.pages()[0].nodes[0].bounds;
    assert_eq!(links[0], (first, "https://example.com/shape".to_string()));
    let pdf = |drawing: &DiagramSession| {
        let paper = Paper::new(drawing, 0, "Links").unwrap();
        let job = build(&paper, &paper.config(false).setup);
        String::from_utf8_lossy(&job.pdf).into_owned()
    };
    let text = pdf(&drawing);
    for link in [
        "https://example.com/shape",
        "https://example.com/words",
        "mailto:user@example.org",
        "http://example.org",
    ] {
        assert_eq!(text.matches(link).count(), 1, "{link}");
    }
    assert!(
        !text.contains("javascript") && !text.contains("secret") && !text.contains("data:text")
    );
    // A shape that is gone has no link.
    let id = drawing.pages()[0].nodes[0].id;
    drawing.delete_nodes(0, &[id]).unwrap();
    assert!(!pdf(&drawing).contains("https://example.com/shape"));
}

#[test]
fn page_links_follow_the_selected_poster_sheets() -> anyhow::Result<()> {
    print::use_fonts()?;
    let page = |id: &str, target: &str| {
        format!(
            r#"<diagram id="{id}" name="{id}"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
        <mxCell id="2" value="التالي" link="data:page/id,{target}" vertex="1" parent="1"><mxGeometry x="-100" y="40" width="1600" height="80" as="geometry"/></mxCell>
        <mxCell id="3" link="https://example.org" vertex="1" parent="1"><mxGeometry x="-100" y="150" width="1600" height="80" as="geometry"/></mxCell>
        </root></mxGraphModel></diagram>"#
        )
    };
    let xml = format!("<mxfile>{}{}</mxfile>", page("a", "b"), page("b", "a"));
    let drawing = DiagramSession::from_drawio(xml.as_bytes())?;
    let paper = Paper::new(&drawing, 0, "Poster")?;
    let mut setup = Setup {
        paper: Sized::A4,
        ..Setup::default()
    };
    setup.options.insert("what", 1);
    setup.options.insert("sheets", 1);
    for (selection, targets) in [("", vec![3, 3, 1, 1]), ("2-3", vec![2, 1]), ("1", vec![0])] {
        setup.pages = selection.into();
        let job = build(&paper, &setup);
        let pdf = lopdf::Document::load_mem(&job.pdf)?;
        let pages = pdf.get_pages();
        assert_eq!(pages.len(), targets.len());
        for (i, target) in targets.into_iter().enumerate() {
            let annotations = pdf.get_page_annotations(pages[&(i as u32 + 1)])?;
            assert_eq!(annotations.len(), if target == 0 { 1 } else { 2 });
            assert_eq!(
                annotations.iter().filter(|a| a.has(b"Dest")).count(),
                usize::from(target != 0)
            );
            let mut spans = Vec::new();
            for link in annotations {
                assert_eq!(link.get(b"Subtype")?.as_name()?, b"Link");
                let rect = link.get(b"Rect")?.as_array()?;
                let (l, b, r, t) = (
                    rect[0].as_float()?,
                    rect[1].as_float()?,
                    rect[2].as_float()?,
                    rect[3].as_float()?,
                );
                assert!(l >= 0. && l < r && r <= job.sheets[i].0 + 0.01);
                assert!(b >= 0. && b < t && t <= job.sheets[i].1 + 0.01);
                if let Ok(dest) = link.get(b"Dest") {
                    assert_eq!(dest.as_array()?[0].as_reference()?, pages[&target]);
                } else {
                    assert_eq!(link.get(b"A")?.as_dict()?.get(b"S")?.as_name()?, b"URI");
                }
                spans.push((l, r));
            }
            if target != 0 {
                assert!((spans[0].0 - spans[1].0).abs() < 0.01);
                assert!((spans[0].1 - spans[1].1).abs() < 0.01);
            }
        }
    }
    Ok(())
}

static JOBS: Mutex<Vec<(usize, JobOptions)>> = Mutex::new(vec![]);
struct Notes;
impl Printers for Notes {
    fn list(&self) -> Result<Vec<Printer>> {
        Ok(vec![Printer {
            name: "Office".into(),
            title: "Office".into(),
            default: true,
            duplex: true,
            color: true,
        }])
    }
    fn print(&self, job: &Printout, options: &JobOptions, _: &Cancel) -> Result<()> {
        let job = (job.sheets.len(), options.clone());
        JOBS.lock().unwrap().push(job);
        Ok(())
    }
}

fn saved_to() -> PathBuf {
    std::env::temp_dir().join(format!("rosoom-print-{}.pdf", std::process::id()))
}

fn ctrl_p(ui: &EditorWindow) {
    let send = |event| ui.window().dispatch_event(event);
    send(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    send(WindowEvent::KeyPressed { text: "p".into() });
    send(WindowEvent::KeyReleased { text: "p".into() });
    send(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
}

fn wait(ui: &EditorWindow, ready: impl Fn(&PrintState<'_>) -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    let state = ui.global::<PrintState>();
    loop {
        // The panel comes with the next turn of the event loop.
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(5));
        state.invoke_refresh();
        if ready(&state) {
            return;
        }
        assert!(Instant::now() < end, "never ready");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Chooses the language as people do. All windows follow the choice.
fn speak(ui: &EditorWindow, arabic: bool) {
    if ui.get_rtl() != arabic {
        ui.invoke_toggle_language();
    }
    assert_eq!(ui.get_rtl(), arabic);
}

/// Every word of the print window is in the chosen language, on the side where
/// that starts, also when the language or the theme changes while it is open.
#[test]
fn the_window_speaks_the_chosen_language() {
    i_slint_backend_testing::init_no_event_loop();
    let ui = editor(Some(&sample("orders-en.drawio"))).unwrap();
    ui.window().set_size(PhysicalSize::new(1360, 840));
    ui.show().unwrap();
    let weak = ui.as_weak();
    ui.on_print(move || {
        let desktop = Desktop {
            printers: || Arc::new(Notes),
        };
        let paper = Paper::new(&session("orders-en.drawio"), 0, "Orders").unwrap();
        print::open(&weak.unwrap(), paper, "Orders.pdf".into(), desktop);
    });
    let state = ui.global::<PrintState>();
    let ready = |s: &PrintState<'_>| !s.get_busy() && s.get_can_print();
    let is_arabic = |text: &str| text.contains(|c| matches!(c, '\u{620}'..='\u{64a}'));
    let check = |arabic: bool| {
        // The window reads its rows again by itself.
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(50));
        for id in ["labels", "marks", "overlap"] {
            assert_eq!(state.get_rows().iter().filter(|r| r.id == id).count(), 1);
        }
        let mut words = vec![state.get_position()];
        for row in state.get_rows().iter() {
            words.extend([row.heading, row.label, row.hint]);
            // Printers and papers have the same names in both.
            if !matches!(row.id.as_str(), "printer" | "paper") {
                words.extend(row.options.iter());
            }
        }
        for word in words.iter().filter(|w| w.contains(char::is_alphabetic)) {
            assert_eq!(is_arabic(word), arabic, "{word}");
        }
        let (print, save, other) = if arabic {
            ("طباعة", "حفظ بصيغة PDF", "Save as PDF")
        } else {
            ("Print", "Save as PDF", "حفظ بصيغة PDF")
        };
        let find = |label: &str| ElementHandle::find_by_accessible_label(&ui, label).last();
        assert!(find(other).is_none(), "{other}");
        for label in [print, save] {
            let button = find(label).unwrap_or_else(|| panic!("no {label}"));
            let x = button.absolute_position().x;
            assert_eq!(x > 680., arabic, "{label} is at {x}");
        }
    };
    for arabic in [false, true] {
        speak(&ui, arabic);
        ui.invoke_focus_editor();
        ctrl_p(&ui);
        wait(&ui, ready);
        check(arabic);
        ui.invoke_toggle_theme();
        check(arabic);
        state.invoke_choose("sheets".into(), 1);
        wait(&ui, ready);
        for other in [!arabic, arabic] {
            speak(&ui, other);
            check(other);
            let rows = state.get_rows();
            let sheets = rows.iter().find(|row| row.id == "sheets").unwrap();
            assert_eq!(sheets.index, 1, "the choice is lost");
        }
        state.invoke_close();
        assert!(!state.get_open());
    }
}

#[test]
fn ctrl_p_prints_and_saves() {
    i_slint_backend_testing::init_no_event_loop();
    files::stand_in_save(|save| {
        assert_eq!(save.name, "Orders.pdf");
        assert_eq!(save.title, "Save as PDF");
        Answer::Files(vec![saved_to()])
    });
    let ui = editor(Some(&sample("orders-en.drawio"))).unwrap();
    ui.window().set_size(PhysicalSize::new(1360, 840));
    ui.show().unwrap();
    speak(&ui, false);
    ui.invoke_focus_editor();
    let state = ui.global::<PrintState>();
    // As the app does it, up to the buttons.
    ctrl_p(&ui);
    assert!(state.get_open());
    wait(&ui, |s| {
        s.get_can_save() && s.get_preview().size().width > 0
    });
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Escape.into(),
    });
    assert!(!state.get_open());
    // The command field finds the same window.
    ui.invoke_open_palette();
    for key in ["print or".into(), Key::Return.into()] {
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: key });
    }
    assert!(state.get_open(), "the command does nothing");
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Escape.into(),
    });
    assert!(!state.get_open());

    // From here with printers that only take notes.
    let weak = ui.as_weak();
    ui.on_print(move || {
        let desktop = Desktop {
            printers: || Arc::new(Notes),
        };
        let drawing = session("orders-en.drawio");
        let paper = Paper::new(&drawing, 0, "Orders").unwrap();
        print::open(&weak.unwrap(), paper, "Orders.pdf".into(), desktop);
    });
    ctrl_p(&ui);
    wait(&ui, |s| {
        !s.get_busy() && s.get_can_print() && s.get_preview().size().width > 0
    });
    // Typing goes to the window and not into the drawing, and a file that is
    // dropped there does not change the drawing below.
    // The drawing rests, also when something hands it the keyboard.
    for _ in 0..2 {
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: "x".into() });
        assert!(!ui.get_dirty());
        ui.invoke_focus_editor();
        assert!(!ui.invoke_focus_update_banner());
    }
    assert!(!ui.invoke_takes_files());
    ui.invoke_open_dropped("other.drawio".into());
    assert!(ui.get_dropped_file().is_empty());
    state.invoke_write("copies".into(), "2".into());
    state.invoke_print();
    wait(&ui, |s| !s.get_open());
    assert_eq!(ui.get_told(), "Sent to the printer.");
    let jobs = JOBS.lock().unwrap();
    assert_eq!((jobs.len(), jobs[0].0, jobs[0].1.copies), (1, 1, 2));
    assert_eq!(jobs[0].1.title, "Orders");
    drop(jobs);

    ctrl_p(&ui);
    wait(&ui, |s| s.get_can_save());
    state.invoke_save();
    wait(&ui, |s| !s.get_open());
    let pdf = std::fs::read(saved_to()).unwrap();
    std::fs::remove_file(saved_to()).unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
    assert!(ui.get_told().starts_with("Saved as "));

    // What the window asks comes first: a link, a cloud library, a style.
    ui.set_link_prompt("https://example.com/".into());
    ctrl_p(&ui);
    assert!(!state.get_open(), "over the question about a link");
    ui.set_link_prompt("".into());
    ui.set_provider(0);
    ctrl_p(&ui);
    assert!(!state.get_open(), "over the question about a library");
    ui.set_provider(-1);
    ui.set_style_open(true);
    ctrl_p(&ui);
    assert!(!state.get_open(), "over the style of a shape");
    ui.set_style_open(false);
    // The app does this when one of them closes.
    ui.invoke_focus_editor();

    // Closing with unsaved changes asks where the question can be seen.
    ui.set_dirty(true);
    ctrl_p(&ui);
    assert!(state.get_open());
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    assert!(!state.get_open() && ui.get_confirm_close());
    // And nothing prints over the question.
    ctrl_p(&ui);
    assert!(!state.get_open() && ui.get_confirm_close());
}

/// The print window at twice the size, in both languages and appearances.
/// Alone in its process, for the renderer.
#[test]
#[ignore = "writes PNG files; set ROSOOM_PRINT_OUT"]
fn print_window_captures() {
    use i_slint_backend_testing::{TestingBackend, TestingBackendOptions};
    let folder = PathBuf::from(std::env::var_os("ROSOOM_PRINT_OUT").unwrap());
    std::fs::create_dir_all(&folder).unwrap();
    slint::platform::set_platform(Box::new(TestingBackend::new(TestingBackendOptions {
        mock_time: true,
        threading: false,
        renderer_name: Some("software".into()),
    })))
    .unwrap();
    let desktop = || Desktop {
        printers: || Arc::new(Notes),
    };
    for arabic in [false, true] {
        let name = if arabic { "orders-ar" } else { "orders-en" };
        let ui = editor(Some(&sample(&format!("{name}.drawio")))).unwrap();
        speak(&ui, arabic);
        let weak = ui.as_weak();
        ui.on_print(move || {
            let drawing = session(&format!("{name}.drawio"));
            let paper = Paper::new(&drawing, 0, name).unwrap();
            print::open(&weak.unwrap(), paper, "Orders.pdf".into(), desktop());
        });
        ui.show().unwrap();
        let window = ui.window();
        let size = slint::PhysicalSize::new(2720, 1680);
        window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 2. });
        window.set_size(size);
        window.dispatch_event(WindowEvent::Resized {
            size: size.to_logical(2.),
        });
        ui.invoke_focus_editor();
        ctrl_p(&ui);
        for (look, dark) in [("dark", true), ("light", false)] {
            if ui.get_dark() != dark {
                ui.invoke_toggle_theme();
            }
            wait(&ui, |s| {
                !s.get_busy() && s.get_can_print() && s.get_preview().size().width > 0
            });
            let shot = ui.window().take_snapshot().unwrap();
            assert_eq!((shot.width(), shot.height()), (2720, 1680));
            let name = format!("window-{}-{look}@2x.png", if arabic { "ar" } else { "en" });
            let file = folder.join(name);
            let whole = rosoom_render::sk::IntSize::from_wh(shot.width(), shot.height()).unwrap();
            rosoom_render::sk::Pixmap::from_vec(shot.as_bytes().to_vec(), whole)
                .unwrap()
                .save_png(file)
                .unwrap();
        }
        ui.hide().unwrap();
    }
}

/// One switch puts the diagram into the PDF. Without it the PDF is only pages.
#[test]
fn a_pdf_can_hold_the_diagram() -> anyhow::Result<()> {
    let mut drawing = session("orders-en.drawio");
    drawing.add_page("ملاحظات", 400., 300.)?;
    let paper = Paper::new(&drawing, 0, "Orders")?;
    let offered = |paper: &Paper| {
        let extras = paper.config(false).extras;
        extras.iter().any(|extra| extra.id == "diagram")
    };
    assert!(!offered(&paper));
    let paper = paper.with_diagram(&drawing);
    assert!(offered(&paper));

    let mut setup = paper.config(false).setup;
    let plain = build(&paper, &setup);
    let word = b"vnd.jgraph.mxfile";
    let place = |pdf: &[u8]| pdf.windows(word.len()).position(|part| part == word);
    assert_eq!(place(&plain.pdf), None);
    assert!(DiagramSession::from_drawio(&plain.pdf).is_err());

    setup.options.insert("diagram", 1);
    let job = build(&paper, &setup);
    let read = DiagramSession::from_drawio(&job.pdf)?;
    let xml = |s: &DiagramSession| rosoom_core::write::write_drawio(s).unwrap();
    assert_eq!(xml(&read), xml(&drawing));
    // The pages look the same, and the window tells what is in the file.
    assert_eq!(job.sheets, plain.sheets);
    let look = |job: &Printout| {
        let pdf = Preview::open(Arc::new(job.pdf.clone())).unwrap();
        pdf.page(0, 1., &Cancel::default()).unwrap().rgba
    };
    assert!(look(&job) == look(&plain), "the page changed");
    assert_eq!(job.notes.len(), plain.notes.len() + 1);
    assert!(!job.partial);

    // draw.io looks for these words, and unpacks what comes two bytes after
    // the line of the stream. It takes no other version of PDF.
    assert!(job.pdf.starts_with(b"%PDF-1.7"));
    let at = place(&job.pdf).expect("no diagram");
    assert!(job.pdf[..at].ends_with(b"application#2F"));
    let before = &job.pdf[at.saturating_sub(100)..at];
    assert!(before.windows(12).any(|part| part == b"EmbeddedFile"));
    let rest = &job.pdf[at..at + 1024];
    let start = rest.windows(7).position(|part| part == b"stream\n");
    let start = start.expect("no stream") + 7;
    assert_eq!(rest[start] & 15, 8, "not packed");
    let head = u16::from_be_bytes([rest[start], rest[start + 1]]);
    assert!(head.is_multiple_of(31), "not packed");

    // Other readers find it in the list of attached files.
    let pdf = lopdf::Document::load_mem(&job.pdf)?;
    let names = pdf.get_dictionary(pdf.catalog()?.get(b"Names")?.as_reference()?)?;
    let files = names.get(b"EmbeddedFiles")?.as_dict()?;
    assert_eq!(files.get(b"Names")?.as_array()?.len(), 2);
    keep("editable", &job, &[&["Orders cluster", "Load balancer"]]);
    Ok(())
}

/// Without a window, all pages are in the file.
#[test]
fn the_command_line_makes_an_editable_pdf() -> anyhow::Result<()> {
    let mut drawing = session("web-ar.drawio");
    drawing.add_page("Empty", 400., 300.)?;
    let pdf = print::editable_pdf(&drawing, "Web")?;
    assert_eq!(lopdf::Document::load_mem(&pdf)?.page_iter().count(), 2);
    let read = DiagramSession::from_drawio(&pdf)?;
    assert_eq!(read.pages().len(), 2);
    assert_eq!(read.pages()[0].nodes.len(), drawing.pages()[0].nodes.len());
    Ok(())
}

/// A PDF that is written without a window has every page, or is not written.
#[test]
fn an_editable_pdf_leaves_out_no_page() {
    let session = session("orders-en.drawio");
    let page = |name: &str, width: f32, groups: usize| {
        let mut page = rosoom_core::Page::new(name, width, 1169.);
        let words = rosoom_core::Item::Text(rosoom_core::TextBox {
            bounds: rosoom_core::Box2::new(100., 100., 400., 80.),
            text: name.into(),
            size: 24.,
            ..Default::default()
        });
        page.items = vec![(0..groups).fold(words, |item, _| rosoom_core::Item::Group {
            opacity: 1.,
            transform: rosoom_core::Transform::identity(),
            clip: None,
            items: vec![item],
        })];
        Arc::new(page)
    };
    let written = |pages: &[Arc<rosoom_core::Page>]| {
        let paper = Paper::viewed(pages, 0, "Plan").unwrap();
        paper.with_diagram(&session).editable_pdf()
    };
    let good = page("Good", 827., 1);
    let pdf = written(&[good.clone(), good.clone()]).unwrap();
    let pages = lopdf::Document::load_mem(&pdf).unwrap().page_iter().count();
    assert_eq!(pages, 2);
    assert!(DiagramSession::from_drawio(&pdf).is_ok());
    // One that has no size, and one that fails while it is drawn.
    for bad in [page("Bad", f32::NAN, 1), page("Deep", 827., 80)] {
        assert!(written(&[good.clone(), bad.clone()]).is_err());
        assert!(written(&[bad, good.clone()]).is_err());
    }
}
