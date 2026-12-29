// SPDX-License-Identifier: MPL-2.0
//! The drawing as it will be after letting go, shown while something is
//! dragged. The edit is made on a copy by the code that makes it on release,
//! and drawn by the code that draws the page at rest. Only what changes is
//! drawn again.
use super::*;
use rosoom_render::{LocalText, Parts, changed_places};
use std::time::{Duration, Instant};

/// The page is drawn again in squares of this many pixels.
const CELL: i32 = 256;
/// A frame that takes longer is a slow one.
const SLOW: Duration = Duration::from_millis(100);

/// How long the window is left alone after a frame that took so long. The
/// marks go on with the pointer meanwhile, and the frame after the pause is of
/// where the pointer is by then.
fn pause(took: Duration) -> Duration {
    if took > SLOW { took * 3 } else { took }
}

/// A picture of the page at rest: its left, top, width and height.
type Place = (i32, i32, u32, u32);

/// The stage while something is dragged.
struct Stage {
    /// The squares of the page at rest. They share its pictures.
    rest: Vec<LiveTile>,
    /// Those pictures, and which of the squares are in each.
    pictures: Vec<(Place, std::ops::Range<usize>)>,
    shown: Rc<VecModel<LiveTile>>,
    /// The squares that now differ from the page at rest.
    changed: Vec<usize>,
}

#[derive(Default)]
pub(super) struct Live {
    stage: Option<Stage>,
    /// A frame has been asked for.
    soon: bool,
    /// Leave the window some time before the next frame.
    next: Option<Instant>,
    /// The last frame was a slow one.
    slow: bool,
    /// The letters of the picture at the pointer will be looked at again.
    pub(super) looks_soon: bool,
}

impl Live {
    pub(super) fn is_on(&self) -> bool {
        self.stage.is_some()
    }

    /// Does the drawing itself show where everything is? Not in the pause after
    /// a slow frame: then marks go on with the pointer, over the last frame.
    pub(super) fn keeps_up(&self) -> bool {
        self.is_on() && !self.is_resting()
    }

    /// Is this the pause after a slow frame? It can go on into the next drag.
    pub(super) fn is_resting(&self) -> bool {
        self.slow && self.next.is_some_and(|at| Instant::now() < at)
    }

    /// As after a slow frame, for a long time.
    #[cfg(test)]
    pub(super) fn rest(&mut self) {
        self.slow = true;
        self.next = Some(Instant::now() + Duration::from_secs(600));
    }
}

impl Stage {
    fn new(tiles: &ModelRc<RasterTile>) -> Self {
        let mut rest = Vec::new();
        let mut pictures = Vec::new();
        for tile in tiles.iter() {
            let first = rest.len();
            let size = tile.art.size();
            let (w, h) = (size.width as i32, size.height as i32);
            for y in (0..h).step_by(CELL as usize) {
                for x in (0..w).step_by(CELL as usize) {
                    rest.push(LiveTile {
                        left: tile.left + x,
                        top: tile.top + y,
                        w: CELL.min(w - x),
                        h: CELL.min(h - y),
                        clip_x: x,
                        clip_y: y,
                        art: tile.art.clone(),
                    });
                }
            }
            let place = (tile.left, tile.top, size.width, size.height);
            pictures.push((place, first..rest.len()));
        }
        Self {
            shown: Rc::new(VecModel::from(rest.clone())),
            rest,
            pictures,
            changed: Vec::new(),
        }
    }

    /// The squares that meet these places of the page.
    fn under(&self, places: &[Box2], scale: f32) -> Vec<usize> {
        // A pixel more, for lines that are moved to whole pixels.
        let places: Vec<_> = places
            .iter()
            .map(|b| {
                let low = |v: f32| (v * scale - 2.).floor() as i32;
                let high = |v: f32| (v * scale + 2.).ceil() as i32;
                [low(b.x), low(b.y), high(b.x + b.w), high(b.y + b.h)]
            })
            .collect();
        let meets = |t: &LiveTile| {
            places.iter().any(|[l, top, r, b]| {
                t.left < *r && t.left + t.w > *l && t.top < *b && t.top + t.h > *top
            })
        };
        let cells = self.rest.iter().enumerate();
        cells.filter(|(_, t)| meets(t)).map(|(i, _)| i).collect()
    }

