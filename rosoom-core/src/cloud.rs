// SPDX-License-Identifier: MPL-2.0
//! Indexes own metadata only. Registration never reads a file or starts a download.
use crate::{Item, SvgTree, parse};
use anyhow::{Result, bail, ensure};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
};

pub(crate) const MAX_STYLE_BYTES: usize = 24 * 1024;
pub const MAX_ART_BYTES: usize = 256 * 1024;
const PREVIEWS: usize = 24;
#[derive(Clone)]
pub enum Artwork {
    Bundled(fn() -> Result<SvgTree>),
    Bytes(Arc<[u8]>),
    #[cfg(not(target_arch = "wasm32"))]
    File(std::path::PathBuf),
}
impl Artwork {
    pub fn load(&self) -> Result<SvgTree> {
        match self {
            Self::Bundled(load) => load(),
            Self::Bytes(bytes) => read_svg(bytes),
            #[cfg(not(target_arch = "wasm32"))]
            Self::File(path) => {
                use std::io::Read;
                let mut bytes = Vec::new();
                open_regular(path)?
                    .take(MAX_ART_BYTES as u64 + 1)
                    .read_to_end(&mut bytes)?;
                read_svg(&bytes)
            }
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn open_regular(path: &std::path::Path) -> Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let f = opts.open(path)?;
    let metadata = f.metadata()?;
    ensure!(metadata.is_file(), "expected regular file");
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(metadata.file_attributes() & 0x400 == 0, "reparse point");
    }
    Ok(f)
}
pub fn read_svg(bytes: &[u8]) -> Result<SvgTree> {
    ensure!(bytes.len() <= MAX_ART_BYTES, "icon size limit");
    let source = std::str::from_utf8(bytes)?;
    let xml = roxmltree::Document::parse_with_options(
        source,
        roxmltree::ParsingOptions {
            nodes_limit: 4096,
            allow_dtd: false,
            ..Default::default()
        },
    )?;
    ensure!(
        !xml.descendants().any(|n| n.is_pi()),
        "SVG processing instruction"
    );
    let root = xml.root_element();
    ensure!(
        root.tag_name().name() == "svg" && !root.attributes().any(|a| a.name() == "content"),
        "expected standalone SVG"
    );
    ensure!(
        xml.descendants()
            .all(|n| n.attributes().all(|a| !a.name().starts_with("on")
                && (!matches!(a.name(), "href" | "src") || a.value().starts_with('#')))),
        "active content"
    );
    // The general viewer simplifies these effects. Artwork must never be
    // simplified because that can change the maker's mark.
    ensure!(
        !root.descendants().any(|n| matches!(
            n.tag_name().name(),
            "clipPath"
                | "mask"
                | "pattern"
                | "marker"
                | "style"
                | "script"
                | "foreignObject"
                | "animate"
                | "animateMotion"
                | "animateTransform"
                | "set"
        ) || n.attributes().any(|a| matches!(
            a.name(),
            "mask"
                | "clip-path"
                | "filter"
                | "marker"
                | "marker-start"
                | "marker-mid"
                | "marker-end"
        ))),
        "unsupported artwork effects"
    );
    let doc = parse(bytes)?;
    ensure!(
        doc.external.is_empty() && doc.pages.len() == 1,
        "references disabled"
    );
    let [Item::Svg(tree)] = doc.pages[0].items.as_slice() else {
        bail!("expected SVG")
    };
    Ok(tree.clone())
}
#[derive(Clone)]
pub struct Icon {
    pub set: Arc<str>,
    pub id: Arc<str>,
    pub en: Arc<str>,
    pub ar: Arc<str>,
    pub style: Arc<str>,
    pub keywords: Arc<str>,
    pub size: (u16, u16),
    pub drawio: Vec<Arc<str>>,
    pub light: Artwork,
    pub dark: Option<Artwork>,
}
impl Icon {
    pub fn preview(&self, dark: bool) -> Result<SvgTree> {
        if dark && let Some(art) = &self.dark {
            return art.load();
        }
        self.light.load()
    }
}

#[derive(Default)]
pub struct Registry {
    icons: HashMap<Arc<str>, Icon>,
    previews: VecDeque<(Arc<str>, bool, SvgTree)>,
}
impl Registry {
    pub fn add(&mut self, icons: Vec<Icon>) -> Result<()> {
        ensure!(self.icons.len() + icons.len() <= 16384, "icon count limit");
        let mut seen = HashSet::new();
        for i in &icons {
            ensure!(
                !i.id.is_empty()
                    && !i.set.is_empty()
                    && i.id.len() <= 256
                    && i.set.len() <= 128
                    && i.style.len() <= MAX_STYLE_BYTES
                    && i.en.len() <= 512
                    && i.ar.len() <= 512
                    && i.keywords.len() <= 4096
                    && i.drawio.len() <= 128
                    && i.drawio.iter().all(|s| s.len() <= 512)
                    && std::iter::once(&i.light).chain(&i.dark).all(
                        |art| !matches!(art,Artwork::Bytes(bytes) if bytes.len()>MAX_ART_BYTES)
                    )
                    && seen.insert(&i.id)
                    && !self.icons.contains_key(&i.id),
                "invalid or duplicate icon"
            );
        }
        for i in icons {
            self.icons.insert(i.id.clone(), i);
        }
        Ok(())
    }
    pub fn remove(&mut self, set: &str) {
        self.icons.retain(|_, i| &*i.set != set);
        self.previews
            .retain(|(id, _, _)| self.icons.contains_key(id));
    }
    pub fn icons(&self) -> impl Iterator<Item = &Icon> {
        self.icons.values()
    }
    pub fn preview(&mut self, id: &str, dark: bool) -> Result<SvgTree> {
        let i = self
            .icons
            .get(id)
            .ok_or_else(|| anyhow::anyhow!("unknown icon"))?;
        let variant = dark && i.dark.is_some();
        let tree = if let Some(pos) = self
            .previews
            .iter()
            .position(|(key, v, _)| &**key == id && *v == variant)
        {
            self.previews.remove(pos).unwrap().2
        } else {
            i.preview(dark)?
        };
        if self.previews.len() == PREVIEWS {
            self.previews.pop_front();
        }
        self.previews
            .push_back((i.id.clone(), variant, tree.clone()));
        Ok(tree)
    }
}
mod kubernetes;
pub use kubernetes::RESOURCES;
mod library;
mod panel;
mod products;
mod starters;
pub use starters::Starter;
mod raster;
mod stencil;
pub use raster::Raster;
#[cfg(not(target_arch = "wasm32"))]
mod personal;
pub use library::*;
#[cfg(not(target_arch = "wasm32"))]
pub use personal::*;
pub use products::*;
mod signs;
use crate::{Box2, Transform};
pub use panel::Panel;
pub use signs::*;

pub fn resolve(key: &str) -> Option<&'static Icon> {
    if !key.starts_with("mxgraph.kubernetes.") {
        return None;
    }
    RESOURCES
        .iter()
        .find(|i| i.drawio.iter().any(|alias| &**alias == key))
}
pub(crate) fn caption(b: Box2, raw: &str) -> Box2 {
    let top = raw.split(';').any(|kv| kv == "verticalLabelPosition=top");
    Box2::new(
        b.center().0 - 90.,
        if top { b.y - 36. } else { b.y + b.h },
        180.,
        36.,
    )
}
pub(crate) fn place(tree: SvgTree, b: Box2) -> Item {
    let size = tree.size();
    let scale = (b.w / size.width()).min(b.h / size.height());
    let (x, y) = b.center();
    Item::Group {
        opacity: 1.,
        clip: None,
        transform: Transform::from_row(
            scale,
            0.,
            0.,
            scale,
            x - size.width() * scale / 2.,
            y - size.height() * scale / 2.,
        ),
        items: vec![Item::Svg(tree)],
    }
}
pub const FRAMES: &[(&str, &str)] = &[
    ("Cloud", "سحابة"),
    ("Account", "حساب"),
    ("Region", "منطقة"),
    ("Zone", "نطاق"),
    ("Network", "شبكة"),
    ("Public subnet", "شبكة فرعية عامة"),
    ("Private subnet", "شبكة فرعية خاصة"),
    ("Security group", "مجموعة أمان"),
    ("Cluster", "عنقود"),
    ("Namespace", "نطاق أسماء"),
];

