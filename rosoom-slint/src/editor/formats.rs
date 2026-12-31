// SPDX-License-Identifier: MPL-2.0
//! The open formats a diagram is saved in: draw.io, OpenDocument, SVG, Mermaid
//! and Graphviz. The window, its dialogs and the command line all write and
//! check them here. The log gets counts, never a name or a label.
use super::*;

/// A format that a whole diagram is written in and read back from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Format {
    Drawio,
    Odg,
    Otg,
    Fodg,
    Svg,
    Mermaid,
    Dot,
}

impl Format {
    /// By the ending of a file, in small letters and without the dot.
    pub fn of(extension: &str) -> Option<Self> {
        Some(match extension {
            "drawio" => Self::Drawio,
            "odg" => Self::Odg,
            "otg" => Self::Otg,
            "fodg" => Self::Fodg,
            "svg" => Self::Svg,
            "mmd" | "mermaid" => Self::Mermaid,
            "dot" | "gv" => Self::Dot,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::Drawio => "drawio",
            Self::Odg => "odg",
            Self::Otg => "otg",
            Self::Fodg => "fodg",
            Self::Svg => "svg",
            Self::Mermaid => "mermaid",
            Self::Dot => "dot",
        }
    }

    pub fn is_text(self) -> bool {
        matches!(self, Self::Mermaid | Self::Dot)
    }

    pub fn is_open_document(self) -> bool {
        matches!(self, Self::Odg | Self::Otg | Self::Fodg)
    }

    /// Everything that Rosoom knows of a diagram is in the file.
    pub fn is_whole(self) -> bool {
        !self.is_text()
    }
}

/// The bytes of a file with the whole diagram. An SVG shows `page`, and holds
/// the others too.
pub(super) fn write(session: &DiagramSession, format: Format, page: usize) -> Result<Vec<u8>> {
    let pages = session.pages();
    let span = tracing::info_span!(
        "write",
        format = format.name(),
        pages = pages.len(),
        shapes = pages.iter().map(|p| p.nodes.len()).sum::<usize>(),
        connectors = pages.iter().map(|p| p.edges.len()).sum::<usize>(),
    );
    let _inside = span.enter();
    let written = match format {
        Format::Drawio => write::write_drawio(session).map(String::into_bytes),
        Format::Odg => write::write_odg(session),
        Format::Otg => write::write_otg(session),
        Format::Fodg => write::write_fodg(session).map(String::into_bytes),
        Format::Svg => rosoom_render::editable_svg(session, page).map(String::into_bytes),
        Format::Mermaid => write::write_mermaid(session).map(String::into_bytes),
        Format::Dot => write::write_dot(session).map(String::into_bytes),
    };
    match &written {
        Ok(bytes) => tracing::info!(bytes = bytes.len(), "wrote a diagram"),
        Err(_) => tracing::warn!("could not write a diagram"),
    }
    written
}

/// What was written opens again with as many pages. A save asks this before it
/// replaces the file.
pub(super) fn reads_back(data: &[u8], format: Format, pages: usize) -> bool {
    let import = |name| {
        let found = rosoom_core::import::import_diagram(data, Some(name));
        found.ok().flatten().map(|found| found.session)
    };
    let read = match format {
        Format::Odg | Format::Otg | Format::Fodg => {
            DiagramSession::from_odg(data).ok().map(|(read, _)| read)
        }
        Format::Mermaid => import("a.mmd"),
        Format::Dot => import("a.dot"),
        Format::Drawio | Format::Svg => DiagramSession::from_drawio(data).ok(),
    };
    read.is_some_and(|read| read.pages().len() == pages)
}

/// The diagram of any file that can be edited, and how many kinds of parts it
/// had that Rosoom left out.
pub(super) fn read(path: &Path) -> Result<(DiagramSession, usize)> {
    let bytes = read_file(path)?;
    let format = Format::of(&output_extension(path));
    if format.is_some_and(Format::is_open_document)
        && let Ok((session, unshown)) = DiagramSession::from_odg(&bytes)
    {
        return Ok((session, unshown.len()));
    }
    if let Ok(session) = DiagramSession::from_drawio(&bytes) {
        return Ok((session, 0));
    }
    let imported =
        rosoom_core::import::import_diagram(&bytes, path.file_name().and_then(|s| s.to_str()));
    match imported {
        Ok(Some(found)) => return Ok((found.session, found.unsupported.len())),
        Err(error) if format.is_some_and(Format::is_text) => return Err(error),
        _ => {}
    }
    let doc = rosoom_core::parse_as(&bytes, &data::shown(Some(path)))?;
    ensure!(!doc.pages.is_empty(), "the file has no diagram");
    ensure!(
        doc.pages.iter().all(|p| p.visio.is_some()),
        "the file has a picture, not a diagram that can be edited"
    );
    let session = rosoom_render::edit_visio(doc.pages.iter())?;
    Ok((session, doc.unshown.len()))
}

/// A PDF shows the diagram and holds it. The editor makes one in its print
/// window, and never saves over it, so it is no [`Format`].
fn is_pdf(file: &Path) -> bool {
    output_extension(file) == "pdf"
}

/// Whether [`convert`] can write a file with this ending.
pub fn converts_to(file: &Path) -> bool {
    is_pdf(file) || Format::of(&output_extension(file)).is_some()
}

/// Write the diagram of one file as another, whose ending says the format. A
/// file that is already there is not replaced. It tells how many kinds of
/// parts are not in the new file, as Rosoom does not know them.
pub fn convert(from: &Path, to: &Path) -> Result<usize> {
    // A PDF is read back in the way of a draw.io file.
    let (format, name) = match Format::of(&output_extension(to)) {
        Some(format) => (format, format.name()),
        None if is_pdf(to) => (Format::Drawio, "pdf"),
        None => bail!("Rosoom cannot write a diagram in this format"),
    };
    let (session, left_out) = read(from)?;
    let bytes = if is_pdf(to) {
        let title = to.file_stem().unwrap_or_default().to_string_lossy();
        let bytes = crate::print::editable_pdf(&session, title)?;
        ensure!(
            crate::print::page_count(&bytes)? >= session.pages().len(),
            "the new file would not show every page"
        );
        bytes
    } else {
        write(&session, format, 0)?
    };
    ensure!(
        reads_back(&bytes, format, session.pages().len()),
        "the new file would not open again"
    );
    rosoom_core::write::create_atomic(&bytes, to)?;
    tracing::info!(to = name, left_out, "converted a diagram");
    Ok(left_out)
}

/// The settings file with the format of new diagrams.
const CHOICE: &str = "default-format";

#[derive(Default)]
struct Choice {
    folder: Option<PathBuf>,
    open_document: bool,
}

thread_local! {
    static CHOSEN: RefCell<Choice> = RefCell::default();
}

/// Read the format of new diagrams from `folder`, and keep it there from now
/// on. Without a folder it is `.drawio`, and a choice lasts until the end.
pub fn keep_choice_in(folder: Option<PathBuf>) {
    let kept = folder.as_ref().map(|folder| folder.join(CHOICE));
    let kept = kept.and_then(|file| std::fs::read_to_string(file).ok());
    let open_document = kept.is_some_and(|name| name.trim() == Format::Odg.name());
    CHOSEN.set(Choice {
        folder,
        open_document,
    });
}

/// 0 is `.drawio` and 1 is `.odg`, in the order of Settings.
pub(crate) fn chosen() -> i32 {
    CHOSEN.with_borrow(|choice| choice.open_document.into())
}

pub(crate) fn choose(row: i32) {
    CHOSEN.with_borrow_mut(|choice| {
        choice.open_document = row == 1;
        let format = default_format(choice.open_document).name();
        let kept = choice.folder.as_ref().map(|folder| {
            std::fs::create_dir_all(folder)?;
            std::fs::write(folder.join(CHOICE), format)
        });
        match kept {
            Some(Err(_)) => tracing::warn!("could not keep the format of new diagrams"),
            _ => tracing::info!(format, "chose the format of new diagrams"),
        }
    });
}

fn default_format(open_document: bool) -> Format {
    if open_document {
        Format::Odg
    } else {
        Format::Drawio
    }
}

/// A suggested `.drawio` file, or the `.odg` file in its place. `current` is
/// the open file. It is never the suggestion, as Save as replaces nothing.
pub(super) fn suggested(path: PathBuf, current: Option<&Path>) -> PathBuf {
    let format = default_format(chosen() == 1);
    if format == Format::Drawio {
        return path;
    }
    let path = path.with_extension(format.name());
    if current == Some(path.as_path()) || path.exists() {
        return path.with_file_name(format!("diagram.{}", format.name()));
    }
    path
}