    /// Show the page with these places changed.
    fn show(&mut self, page: &rosoom_core::Page, places: &[Box2], scale: f32) -> Result<()> {
        let changed = self.under(places, scale);
        let parts = Parts::of(page).beside_others(self.pictures.len() > 1);
        let mut drawn = Vec::with_capacity(changed.len());
        // A square has the canvas of the picture it is a part of, and so the
        // same pixels as the page at rest.
        for (place, squares) in &self.pictures {
            let inside: Vec<_> = changed
                .iter()
                .filter(|i| squares.contains(*i))
                .map(|i| &self.rest[*i])
                .collect();
            if inside.is_empty() {
                continue;
            }
            let places: Vec<Place> = inside
                .iter()
                .map(|t| (t.left, t.top, t.w as u32, t.h as u32))
                .collect();
            let pixels = parts.draw(*place, &places, scale, &LocalText)?;
            let stride = 4 * place.2 as usize;
            for t in inside {
                let mut art = SharedPixelBuffer::<slint::Rgba8Pixel>::new(t.w as u32, t.h as u32);
                let (from, row) = (4 * t.clip_x as usize, 4 * t.w as usize);
                let lines = pixels.data().chunks_exact(stride).skip(t.clip_y as usize);
                for (to, line) in art.make_mut_bytes().chunks_exact_mut(row).zip(lines) {
                    to.copy_from_slice(&line[from..from + row]);
                }
                drawn.push(LiveTile {
                    clip_x: 0,
                    clip_y: 0,
                    art: Image::from_rgba8_premultiplied(art),
                    ..t.clone()
                });
            }
        }
        for i in self.changed.iter().filter(|i| !changed.contains(i)) {
            self.shown.set_row_data(*i, self.rest[*i].clone());
        }
        for (i, tile) in changed.iter().zip(drawn) {
            self.shown.set_row_data(*i, tile);
        }
        self.changed = changed;
        Ok(())
    }
}

/// A page as the stage shows it.
pub(super) fn lowered(
    session: &DiagramSession,
    page: usize,
    key: &PaintKey,
    lower: impl FnOnce(&DiagramPage) -> Result<rosoom_core::Page>,
) -> Result<rosoom_core::Page> {
    let mut shown = session.shown_page_with(page, key.4);
    if let Some((step, rtl)) = key.5 {
        shown = std::borrow::Cow::Owned(shown.at_step(step, rtl));
    }
    if key.6 != 0 && shown.has_flow_animation() {
        shown = std::borrow::Cow::Owned(shown.with_flow_phase(key.6 as f32 * 60.0).into_owned());
    }
    let Some(look) = key.2 else {
        return lower(&shown);
    };
    let mut page = lower(&dark_page(&shown, look))?;
    dark::readable(&mut page, look);
    Ok(page)
}

impl Editor {
    /// Is something dragged that would change the drawing?
    fn drags(&self) -> bool {
        let c = &self.cursor;
        self.view.is_none()
            && (self.landing_place().is_some()
                || self.link_shows()
                || c.bend.is_some_and(|bend| bend.moved)
                || c.held.is_some_and(|held| held.moved)
                || self.drags_shapes())
    }

    fn drags_shapes(&self) -> bool {
        let moved = |d: Drag| self.at.is_some_and(|p| p != d.origin);
        self.cursor.drag.is_some_and(moved)
    }

    /// Ask for a new frame. Many pointer events may ask for the same one, and
    /// the last of them always gets it.
    pub(super) fn follow_soon(&mut self, ui: &EditorWindow) {
        // One that is on is drawn once more when nothing is dragged any more,
        // as for a shape that is back where it was.
        if self.live.soon || !(self.live.is_on() || self.drags()) {
            return;
        }
        self.live.soon = true;
        let now = Instant::now();
        let wait = self.live.next.map(|at| at.saturating_duration_since(now));
        let weak = ui.as_weak();
        slint::Timer::single_shot(wait.unwrap_or_default(), move || {
            if let Some(ui) = weak.upgrade() {
                ui.invoke_follow_ready();
            }
        });
    }

