// SPDX-License-Identifier: MPL-2.0
//! A copy of a diagram with unsaved changes, for the case that the app does not get to
//! close. It is a draw.io file, whatever the diagram was opened from.
//!
//! A save may refuse: the new file would hold more than one may, or it cannot be put
//! together with the file it is from. A copy never does for these reasons. It then holds
//! what the editor holds, and names the rest.
use crate::{edit::DiagramSession, formats::WIDE, write::write_wide};
use anyhow::{Result, ensure};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// What the opened file has and a copy, or the diagram made from one, has not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Loss {
    /// Part of the formatting of a label that was edited.
    Formatting,
    /// What the file has and Rosoom does not show.
    Unshown,
    /// Some of the shapes. They could not be written so that they are read again.
    Shapes,
}

impl Loss {
    const ALL: [Self; 3] = [Self::Formatting, Self::Unshown, Self::Shapes];

    /// The name in the note beside a copy. It never changes.
    pub fn name(self) -> &'static str {
        match self {
            Self::Formatting => "formatting",
            Self::Unshown => "unshown",
            Self::Shapes => "shapes",
        }
    }

    /// The loss with this name. One that only another version knows is
    /// [`Unshown`](Self::Unshown).
    pub fn named(name: &str) -> Self {
        let mut known = Self::ALL.into_iter();
        known
            .find(|loss| loss.name() == name)
            .unwrap_or(Self::Unshown)
    }
}

/// A copy of unsaved work.
#[derive(Debug, Clone)]
pub struct WorkCopy {
    pub bytes: Vec<u8>,
    /// It lacks what the opened file has and Rosoom does not show.
    pub unshown: bool,
    /// It lacks some of the shapes that the editor holds.
    pub shapes: bool,
}

impl WorkCopy {
    /// What it lacks.
    pub fn lost(&self) -> impl Iterator<Item = Loss> + use<> {
        let shapes = self.shapes.then_some(Loss::Shapes);
        self.unshown
            .then_some(Loss::Unshown)
            .into_iter()
            .chain(shapes)
    }
}

/// A mistake in the writer is no reason to lose the work either.
fn tried<T>(what: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(what)).unwrap_or_else(|_| Err(anyhow::anyhow!("it failed")))
}

fn cells(session: &DiagramSession) -> usize {
    let pages = session.pages().iter();
    pages
        .map(|p| p.nodes.len() + p.edges.iter().map(|e| 1 + e.labels.len()).sum::<usize>())
        .sum()
}

/// Write a copy, and count what is there when it is read again. What nobody can read is no
/// copy.
fn readable(session: &DiagramSession, keep: bool) -> Result<(WorkCopy, usize)> {
    let (xml, unshown) = write_wide(session, keep)?;
    let bytes = xml.into_bytes();
    let again = open(&bytes)?;
    ensure!(
        again.pages().len() == session.pages().len(),
        "a page is missing"
    );
    let found = cells(&again);
    let shapes = found < cells(session);
    let copy = WorkCopy {
        bytes,
        unshown,
        shapes,
    };
    Ok((copy, found))
}

pub fn write(session: &DiagramSession) -> Result<WorkCopy> {
    best(|keep| tried(|| readable(session, keep)))
}

/// The copy with the most of the work. `copy` makes one with what belongs to the opened
/// file, or without.
fn best(copy: impl Fn(bool) -> Result<(WorkCopy, usize)>) -> Result<WorkCopy> {
    let whole = match copy(true) {
        Ok((whole, _)) if !whole.shapes => return Ok(whole),
        whole => whole,
    };
    match (whole, copy(false)) {
        (Ok(whole), Ok(plain)) if plain.1 > whole.1 => Ok(plain.0),
        (Ok(whole), _) => Ok(whole.0),
        (Err(_), plain) => Ok(plain?.0),
    }
}

/// Read a copy again. It is our own file, and may hold more than one that a save writes.
pub fn open(bytes: &[u8]) -> Result<DiagramSession> {
    DiagramSession::from_drawio_in(bytes, &WIDE)
}