#[test]
fn cloud_panel() {
    let mut panel = Panel::default();
    for icon in RESOURCES.iter() {
        icon.preview(true)
            .unwrap_or_else(|e| panic!("{}: {e}", icon.id));
    }
    let pod = panel.search("بود")[0];
    panel.used(pod);
    panel.favourite(panel.search("Service")[0]);
    assert_eq!(panel.search("")[1].id, pod.id);
    let mut s = crate::edit::DiagramSession::new_blank(640., 400.).unwrap();
    let frame = s
        .add_frame(0, Box2::new(0., 0., 400., 300.), "Cluster")
        .unwrap();
    assert_eq!(
        from_style("prIcon=pod;shape=mxgraph.kubernetes.icon;")
            .unwrap()
            .id,
        pod.id
    );
    let id = s.drop_icon(0, 0, pod, 50., 60., true).unwrap();
    s.move_node(0, frame, 15., 5.).unwrap();
    assert_eq!(s.pages()[0].nodes[1].bounds.x, 65.);
    s.fold_frame(0, frame, true).unwrap();
    assert_ne!(s.hit_test_node(0, 70., 80.), Some(id));
    s.fold_frame(0, frame, false).unwrap();
    let xml = crate::write::write_drawio(&s).unwrap();
    let reopened = crate::edit::DiagramSession::from_drawio(xml.as_bytes()).unwrap();
    assert_eq!(
        reopened.pages()[0].nodes[1]
            .cloud_style
            .as_deref()
            .and_then(from_style)
            .map(|i| &i.id),
        Some(&pod.id)
    );
    assert!(reopened.to_document().is_ok());
}