    /// Show the page at rest again. True when it was not shown. What is on may
    /// also be of the document that this one takes the place of.
    pub(super) fn end_live(&mut self, ui: &EditorWindow) -> bool {
        self.live.stage = None;
        let was_on = ui.get_live_tiles().row_count() > 0;
        if was_on {
            ui.set_live_tiles(Default::default());
        }
        was_on
    }

    /// Show the drawing as it will be when the pointer lets go here.
    pub(super) fn follow_now(&mut self, ui: &EditorWindow) {
        self.live.soon = false;
        if !self.drags() {
            if self.end_live(ui) && self.cursor.drag.is_some() {
                // No connector is elsewhere now.
                Self::show_routes(ui, &[]);
                self.shown = None;
            }
            return;
        }
        let begun = Instant::now();
        self.live.next = None;
        let shown = self.live_frame(ui);
        let carries = self.landing_place().is_some();
        let shapes = !carries && self.drags_shapes();
        match shown {
            // The new shape is in the drawing now.
            Ok(_) if carries => ui.set_drag_art(Default::default()),
            Ok(routes) if shapes => {
                // The shapes are in the drawing now.
                ui.set_drag_art(Default::default());
                Self::show_routes(ui, &routes);
                ui.set_route_line(Default::default());
                self.shown = None;
            }
            Ok(_) => {}
            Err(error) => {
                tracing::debug!(%error, "the drag is shown by marks only");
                self.end_live(ui);
                if carries {
                    self.show_carried(ui);
                }
                if let Some(d) = self.cursor.drag.filter(|_| shapes)
                    && let Some(p) = self.at
                {
                    // The place where the pointer rests is never left out.
                    self.next_follow = None;
                    let b = self.guided(ui, d, p);
                    self.show_stand_in(ui, &d, b);
                    self.follow(ui, &d, b);
                }
            }
        }
        if !shapes && !carries {
            self.show_marks(ui);
        }
        let took = begun.elapsed();
        self.live.slow = took > SLOW;
        self.live.next = Some(Instant::now() + pause(took));
    }

    /// Draw what changes, and return the connectors that do.
    fn live_frame(&mut self, ui: &EditorWindow) -> Result<Vec<rosoom_core::edit::Route>> {
        let rest = self.rendered.clone().context("nothing drawn yet")?;
        ensure!(
            !ui.get_zoom_preview()
                && rest.scale == ui.get_raster_scale()
                && rest.key == self.paint_key(ui, self.page),
            "the page itself is being drawn"
        );
        let after = self.tried(ui)?;
        let page = lowered(&after, self.page, &rest.key, DiagramPage::lower)?;
        let places = changed_places(&rest.page, &page).context("the page changes as a whole")?;
        let mut stage = match self.live.stage.take() {
            Some(stage) => stage,
            None => Stage::new(&ui.get_tiles()),
        };
        let shown = stage.show(&page, &places, rest.scale);
        if ui.get_live_tiles().row_count() == 0 {
            ui.set_live_tiles(ModelRc::from(stage.shown.clone()));
        }
        self.live.stage = Some(stage);
        shown?;
        Ok(if self.landing_place().is_none() && self.drags_shapes() {
            self.active().changed_routes(&after.pages()[self.page])
        } else {
            Vec::new()
        })
    }

    /// The document after letting go here. Nothing is changed by it.
    fn tried(&mut self, ui: &EditorWindow) -> Result<DiagramSession> {
        let copy = self.session.trial_copy(self.page);
        let session = std::mem::replace(&mut self.session, copy);
        let cursor = self.cursor.clone();
        // They are of a revision that the copy may come to as well.
        let lines = self.lines.take();
        let done = match self.landing_place() {
            Some(at) => self.land(ui, at),
            None => self.let_go(ui),
        };
        self.lines = lines;
        self.cursor = cursor;
        let after = std::mem::replace(&mut self.session, session);
        done.map(|()| after)
    }