/// Say what a copy does not have. Empty if it has everything.
pub fn message(lost: &[Loss], rtl: bool) -> String {
    let say = |loss: &Loss| match (loss, rtl) {
        (Loss::Formatting, false) => "A label that was edited has lost part of its formatting.",
        (Loss::Formatting, true) => "فقدت تسمية عُدّلت جزءًا من تنسيقها.",
        (Loss::Unshown, false) => {
            "The copy does not have the parts of the file that Rosoom does not show."
        }
        (Loss::Unshown, true) => "ليس في النسخة ما كان في الملف من أجزاء لا يعرضها رسوم.",
        (Loss::Shapes, false) => "Some shapes are missing in the copy.",
        (Loss::Shapes, true) => "تنقص النسخة بعض الأشكال.",
    };
    lost.iter().map(say).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_loss_has_a_name_of_its_own() {
        for loss in Loss::ALL {
            assert_eq!(Loss::named(loss.name()), loss);
        }
        assert_eq!(Loss::named("holograms"), Loss::Unshown);
        assert_eq!(message(&[], true), "");
        assert_eq!(message(&Loss::ALL, false).lines().count(), 3);
    }

    #[test]
    fn a_copy_without_all_shapes_says_so() {
        // Of three shapes, this many are found again.
        let made = |unshown: bool, found: usize| {
            let copy = WorkCopy {
                bytes: vec![],
                unshown,
                shapes: found < 3,
            };
            Ok((copy, found))
        };
        let lost = |whole: Option<usize>, plain: Option<usize>| -> Vec<Loss> {
            let copy = best(|keep| {
                let found = if keep { whole } else { plain };
                found.map_or_else(|| Err(anyhow::anyhow!("not readable")), |n| made(!keep, n))
            });
            copy.unwrap().lost().collect()
        };
        assert_eq!(lost(Some(3), None), []);
        assert_eq!(lost(Some(2), Some(3)), [Loss::Unshown]);
        assert_eq!(lost(Some(2), Some(2)), [Loss::Shapes]);
        assert_eq!(lost(Some(2), None), [Loss::Shapes]);
        assert_eq!(lost(Some(1), Some(2)), [Loss::Unshown, Loss::Shapes]);
        assert_eq!(lost(None, Some(2)), [Loss::Unshown, Loss::Shapes]);
    }

    const FILE: &str = r#"<mxfile host="x" keep="me"><diagram id="d" name="One"><mxGraphModel grid="1"><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" value="First" style="html=0;" vertex="1" parent="1"><mxGeometry x="10" y="10" width="90" height="40" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"#;

    #[test]
    fn plain_recovery_keeps_custom_grid_settings_without_the_source_flag() {
        let xml = FILE.replace(
            r#"grid="1""#,
            r##"grid="1" gridSize="12" gridColor="#123456""##,
        );
        let session = DiagramSession::from_drawio(xml.as_bytes()).unwrap();
        let (plain, found) = readable(&session, false).unwrap();
        assert!(plain.unshown && found == 1);
        let text = std::str::from_utf8(&plain.bytes).unwrap();
        assert!(!text.contains(" grid="));
        let again = open(&plain.bytes).unwrap();
        let paper = &again.pages()[0].paper;
        assert_eq!(paper.grid, 12.);
        assert_eq!(paper.grid_color.as_deref(), Some("#123456"));
    }

    #[test]
    fn a_diagram_can_be_written_without_the_file_it_is_from() {
        let session = DiagramSession::from_drawio(FILE.as_bytes()).unwrap();
        let (whole, found) = readable(&session, true).unwrap();
        let text = String::from_utf8(whole.bytes).unwrap();
        assert!(!whole.unshown && found == 1);
        assert!(text.contains("keep=\"me\"") && text.contains("grid=\"1\""));

        let (plain, found) = readable(&session, false).unwrap();
        let text = String::from_utf8(plain.bytes.clone()).unwrap();
        assert!(plain.unshown && found == 1 && !text.contains("grid"));
        let again = open(&plain.bytes).unwrap();
        let (a, b) = (&session.pages()[0], &again.pages()[0]);
        assert_eq!(a.name, b.name);
        assert_eq!(a.nodes[0].label, b.nodes[0].label);
        assert_eq!(a.nodes[0].bounds, b.nodes[0].bounds);

        // The values of the file are part of the work, and stay without it too.
        let file = Some(vec![("client".to_owned(), "منى".to_owned())]);
        let change = crate::edit::DataChange {
            cell: None,
            page: None,
            file: file.clone(),
        };
        let mut session = session;
        assert!(session.set_data(0, change).unwrap());
        for keep in [true, false] {
            let (copy, _) = readable(&session.without_history(), keep).unwrap();
            assert_eq!(open(&copy.bytes).unwrap().file_data(), file);
        }

        // A new diagram has no file that anything could be missing from.
        let new = DiagramSession::new_blank(800., 600.).unwrap();
        assert!(!readable(&new, false).unwrap().0.unshown);
    }
}
