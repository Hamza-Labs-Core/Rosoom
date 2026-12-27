// SPDX-License-Identifier: MPL-2.0
// Review reproductions. Each test asserts the CORRECT behaviour, so a failure is a defect.
use rosoom_core::*;
use rosoom_render::*;
use std::time::Instant;

#[cfg(feature = "bundled-fonts")]
#[test]
fn r20_narrow_label_kills_whole_page() {
    let v = "word ".repeat(600);
    let x = format!(
        r#"<mxGraphModel><root><mxCell id="a" vertex="1"><mxGeometry x="10" y="10" width="200" height="100"/></mxCell><mxCell id="b" vertex="1" value="{v}"><mxGeometry x="300" y="10" width="2" height="20"/></mxCell></root></mxGraphModel>"#
    );
    let d = parse(x.as_bytes()).unwrap();
    render(&d.pages[0], 400, 400, &LocalText)
        .expect("one overflowing label should not blank the page");
}
#[test]
fn r21_long_dashed_edge_kills_whole_page() {
    let x = r#"<mxGraphModel pageWidth="90000" pageHeight="90000"><root><mxCell id="e" edge="1" style="dashed=1"><mxGeometry relative="1" as="geometry"><mxPoint x="0" y="0" as="sourcePoint"/><mxPoint x="80000" y="80000" as="targetPoint"/></mxGeometry></mxCell></root></mxGraphModel>"#;
    let d = parse(x.as_bytes()).unwrap();
    render(&d.pages[0], 800, 800, &LocalText).expect("long dashed edge");
}
#[test]
fn r22_extreme_zoom_is_bounded() {
    let x = r#"<mxGraphModel><root><mxCell id="a" vertex="1" style="ellipse;" value="رسوم كثيرة"><mxGeometry x="0" y="0" width="99000" height="99000"/></mxCell></root></mxGraphModel>"#;
    let d = parse(x.as_bytes()).unwrap();
    // Zoomed this far, the page is far larger than the view, and drawing all
    // of it would take minutes. Two things keep that from happening, and
    // each has its own measure here. Neither depends on how busy the
    // machine is, as the time on the clock did (2.2 s was seen on a loaded
    // runner, against a limit of 2 s).
    //
    // 1. The budget. The renderer counts the work of a view (`WORK`, 8.0e8)
    //    and draws it in bands of at most `BAND` (6.0e6), asking the host
    //    whether to go on once per band: some 134 bands at most, and a few
    //    more questions per item. Should a band no longer be taken from the
    //    budget, the renderer would go on drawing bands, and ask far more
    //    often than this.
    // 2. The work the budget does not see. Should the renderer do work
    //    between two questions without counting it (laying out a label at
    //    this size, walking a path it should have refused), the count above
    //    stays small and only the time shows it. That time is the time of
    //    the processor on this thread: a busy runner makes the clock run,
    //    not this.
    const BANDS: u32 = (8.0e8 / 6.0e6) as u32 + 1;
    let before = cpu_time();
    for view in [
        Transform::from_scale(5000., 5000.).pre_translate(-49500., -10.),
        Transform::from_scale(1e-6, 1e-6),
    ] {
        let asked = std::cell::Cell::new(0u32);
        let _ = viewport_cancellable(&d.pages[0], 2000, 2000, view, &LocalText, &|| {
            asked.set(asked.get() + 1);
            false
        });
        assert!(
            asked.get() <= BANDS + BANDS / 2,
            "{view:?}: asked {} times, for a budget of {BANDS} bands",
            asked.get()
        );
    }
    if let (Some(before), Some(after)) = (before, cpu_time()) {
        let spent = after.saturating_sub(before);
        assert!(spent.as_secs_f32() < 5., "{spent:?} of processor time");
    }
}
/// The processor time this thread has used, where the system tells. Unlike
/// the clock, it does not run while a busy machine has the thread wait.
#[cfg(all(unix, target_pointer_width = "64"))]
fn cpu_time() -> Option<std::time::Duration> {
    /// `struct timespec`, where `time_t` and `long` are 64 bits.
    #[repr(C)]
    struct Timespec {
        seconds: i64,
        nanoseconds: i64,
    }
    unsafe extern "C" {
        fn clock_gettime(clock: i32, time: *mut Timespec) -> i32;
    }
    // CLOCK_THREAD_CPUTIME_ID.
    let clock = if cfg!(target_vendor = "apple") { 16 } else { 3 };
    let mut time = Timespec {
        seconds: 0,
        nanoseconds: 0,
    };
    // SAFETY: the call writes one `timespec` to the pointer, which is valid.
    let told = unsafe { clock_gettime(clock, &mut time) } == 0;
    told.then(|| std::time::Duration::new(time.seconds as u64, time.nanoseconds as u32))
}
#[cfg(windows)]
fn cpu_time() -> Option<std::time::Duration> {
    use std::ffi::c_void;
    /// `FILETIME`: a count of 100 ns in two halves.
    #[repr(C)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> *mut c_void;
        fn GetThreadTimes(
            thread: *mut c_void,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
    }
    let zero = || FileTime { low: 0, high: 0 };
    let (mut creation, mut exit, mut kernel, mut user) = (zero(), zero(), zero(), zero());
    // SAFETY: the handle is that of this thread, and each pointer is to a
    // `FILETIME` the call writes.
    let told = unsafe {
        GetThreadTimes(
            GetCurrentThread(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    } != 0;
    let ticks = |time: &FileTime| (u64::from(time.high) << 32) | u64::from(time.low);
    told.then(|| std::time::Duration::from_nanos((ticks(&kernel) + ticks(&user)) * 100))
}
#[cfg(not(any(windows, all(unix, target_pointer_width = "64"))))]
fn cpu_time() -> Option<std::time::Duration> {
    None
}
#[test]
fn r23_drawingml_huge_stroke_width_fails_render() {
    let x = r#"<sp><spPr><prstGeom prst="rect"/><ln w="9525000"/></spPr></sp>"#;
    let d = parse(x.as_bytes()).unwrap();
    render(&d.pages[0], 320, 180, &LocalText)
        .expect("clamp hostile line widths instead of failing the page");
}
#[cfg(feature = "bundled-fonts")]
#[test]
fn r24_many_labels_time() {
    let mut cells = String::new();
    for i in 0..1200 {
        let v = "بب ".repeat(270);
        cells += &format!(
            r#"<mxCell id="c{i}" vertex="1" style="text;" value="{v}"><mxGeometry x="{}" y="{}" width="2000" height="20"/></mxCell>"#,
            (i % 40) * 2000,
            (i / 40) * 2000
        );
    }
    let x = format!(
        "<mxGraphModel pageWidth='90000' pageHeight='90000'><root>{cells}</root></mxGraphModel>"
    );
    eprintln!("input bytes {}", x.len());
    let t = Instant::now();
    let r = parse(x.as_bytes());
    eprintln!("parse {:?} {}", t.elapsed(), r.is_ok());
    if let Ok(d) = r {
        let t = Instant::now();
        let r = render(&d.pages[0], 2800, 2800, &LocalText);
        eprintln!("render {:?} {:?}", t.elapsed(), r.err());
        assert!(t.elapsed().as_secs_f32() < 3.);
    }
}
#[test]
fn r25_arrowhead_on_degenerate_segment() {
    let mut p = Page::new("a", 100., 100.);
    p.items.push(Item::Connector {
        points: vec![(10., 50.), (90., 50.), (90., 50.)],
        stroke: Stroke {
            end_arrow: true,
            width: 2.,
            ..Default::default()
        },
    });
    let pix = render(&p, 100, 100, &LocalText).unwrap();
    // Arrow should point right (tip at 90,50, wings to the left). A zero-length last
    // segment gives angle 0 by accident here; reverse it to show the failure.
    let mut q = Page::new("b", 100., 100.);
    q.items.push(Item::Connector {
        points: vec![(90., 50.), (10., 50.), (10., 50.)],
        stroke: Stroke {
            end_arrow: true,
            width: 2.,
            ..Default::default()
        },
    });
    let pix2 = render(&q, 100, 100, &LocalText).unwrap();
    // Wings of a left-pointing arrow at x=10 lie at x>10, e.g. pixel (18,50+4).
    let _ = pix;
    assert!(
        pix2.pixel(5, 51).unwrap().red() > 250,
        "arrow drawn pointing the wrong way (wings beyond the tip)"
    );
}
#[test]
fn r28_forty_large_shapes_exhaust_coverage() {
    let mut cells = String::new();
    for i in 0..50 {
        cells += &format!(
            r#"<mxCell id="c{i}" vertex="1" style="fillColor=none;"><mxGeometry x="{i}" y="{i}" width="760" height="1000"/></mxCell>"#
        );
    }
    let x = format!("<mxGraphModel><root>{cells}</root></mxGraphModel>");
    let d = parse(x.as_bytes()).unwrap();
    let p = &d.pages[0];
    // Same size rosoom-slint::frame uses.
    let s = 2800. / p.width.max(p.height);
    render(p, (s * p.width) as u32, (s * p.height) as u32, &LocalText).expect("50 nested frames");
}
#[test]
fn r30_worst_case_frame_time() {
    let mut cells = String::new();
    for i in 0..2400 {
        let (w, h) = if i < 45 { (1090, 1090) } else { (8, 8) };
        cells += &format!(
            r#"<mxCell id="c{i}" vertex="1" style="shape=cloud;fillColor=#ff0000;gradientColor=#0000ff;"><mxGeometry x="{}" y="{}" width="{w}" height="{h}"/></mxCell>"#,
            (i % 60) * 18,
            (i / 60) * 16
        );
    }
    for i in 0..900 {
        cells += &format!(
            r#"<mxCell id="e{i}" edge="1" source="c{}" target="c{}" style="dashed=1;startArrow=classic"/>"#,
            i + 100,
            2399 - i
        );
    }
    let x = format!(
        "<mxGraphModel pageWidth='1100' pageHeight='1100'><root>{cells}</root></mxGraphModel>"
    );
    let t = Instant::now();
    let d = parse(x.as_bytes()).unwrap();
    eprintln!("bytes {} parse {:?}", x.len(), t.elapsed());
    let t = Instant::now();
    let r = render(&d.pages[0], 2800, 2800, &LocalText);
    eprintln!("frame render {:?} {:?}", t.elapsed(), r.err());
}

#[test]
fn double_and_wide_connectors_use_distinct_cached_geometry() {
    let draw = |style: &str| {
        let xml = format!(
            r#"<mxGraphModel pageWidth="240" pageHeight="120"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="e" edge="1" parent="1" style="strokeWidth=2;endArrow=block;{style}"><mxGeometry relative="1" as="geometry"><mxPoint x="20" y="60" as="sourcePoint"/><mxPoint x="220" y="60" as="targetPoint"/></mxGeometry></mxCell></root></mxGraphModel>"#
        );
        let doc = parse(xml.as_bytes()).unwrap();
        render(&doc.pages[0], 240, 120, &LocalText)
            .unwrap()
            .data()
            .to_vec()
    };
    let mut images = std::collections::HashSet::new();
    for style in [
        "",
        "shape=link;width=6;",
        "shape=link;width=18;",
        "shape=flexArrow;width=6;",
        "shape=flexArrow;width=18;",
    ] {
        assert!(
            images.insert(draw(style)),
            "identical rendering for {style}"
        );
    }
    let line = Stroke {
        line_shape: LineShape::Link,
        line_width: Some(12.),
        width: 1.,
        ..Default::default()
    };
    let built =
        rosoom_core::arrow::build_connector(&[(0., 0.), (100., 0.), (100., 50.)], &line).unwrap();
    let rails = built.shaft_paths[0].points();
    assert_eq!(rails.len(), 6);
    assert_eq!((rails[0].y, rails[5].y), (6., -6.));
    assert_eq!((rails[2].x, rails[3].x), (94., 106.));
}