    fn let_go(&mut self, ui: &EditorWindow) -> Result<()> {
        if self.settle_link(ui)? {
            return Ok(());
        }
        let p = self.at.context("the pointer is away")?;
        self.pointer(ui, Gesture::Up, p, self.shift)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_drawing_leaves_the_window_most_of_the_time() {
        let ms = Duration::from_millis;
        assert_eq!(pause(ms(12)), ms(12));
        for took in [150, 2000, 9000] {
            // At most a quarter of the time goes into drawing.
            assert!(pause(ms(took)) >= ms(took) * 3);
        }
    }

    #[test]
    fn marks_follow_the_pointer_in_the_pause_after_a_slow_frame() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = EditorWindow::new().unwrap();
        ui.set_guides(false);
        let xml = r#"<mxGraphModel pageWidth="800" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" vertex="1" parent="1"><mxGeometry x="60" y="60" width="120" height="60" as="geometry"/></mxCell><mxCell id="b" vertex="1" parent="1"><mxGeometry x="400" y="300" width="120" height="60" as="geometry"/></mxCell><mxCell id="e" edge="1" parent="1" source="a" target="b"><mxGeometry relative="1" as="geometry"/></mxCell></root></mxGraphModel>"#;
        let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let line = |ui: &EditorWindow| ui.get_route_line().commands.to_string();

        // A shape with a connector.
        let mut s = Editor::new(session.clone(), None, None, None);
        s.sync(&ui).unwrap();
        s.pointer(&ui, Gesture::Down, (430., 320.), false).unwrap();
        let drag = s.cursor.drag.expect("the shape is held");
        let to = |s: &mut Editor, p: Point| {
            s.at = Some(p);
            let b = s.guided(&ui, drag, p);
            s.follow(&ui, &drag, b);
        };
        to(&mut s, (470., 380.));
        s.follow_now(&ui);
        assert!(s.live.is_on() && line(&ui).is_empty());
        // The drawing keeps up, so there is no mark over it.
        s.live.slow = false;
        to(&mut s, (480., 390.));
        assert!(line(&ui).is_empty());
        let rest = |s: &mut Editor| {
            s.live.slow = true;
            s.next_follow = None;
            s.live.next = Some(Instant::now() + Duration::from_secs(600));
        };
        rest(&mut s);
        to(&mut s, (500., 400.));
        let first = line(&ui);
        assert!(!first.is_empty(), "the line follows");
        s.next_follow = None;
        to(&mut s, (540., 440.));
        assert_ne!(line(&ui), first);
        // The frame after the pause takes the marks away.
        s.follow_now(&ui);
        assert!(s.live.is_on() && line(&ui).is_empty());

        // An end of the connector.
        let mut s = Editor::new(session, None, None, None);
        s.sync(&ui).unwrap();
        let id = s.active().edges[0].id;
        let end = *s.active().route(id).unwrap().points.last().unwrap();
        s.cursor.edge = Some(id);
        s.at = Some(end);
        s.pointer(&ui, Gesture::Down, end, false).unwrap();
        s.at = Some((300., 480.));
        assert!(s.link_drag(&ui, (300., 480.)));
        s.follow_now(&ui);
        assert!(s.live.is_on() && line(&ui).is_empty());
        rest(&mut s);
        s.at = Some((250., 500.));
        assert!(s.link_drag(&ui, (250., 500.)));
        assert!(!line(&ui).is_empty(), "the line follows");
        s.follow_now(&ui);
        assert!(s.live.is_on() && line(&ui).is_empty());
    }

    /// A light container with a text in it, on a dark page.
    fn on_dark() -> (EditorWindow, Editor) {
        let ui = EditorWindow::new().unwrap();
        ui.global::<Tokens>().set_dark(true);
        assert!(ui.get_page_dark());
        ui.set_guides(false);
        ui.set_grid(false);
        let xml = r##"<mxGraphModel pageWidth="800" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="c" style="container=1;fillColor=#DAE8FC;" vertex="1" parent="1"><mxGeometry x="40" y="40" width="300" height="240" as="geometry"/></mxCell><mxCell id="t" value="Inside" style="text;html=1;" vertex="1" parent="c"><mxGeometry x="20" y="20" width="120" height="60" as="geometry"/></mxCell></root></mxGraphModel>"##;
        let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let mut s = Editor::new(session, None, None, None);
        s.sync(&ui).unwrap();
        // The page fitted to this small window has letters of 5 pixels, and
        // none of those is solid.
        ui.set_zoom(2.);
        s.sync(&ui).unwrap();
        (ui, s)
    }

