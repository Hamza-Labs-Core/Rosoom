// SPDX-License-Identifier: MPL-2.0
//! Static set indexes. No filesystem, network, font or SVG work at registration.
use crate::{Item, SvgTree, parse};
use anyhow::{Result, bail, ensure};
use std::sync::OnceLock;

pub struct Artwork {
    bytes: &'static [u8],
    tree: OnceLock<SvgTree>,
}
impl Artwork {
    pub const fn new(bytes: &'static [u8]) -> Self {
        Self {
            bytes,
            tree: OnceLock::new(),
        }
    }
    pub fn load(&self) -> Result<SvgTree> {
        if let Some(t) = self.tree.get() {
            return Ok(t.clone());
        }
        ensure!(self.bytes.len() <= 256 * 1024, "oversize icon");
        let doc = parse(self.bytes)?;
        ensure!(
            doc.external.is_empty() && doc.pages.len() == 1,
            "external or multiple pages"
        );
        let [Item::Svg(tree)] = doc.pages[0].items.as_slice() else {
            bail!("expected a standalone SVG")
        };
        Ok(self.tree.get_or_init(|| tree.clone()).clone())
    }
}

pub struct Icon {
    pub set: &'static str,
    pub style: &'static str,
    pub id: &'static str,
    pub en: &'static str,
    pub ar: &'static str,
    pub keywords: &'static str,
    pub size: (u16, u16),
    pub drawio: &'static [&'static str],
    pub light: &'static Artwork,
    pub dark: Option<&'static Artwork>,
}
impl Icon {
    /// Second value requests a light plate behind the original artwork.
    pub fn preview(&self, dark: bool) -> Result<(SvgTree, bool)> {
        if dark && let Some(art) = self.dark {
            return Ok((art.load()?, false));
        }
        Ok((self.light.load()?, dark))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lazy_and_bounded() {
        let art=Artwork::new(br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><circle cx="4" cy="4" r="3"/></svg>"#);
        assert!(art.tree.get().is_none());
        assert!(std::sync::Arc::ptr_eq(
            &art.load().unwrap().0,
            &art.load().unwrap().0
        ));
        assert!(Artwork::new(&[0; 262145]).load().is_err());
        assert!(
            Artwork::new(br#"<svg><image href="https://example.invalid/a"/></svg>"#)
                .load()
                .is_err()
        );
    }
}
