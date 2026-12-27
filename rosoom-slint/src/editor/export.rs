// SPDX-License-Identifier: MPL-2.0
use super::*;
use rosoom_render::{LONGEST_SIDE, LocalText};

fn viewport(
    page: &DiagramPage,
    preset: i32,
    percent: u32,
    border: u32,
    vector: bool,
) -> Result<(Box2, (u32, u32))> {
    let p = page.lower()?;
    let mut region = rosoom_render::ink_bounds(&p, &LocalText)
        .map(|r| {
            Box2::new(
                r.left().floor(),
                r.top().floor(),
                (r.right().ceil() - r.left().floor()).max(1.),
                (r.bottom().ceil() - r.top().floor()).max(1.),
            )
        })
        .unwrap_or_else(|| Box2::new(0., 0., p.width.ceil(), p.height.ceil()));
    ensure!(percent > 0 && border <= LONGEST_SIDE, "invalid size");
    let (w, h) = if preset == 0 && percent != 100 {
        let pixels = |side: f32| (side * percent as f32 / 100.).round().max(1.) as u32;
        (pixels(region.w), pixels(region.h))
    } else {
        picture_size(preset, region)
    };
    let size = (w.saturating_add(2 * border), h.saturating_add(2 * border));
    ensure!(
        vector || size.0.max(size.1) <= LONGEST_SIDE,
        PictureTooLarge
    );
    if border != 0 {
        let pad = border as f32 / (w as f32 / region.w).min(h as f32 / region.h);
        region = Box2::new(
            region.x - pad,
            region.y - pad,
            region.w + 2. * pad,
            region.h + 2. * pad,
        );
    }
    Ok((region, size))
}

fn page_path(path: &Path, index: usize) -> Result<PathBuf> {
    let mut name = path.file_stem().context("file name")?.to_owned();
    name.push(format!("-{:03}.", index + 1));
    name.push(path.extension().context("extension")?);
    Ok(path.with_file_name(name))
}

impl Editor {
    pub(super) fn export_pictures(&self, ui: &EditorWindow, path: &Path, ext: &str) -> Result<()> {
        let scope = ui.get_picture_scope();
        let pages = if scope == 2 {
            0..self.session.pages().len()
        } else {
            self.page..self.page + 1
        };
        let targets = pages
            .map(|i| {
                if scope != 2 {
                    return Ok((i, path.to_owned()));
                }
                let target = page_path(path, i)?;
                ensure!(!target.try_exists()?, "file already exists");
                ensure!(
                    !self
                        .install_dir
                        .as_deref()
                        .is_some_and(|dir| crate::update::path_is_inside_dir(&target, dir)),
                    "managed folder"
                );
                Ok((i, target))
            })
            .collect::<Result<Vec<_>>>()?;
        let xml = (ui.get_embed_diagram() && matches!(ext, "png" | "svg"))
            .then(|| write::write_drawio(&self.session))
            .transpose()?;
        let diagram = xml
            .as_deref()
            .map(|s| s[s.find("<mxfile").unwrap_or(0)..].trim());
        let copy = self.output_copy(ui);
        let session = copy.as_ref().unwrap_or(&self.session);
        let theme = ui.get_picture_background();
        let options = cloud_window::options(theme);
        let preset = if ext == "png" {
            ui.get_picture_size()
        } else {
            0
        };
        let percent = if preset == 0 {
            ui.get_picture_scale().trim().parse()?
        } else {
            100
        };
        let border = ui.get_picture_border().trim().parse()?;
        for (i, target) in targets {
            let mut page = session.shown_page(i);
            if scope == 1 {
                let edges = self
                    .cursor
                    .edge
                    .into_iter()
                    .chain(self.cursor.more.iter().copied());
                // Fragment detaches dangling endpoints and expands selected groups.
                // Apply layer visibility afterwards so a mixed selection can be filtered.
                let source = self.session.shown_page(i);
                let mut part = source.fragment(&self.cursor.nodes, edges)?;
                part.layers.clone_from(&page.layers);
                page = std::borrow::Cow::Owned(part);
            }
            let look = (theme == 2).then(|| Dark::of(ui.get_dark_page()));
            if let Some(dark) = look {
                let mut styled = dark_page(&page, dark);
                styled.background.clone_from(&page.background);
                page = std::borrow::Cow::Owned(styled);
            }
            let opaque_only = matches!(ext, "jpeg" | "jpg" | "gif");
            let fill = ui.get_picture_fill();
            if fill != 0 && page.paper.has_photo() {
                page.to_mut().paper.clear_photo();
            }
            if fill == 2
                || (opaque_only
                    && (fill == 1 || page.background_color().is_none_or(|c| c[3] != 255)))
            {
                let [r, g, b, _] = look.map_or([255; 4], |dark| dark.paper);
                page.to_mut().background = Some(format!("#{r:02x}{g:02x}{b:02x}"));
            } else if fill == 1 {
                page.to_mut().background = None;
            }
            let (region, size) = viewport(&page, preset, percent, border, ext == "svg")?;
            let bytes = match ext {
                "svg" => write::portable_svg(&page, region, options, size, &LocalText, diagram)?
                    .into_bytes(),
                "png" => rosoom_render::png_with_diagram(
                    &page, options, region, size, &LocalText, diagram,
                )?,
                "gif" => rosoom_render::picture_gif(&page, options, region, size, &LocalText)?,
                _ => rosoom_render::picture_encoded(
                    &page,
                    options,
                    region,
                    size,
                    &LocalText,
                    ext == "webp",
                )?,
            };
            ensure!(
                diagram.is_none() || bytes.len() <= rosoom_core::MAX_DOCUMENT_BYTES,
                "large editable image"
            );
            write::create_atomic(&bytes, &target)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scale_then_pad_in_output_pixels() -> Result<()> {
        let session = DiagramSession::new_blank(100., 50.)?;
        let (view, size) = viewport(&session.pages()[0], 0, 200, 7, false)?;
        assert_eq!(size, (214, 114));
        assert_eq!(view.x, -3.5);
        assert!(viewport(&session.pages()[0], 0, 0, 0, false).is_err());
        assert_eq!(
            page_path(Path::new("my.page.webp"), 1)?,
            Path::new("my.page-002.webp")
        );
        Ok(())
    }
}