    /// The lightest of the solid pixels in the picture at the pointer. None
    /// without a picture, which is not the same as one without letters.
    fn letters(ui: &EditorWindow) -> Option<u8> {
        let art = ui.get_drag_art();
        if art.size().width == 0 {
            return None;
        }
        let pixels = art.to_rgba8_premultiplied().unwrap();
        let solid = pixels.as_slice().iter().filter(|p| p.a > 200);
        let lightest = solid.map(|p| p.r.max(p.g).max(p.b)).max();
        Some(lightest.expect("the picture has letters that can be judged"))
    }

    /// The letters need not wait any more.
    fn look_now(s: &mut Editor) {
        s.cursor.stand_in.as_mut().unwrap().wait(false);
    }

    /// Drag what is held to here.
    fn drag_to(ui: &EditorWindow, s: &mut Editor, p: Point) {
        let drag = s.cursor.drag.expect("something is held");
        s.at = Some(p);
        let b = s.guided(ui, drag, p);
        s.follow(ui, &drag, b);
    }

    #[test]
    fn a_second_drag_in_the_pause_after_a_slow_frame_has_its_picture_too() {
        i_slint_backend_testing::init_no_event_loop();
        let (ui, mut s) = on_dark();
        s.live.rest();
        s.pointer(&ui, Gesture::Down, (90., 85.), false).unwrap();
        assert!(!s.live.is_on() && letters(&ui).is_none());
        drag_to(&ui, &mut s, (110., 100.));
        assert!(letters(&ui).is_some_and(|c| c < 100), "at the first move");
        // Another look of the page asks for other letters, without a wait.
        s.cursor.stand_in.as_mut().unwrap().wait(true);
        let dark = ui.get_drag_art();
        ui.global::<Tokens>().set_dark(false);
        drag_to(&ui, &mut s, (111., 100.));
        assert!(ui.get_drag_art() != dark);
        // It is not kept after letting go.
        s.pointer(&ui, Gesture::Up, (111., 100.), false).unwrap();
        s.sync(&ui).unwrap();
        assert!(s.cursor.stand_in.is_none());
    }

    #[test]
    fn a_turned_shape_is_no_ground_where_it_would_lie_unturned() {
        i_slint_backend_testing::init_no_event_loop();
        let (ui, _) = on_dark();
        // The bar stands upright at 380 to 420. Unturned it would lie from 100
        // to 700, over the light shape and under the way of the text.
        let xml = r##"<mxGraphModel pageWidth="800" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="s" style="fillColor=#DAE8FC;" vertex="1" parent="1"><mxGeometry x="450" y="240" width="250" height="120" as="geometry"/></mxCell><mxCell id="b" style="fillColor=#DAE8FC;rotation=90;" vertex="1" parent="1"><mxGeometry x="100" y="280" width="600" height="40" as="geometry"/></mxCell><mxCell id="t" value="Inside" style="text;html=1;" vertex="1" parent="1"><mxGeometry x="140" y="280" width="120" height="40" as="geometry"/></mxCell></root></mxGraphModel>"##;
        let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let mut s = Editor::new(session, None, None, None);
        s.sync(&ui).unwrap();
        s.live.rest();
        s.pointer(&ui, Gesture::Down, (200., 300.), false).unwrap();
        drag_to(&ui, &mut s, (210., 300.));
        let light = letters(&ui).expect("the picture follows");
        assert!(light > 180, "light letters on the dark page: {light}");
        look_now(&mut s);
        drag_to(&ui, &mut s, (575., 300.));
        let dark = letters(&ui).expect("the picture follows");
        assert!(dark < 100, "dark letters on the light shape: {dark}");
    }