/// Resolve a bundled Kubernetes resource from its saved draw.io style.
pub fn from_style(raw: &str) -> Option<&'static Icon> {
    let field = |prefix: &str| raw.split(';').rev().find_map(|kv| kv.strip_prefix(prefix));
    if let Some(path) = field("image=").and_then(|s| s.strip_prefix("img/lib/kubernetes/")) {
        let code = path.rsplit('/').next()?.strip_suffix(".svg")?;
        return resolve(&format!("mxgraph.kubernetes.{}", code.replace('_', "-")));
    }
    if let Some(code) = field("rosoomKube=") {
        let icon = resolve(&format!("mxgraph.kubernetes.{code}"))?;
        // A picture replaced in draw.io can retain the previous cell metadata.
        if let Some(source) = crate::embedded::source(raw)
            && Some(source.0) != crate::embedded::source(&icon.style).map(|s| s.0)
        {
            return None;
        }
        return Some(icon);
    }
    match field("shape=")? {
        "mxgraph.kubernetes.icon" | "mxgraph.kubernetes.icon2" => {
            let name = field("prIcon=")?;
            resolve(&format!("mxgraph.kubernetes.{name}"))
                .or_else(|| resolve(&format!("mxgraph.kubernetes.{}", name.replace('_', "-"))))
        }
        key => resolve(key),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SVG:&[u8]=br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><circle cx="4" cy="4" r="3"/></svg>"#;
    fn icon(id: String, light: Artwork) -> Icon {
        Icon {
            set: "local".into(),
            id: id.into(),
            en: "local".into(),
            ar: "محلي".into(),
            style: "".into(),
            keywords: "".into(),
            size: (64, 64),
            drawio: vec![],
            light,
            dark: None,
        }
    }
    #[test]
    fn bounded() {
        let mut r = Registry::default();
        for i in 0..=PREVIEWS {
            r.add(vec![icon(i.to_string(), Artwork::Bytes(SVG.into()))])
                .unwrap();
            r.preview(&i.to_string(), true).unwrap();
        }
        assert_eq!(r.previews.len(), PREVIEWS);
        assert_eq!(&*r.previews[0].0, "1");
        r.remove("local");
        assert!(r.previews.is_empty() && r.preview("1", false).is_err());
        assert!(read_svg(&[0; MAX_ART_BYTES + 1]).is_err());
        assert!(read_svg(br#"<svg><image href="https://example.invalid/a"/></svg>"#).is_err());
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn changed_after_index() {
        use std::fs;
        let dir = std::env::temp_dir().join(format!(
            "rosoom-icon-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("sample.svg");
        fs::write(&path, SVG).unwrap();
        let mut r = Registry::default();
        r.add(vec![icon("one".into(), Artwork::File(path.clone()))])
            .unwrap();
        fs::remove_file(&path).unwrap();
        assert!(r.preview("one", false).is_err());
        fs::write(&path, vec![0; MAX_ART_BYTES + 1]).unwrap();
        assert!(r.preview("one", false).is_err());
        fs::write(&path, SVG).unwrap();
        let first = r.preview("one", false).unwrap();
        assert!(Arc::ptr_eq(&first.0, &r.preview("one", true).unwrap().0));
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