    #[test]
    fn a_pointer_at_rest_gets_the_right_letters_when_the_wait_is_over() {
        i_slint_backend_testing::init_no_event_loop();
        let (ui, s) = on_dark();
        let state = Rc::new(RefCell::new(s));
        stand_in::wire(&ui, &state);
        {
            let mut s = state.borrow_mut();
            s.live.rest();
            s.pointer(&ui, Gesture::Down, (90., 85.), false).unwrap();
            drag_to(&ui, &mut s, (110., 100.));
            s.cursor.stand_in.as_mut().unwrap().wait(true);
            // Out on the dark page, and no move after this one.
            drag_to(&ui, &mut s, (560., 450.));
            assert!(s.live.looks_soon);
        }
        // Only the timers of the window go on, without real waiting.
        let pass = |secs| i_slint_backend_testing::mock_elapsed_time(Duration::from_secs(secs));
        pass(300);
        assert!(letters(&ui).is_some_and(|c| c < 100), "not yet");
        assert!(state.borrow().live.looks_soon);
        look_now(&mut state.borrow_mut());
        pass(301);
        assert!(letters(&ui).is_some_and(|c| c > 180), "without a move");
        let s = state.borrow();
        assert!(!s.live.looks_soon);
        assert_eq!(s.cursor.stand_in.as_ref().unwrap().count(), (2, 2));
    }

    /// Text without a colour that is dragged out of a dark shape on a light
    /// page, and out of a light one on a page of the file that is dark.
    #[test]
    fn letters_keep_their_colour_when_a_drag_begins() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = EditorWindow::new().unwrap();
        ui.set_guides(false);
        ui.set_grid(false);
        for (background, fill, light_inside, word) in [
            ("", "#102030", true, "Inside"),
            (r##" background="#FFFFFF""##, "#102030", true, "داخل"),
            (r##" background="#1C1F24""##, "#DAE8FC", false, "Inside"),
            (r##" background="#1C1F24""##, "#DAE8FC", false, "داخل"),
        ] {
            let xml = format!(
                r#"<mxGraphModel{background} pageWidth="800" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="c" style="container=1;fillColor={fill};" vertex="1" parent="1"><mxGeometry x="40" y="40" width="300" height="240" as="geometry"/></mxCell><mxCell id="t" value="{word}" style="text;html=1;fontSize=20;" vertex="1" parent="c"><mxGeometry x="20" y="20" width="120" height="60" as="geometry"/></mxCell></root></mxGraphModel>"#
            );
            let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
            let mut s = Editor::new(session, None, None, None);
            s.sync(&ui).unwrap();
            ui.set_zoom(2.);
            s.sync(&ui).unwrap();
            s.live.rest();
            s.pointer(&ui, Gesture::Down, (90., 85.), false).unwrap();
            let is_light = |ui: &EditorWindow| {
                let light = letters(ui).expect("the picture follows");
                assert!(
                    !(100..=180).contains(&light),
                    "{background} {word}: {light}"
                );
                light > 180
            };
            drag_to(&ui, &mut s, (92., 86.));
            assert_eq!(is_light(&ui), light_inside, "{background} {word}: at first");
            look_now(&mut s);
            drag_to(&ui, &mut s, (560., 450.));
            assert_eq!(is_light(&ui), !light_inside, "{background} {word}: outside");
            s.pointer(&ui, Gesture::Up, (560., 450.), false).unwrap();
        }
    }

    #[test]
    fn many_letters_on_a_dark_page_are_not_drawn_again_at_every_move() {
        i_slint_backend_testing::init_no_event_loop();
        let (ui, _) = on_dark();
        let mut cells = String::new();
        for i in 0..60 {
            let (x, y) = (20 + 45 * (i % 10), 20 + 25 * (i / 10));
            for (kind, value, style, y) in [
                ("s", "", "fillColor=#DAE8FC;", y + 300),
                ("t", "Ab", "text;html=1;", y),
            ] {
                cells += &format!(
                    r#"<mxCell id="{kind}{i}" value="{value}" style="{style}" vertex="1" parent="1"><mxGeometry x="{x}" y="{y}" width="40" height="20" as="geometry"/></mxCell>"#
                );
            }
        }
        let xml = format!(
            r#"<mxGraphModel pageWidth="800" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/>{cells}</root></mxGraphModel>"#
        );
        let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let mut s = Editor::new(session, None, None, None);
        s.sync(&ui).unwrap();
        let texts = s.active().nodes.iter().filter(|n| n.label == "Ab");
        s.cursor.nodes = texts.map(|n| n.id).collect();
        assert_eq!(s.cursor.nodes.len(), 60);
        s.pointer(&ui, Gesture::Down, (30., 30.), false).unwrap();
        assert_eq!(s.cursor.nodes.len(), 60, "all of them are held");
        s.live.rest();
        drag_to(&ui, &mut s, (32., 32.));
        let count = |s: &Editor| s.cursor.stand_in.as_ref().unwrap().count();
        assert_eq!(count(&s), (1, 1));
        let first = ui.get_drag_art();
        // Over all the others, each move over other ones.
        s.cursor.stand_in.as_mut().unwrap().wait(true);
        for i in 0..50 {
            drag_to(&ui, &mut s, (30. + 7. * i as f32, 330.));
        }
        drag_to(&ui, &mut s, (30., 330.));
        assert_eq!(count(&s), (1, 1), "nothing is looked at or made");
        assert!(ui.get_drag_art() == first, "the picture still follows");
        assert!(s.live.looks_soon, "but the last place is not forgotten");
        // The pointer rests, and the wait is over.
        look_now(&mut s);
        s.look_again(&ui);
        assert_eq!(count(&s), (2, 2));
        assert!(ui.get_drag_art() != first);
        assert!(!s.live.looks_soon);
        s.look_again(&ui);
        assert_eq!(count(&s), (2, 2), "it is right here");
        // On, but over the same ones: only a look.
        look_now(&mut s);
        drag_to(&ui, &mut s, (31., 331.));
        assert_eq!(count(&s), (3, 2));
    }

    #[test]
    fn a_shape_without_connectors_follows_in_the_pause_after_a_slow_frame() {
        i_slint_backend_testing::init_no_event_loop();
        for copy in [false, true] {
            let (ui, mut s) = on_dark();
            ui.set_duplicate_drag(copy);
            let from = (90., 85.);
            s.pointer(&ui, Gesture::Down, from, false).unwrap();
            let drag = s.cursor.drag.expect("the text is held");
            let to = |s: &mut Editor, p: Point| {
                s.at = Some(p);
                let b = s.guided(&ui, drag, p);
                s.follow(&ui, &drag, b);
            };
            to(&mut s, (100., 95.));
            assert_eq!(letters(&ui), None, "the first frame comes at once");
            s.follow_now(&ui);
            assert!(s.live.is_on());
            s.live.slow = false;
            to(&mut s, (110., 100.));
            assert_eq!(letters(&ui), None, "the drawing keeps up");
            s.live.rest();
            to(&mut s, (120., 110.));
            let dark = letters(&ui).expect("the picture follows");
            assert!(dark < 100, "dark letters on the light container: {dark}");
            let first = ui.get_drag_art();
            to(&mut s, (130., 115.));
            assert!(ui.get_drag_art() == first, "made once");
            // Out on the dark page, still in the same pause.
            look_now(&mut s);
            to(&mut s, (560., 450.));
            let light = letters(&ui).expect("the picture follows");
            assert!(light > 180, "light letters on the dark page: {light}");
            // The frame after the pause takes its place.
            s.follow_now(&ui);
            assert!(s.live.is_on());
            assert_eq!(letters(&ui), None);
        }
    }

    #[test]
    fn a_shape_from_a_pane_follows_in_the_pause_after_a_slow_frame() {
        i_slint_backend_testing::init_no_event_loop();
        let (ui, mut s) = on_dark();
        let text = DragItem {
            from: DragFrom::Preset,
            key: Default::default(),
            index: 6,
        };
        s.lift(&ui, &text, &Default::default()).unwrap();
        s.aim(&ui, (560., 450.)).unwrap();
        assert!(letters(&ui).is_some_and(|c| c > 180));
        s.follow_now(&ui);
        assert!(s.live.is_on());
        assert_eq!(letters(&ui), None, "the drawing shows it");
        s.live.rest();
        s.aim(&ui, (540., 430.)).unwrap();
        assert!(letters(&ui).is_some_and(|c| c > 180), "it follows");
        let place = ui.get_drag_box();
        let carried = s.carried.as_mut().unwrap();
        carried.stand_in.as_mut().unwrap().wait(false);
        s.aim(&ui, (190., 160.)).unwrap();
        assert!(letters(&ui).is_some_and(|c| c < 100), "on the container");
        assert!((ui.get_drag_box().left - place.left + 350.).abs() < 0.1);
        s.follow_now(&ui);
        assert!(s.live.is_on());
        assert_eq!(letters(&ui), None);
    }
}
