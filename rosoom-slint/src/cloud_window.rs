// SPDX-License-Identifier: MPL-2.0
use super::{CloudGroup, CloudSource, CloudTile, EditorWindow};
use anyhow::{Context, Result};
use rosoom_core::{
    cloud::{self, Icon, Library, Panel, Product},
    edit::DiagramSession,
    picture::{Background, PictureOptions},
};
use rosoom_sets::{Action, SOURCES, SetPage};
use slint::{ComponentHandle, Image, SharedPixelBuffer, VecModel};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

pub fn options(index: i32) -> PictureOptions {
    PictureOptions {
        target: match index {
            1 => Background::Light,
            2 => Background::Dark,
            3 => Background::White,
            _ => Background::Any,
        },
    }
}

#[derive(Clone, Copy)]
pub(super) enum Sign {
    Resource(&'static Icon),
    Product(&'static Product),
    Frame(&'static str),
    Local(usize),
}

#[derive(Default)]
pub struct Catalog {
    panel: Panel,
    root: Option<PathBuf>,
    files: Vec<cloud::LocalFile>,
    rows: Vec<Sign>,
    libraries: HashMap<&'static str, Library>,
    cancel: Option<Arc<AtomicBool>>,
}

fn thumbnail(tree: rosoom_core::SvgTree) -> Result<Image> {
    let mut pix = resvg::tiny_skia::Pixmap::new(80, 80).context("thumbnail")?;
    let size = tree.size();
    let scale = 80. / size.width().max(size.height());
    let transform = resvg::tiny_skia::Transform::from_row(
        scale,
        0.,
        0.,
        scale,
        (80. - size.width() * scale) / 2.,
        (80. - size.height() * scale) / 2.,
    );
    resvg::render(&tree, transform, &mut pix.as_mut());
    Ok(Image::from_rgba8_premultiplied(
        SharedPixelBuffer::clone_from_slice(pix.data(), 80, 80),
    ))
}

fn matches_query(p: &Product, query: &str) -> bool {
    let category = cloud::category(p.style);
    let aliases = match category {
        "Database" => "database قاعدة بيانات",
        "Storage" => "storage تخزين",
        "Network" => "network شبكة",
        "Compute" => "compute خادم حوسبة",
        "Security" => "security أمان",
        _ => "",
    };
    let words = format!(
        "{} {} {} {} {} {}",
        p.name, p.set, p.ar, p.aliases, category, aliases
    )
    .to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|word| words.contains(word))
}
// Keep frame presets in the desktop picker. A drawing stores an ordinary
// editable container, independent of the provider pack.
const BOUNDARIES: &[(&str, &str, &str)] = &[
    ("aws", "AWS Cloud", "سحابة أمازون"),
    ("aws", "Region", "منطقة"),
    ("aws", "Availability Zone", "منطقة التوافر"),
    ("aws", "VPC", "شبكة أمازون الافتراضية الخاصة"),
    ("aws", "Public subnet", "شبكة فرعية عامة"),
    ("aws", "Private subnet", "شبكة فرعية خاصة"),
    ("aws", "Security group", "مجموعة أمان"),
    ("azure", "Azure Subscription", "اشتراك أزور"),
    ("azure", "Resource Group", "مجموعة موارد أزور"),
    ("azure", "VNet", "شبكة أزور الافتراضية"),
    ("gcp", "GCP Project", "مشروع جوجل"),
    ("gcp", "GCP VPC", "شبكة جوجل الافتراضية الخاصة"),
    ("kubernetes", "Kubernetes Cluster", "عنقود كوبرنيتس"),
    ("kubernetes", "Namespace", "نطاق أسماء"),
];

fn raster_thumbnail(image: &cloud::Raster) -> Result<Image> {
    use resvg::tiny_skia::{Pixmap, PixmapPaint, PixmapRef, Transform};
    let (pixels, w, h) = image.pixels();
    let source = PixmapRef::from_bytes(pixels, w, h).context("pixels")?;
    let scale = 80. / w.max(h) as f32;
    let mut pix = Pixmap::new(80, 80).context("thumbnail")?;
    pix.draw_pixmap(
        0,
        0,
        source,
        &PixmapPaint::default(),
        Transform::from_row(
            scale,
            0.,
            0.,
            scale,
            40. - w as f32 * scale / 2.,
            40. - h as f32 * scale / 2.,
        ),
        None,
    );
    Ok(Image::from_rgba8_premultiplied(
        SharedPixelBuffer::clone_from_slice(pix.data(), 80, 80),
    ))
}

impl Catalog {
    fn open(root: Option<PathBuf>) -> Self {
        use std::io::Read;
        let mut out = Self {
            root,
            ..Self::default()
        };
        if let Some(dir) = &out.root {
            out.files = cloud::local_set(&dir.join("logos"), "mine").unwrap_or_default();
            out.files.truncate(32);
            let mut data = String::new();
            if let Ok(file) = std::fs::File::open(dir.join("choices.txt"))
                && file.take(65536).read_to_string(&mut data).is_ok()
            {
                for line in data.lines().take(256) {
                    if let Some(key) = line.strip_prefix('*') {
                        out.panel.favourites.push(key.into());
                    } else if let Some(key) = line.strip_prefix('+')
                        && out.panel.recent.len() < 16
                    {
                        out.panel.recent.push(key.into());
                    }
                }
            }
        }
        out
    }
    fn save_choices(&self) -> Result<()> {
        use std::io::Write;
        let Some(dir) = &self.root else { return Ok(()) };
        std::fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        for id in &self.panel.recent {
            writeln!(tmp, "+{id}")?;
        }
        for id in &self.panel.favourites {
            writeln!(tmp, "*{id}")?;
        }
        tmp.persist(dir.join("choices.txt"))?;
        Ok(())
    }
    fn key(&self, row: Sign) -> Option<&str> {
        match row {
            Sign::Resource(icon) => Some(&icon.id),
            Sign::Product(p) => Some(p.name),
            Sign::Local(i) => Some(&self.files[i].key),
            Sign::Frame(_) => None,
        }
    }
    fn remember(&mut self, path: &Path) -> Result<()> {
        let dir = self.root.as_ref().context("data folder")?.join("logos");
        anyhow::ensure!(self.files.len() < 32, "logo limit");
        cloud::LocalFile::index(path, "mine")?.remember(&dir)?;
        self.files = cloud::local_set(&dir, "mine")?;
        Ok(())
    }

    fn search(&mut self, ui: &EditorWindow, query: &str) {
        let dark = ui.get_dark();
        let mut tiles = Vec::new();
        self.rows.clear();
        let mut groups = Vec::new();
        let mut top = 0;
        let filter = ui.get_cloud_filter();
        let query_lower = query.to_lowercase();
        for (group, (key, name)) in [
            ("kubernetes", "Kubernetes"),
            ("aws", "AWS"),
            ("azure", "Azure"),
            ("gcp", "Google Cloud"),
            ("microsoft", "Microsoft"),
            ("oci", "Oracle"),
            ("cisco", "Cisco"),
            ("alibaba", "Alibaba Cloud"),
            ("cloudflare", "Cloudflare"),
            ("digitalocean", "DigitalOcean"),
            ("github", "GitHub"),
            ("postgresql", "PostgreSQL"),
            ("python", "Python"),
            ("reddit", "Reddit"),
            (
                "mine",
                if ui.get_rtl() {
                    "شعاراتي"
                } else {
                    "My logos"
                },
            ),
            (
                "frames",
                if ui.get_rtl() {
                    "إطارات"
                } else {
                    "Frames"
                },
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let group_filter = match key {
                "mine" => 11,
                "frames" => 12,
                _ => (group as i32 + 1).min(8),
            };
            if !matches!(filter, 0 | 9 | 10)
                && filter != group_filter
                && !(key == "frames" && matches!(filter, 1..=4))
            {
                continue;
            }
            let mut rows: Vec<_> = if key == "frames" {
                BOUNDARIES
                    .iter()
                    .filter_map(|&(set, en, ar)| {
                        if matches!(filter, 1..=4)
                            && ["", "kubernetes", "aws", "azure", "gcp"][filter as usize] != set
                        {
                            return None;
                        }
                        let words = format!("{set} {en} {ar} frame إطار").to_lowercase();
                        query_lower
                            .split_whitespace()
                            .all(|w| words.contains(w))
                            .then_some(Sign::Frame(if ui.get_rtl() { ar } else { en }))
                    })
                    .collect()
            } else if key == "mine" {
                self.files
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| f.name.to_lowercase().contains(&query_lower))
                    .map(|(i, _)| Sign::Local(i))
                    .collect()
            } else if key == "kubernetes" {
                self.panel
                    .search(query)
                    .into_iter()
                    .map(Sign::Resource)
                    .collect()
            } else {
                cloud::PRODUCTS
                    .iter()
                    .filter(|p| p.set == key && matches_query(p, query))
                    .map(Sign::Product)
                    .collect()
            };
            let recent = |row: &Sign| {
                self.key(*row)
                    .and_then(|id| self.panel.recent.iter().position(|v| &**v == id))
            };
            let favourite = |row: &Sign| {
                self.key(*row)
                    .is_some_and(|id| self.panel.favourites.iter().any(|v| &**v == id))
            };
            if filter == 9 {
                rows.retain(|r| recent(r).is_some());
            }
            if filter == 10 {
                rows.retain(favourite);
            }
            rows.sort_by_key(|r| {
                (
                    filter != 9 && !favourite(r),
                    recent(r).unwrap_or(usize::MAX),
                )
            });
            if rows.is_empty() {
                continue;
            }
            let provider = SOURCES
                .iter()
                .position(|src| src.id == key)
                .map_or(-1, |idx| idx as i32);
            groups.push(CloudGroup {
                top,
                label: name.into(),
                provider,
                loaded: self.libraries.contains_key(key),
            });
            top += if provider >= 0 { 30 + 12 } else { 34 };
            let mut count = 0;
            for row in rows {
                let (label, image) = match row {
                    Sign::Frame(title) => {
                        (title, cloud::symbol("Network", dark).and_then(thumbnail))
                    }
                    Sign::Local(i) => {
                        let file = &self.files[i];
                        (
                            file.name.as_str(),
                            file.load().and_then(|art| match art {
                                cloud::LocalArt::Svg(tree) => thumbnail(tree),
                                cloud::LocalArt::Png(png) => raster_thumbnail(&png),
                            }),
                        )
                    }
                    Sign::Resource(icon) => (&*icon.en, icon.preview(dark).and_then(thumbnail)),
                    Sign::Product(p) => {
                        let lib = self.libraries.get_mut(p.set);
                        let image = if let Some(png) =
                            lib.as_ref().and_then(|l| l.lookup_png(p.style, dark))
                        {
                            raster_thumbnail(&png)
                        } else {
                            lib.and_then(|l| l.lookup_variant(p.style, dark))
                                .map(Ok)
                                .unwrap_or_else(|| cloud::symbol(cloud::category(p.style), dark))
                                .and_then(thumbnail)
                        };
                        (p.name, image)
                    }
                };
                if let Ok(art) = image {
                    let missing = match row {
                        Sign::Product(p) => self
                            .libraries
                            .get(p.set)
                            .and_then(|lib| lib.missing_label(p.style, ui.get_rtl())),
                        _ => None,
                    };
                    tiles.push(CloudTile {
                        pinnable: self.key(row).is_some(),
                        starred: self
                            .key(row)
                            .is_some_and(|id| self.panel.favourites.iter().any(|v| &**v == id)),
                        hint: missing.as_deref().unwrap_or(label).into(),
                        top: top + count / 3 * 96,
                        col: count % 3,
                        label: label.into(),
                        art,
                    });
                    count += 1;
                    self.rows.push(row);
                }
            }
            top += (count + 2) / 3 * 96;
        }
        ui.set_cloud_height(top);
        ui.set_cloud_groups(VecModel::from_slice(&groups));
        ui.set_cloud_tiles(VecModel::from_slice(&tiles));
    }

    pub fn has_sets(&self) -> bool {
        !self.libraries.is_empty()
    }

    pub fn apply(&mut self, doc: &mut DiagramSession) {
        for lib in self.libraries.values_mut() {
            doc.apply_icons(lib, false);
        }
    }

    pub fn place(
        &mut self,
        doc: &mut DiagramSession,
        page: usize,
        layer: usize,
        index: i32,
    ) -> Result<u64> {
        let row = self.sign(index)?;
        let p = &doc.pages()[page];
        let n = p.nodes.len();
        let cols = ((p.width / 120.) as usize).max(1);
        let x = ((n % cols) as f32 + 0.5) * p.width / cols as f32;
        let y = (((n / cols) % ((p.height / 112.) as usize).max(1)) as f32 + 0.5) * p.height
            / ((p.height / 112.) as usize).max(1) as f32;
        // All of it is on the page.
        let (w, h) = size(row);
        let id = self.add(doc, page, layer, row, (x.max(w / 2.), y.max(h / 2.)))?;
        self.used(row);
        Ok(id)
    }

    /// The sign with this place in the list.
    pub(super) fn sign(&self, index: i32) -> Result<Sign> {
        self.rows
            .get(index as usize)
            .copied()
            .context("missing sign")
    }

    /// Put this sign with its middle here.
    pub(super) fn add(
        &mut self,
        doc: &mut DiagramSession,
        page: usize,
        layer: usize,
        sign: Sign,
        (x, y): (f32, f32),
    ) -> Result<u64> {
        let (w, h) = size(sign);
        let (x, y) = (x - w / 2., y - h / 2.);
        match sign {
            Sign::Frame(title) => {
                doc.insert_frame(page, layer, rosoom_core::Box2::new(x, y, w, h), title)
            }
            Sign::Local(i) => doc.drop_file_on_layer(page, layer, &self.files[i], x, y),
            Sign::Resource(i) => doc.drop_icon(page, layer, i, x, y, false),
            Sign::Product(p) => {
                let id = doc.drop_product(page, layer, p, x, y, false)?;
                if let Some(lib) = self.libraries.get_mut(p.set) {
                    doc.apply_icons(lib, false);
                }
                Ok(id)
            }
        }
    }

    /// It comes first among the recent ones, when they are shown again.
    pub(super) fn used(&mut self, sign: Sign) {
        if let Some(id) = self.key(sign).map(Arc::<str>::from) {
            self.panel.recent.retain(|v| *v != id);
            self.panel.recent.insert(0, id);
            self.panel.recent.truncate(16);
            if self.save_choices().is_err() {
                tracing::warn!("cloud preferences unavailable");
            }
        }
    }
}

/// How large a sign is on the page.
fn size(sign: Sign) -> (f32, f32) {
    match sign {
        Sign::Resource(i) => (i.size.0 as f32, i.size.1 as f32),
        Sign::Product(_) => (80., 64.),
        Sign::Local(_) => (64., 64.),
        Sign::Frame(_) => (320., 220.),
    }
}

/// Where the icon sets are kept. "Delete my data" in the Windows uninstaller
/// deletes the whole `Rosoom` folder, so keep nothing outside it, and no drawing
/// in it.
fn store() -> Option<PathBuf> {
    store_in(|name| std::env::var_os(name).map(PathBuf::from))
}

fn store_in(var: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    let root = if cfg!(windows) {
        var("LOCALAPPDATA")
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|p| p.join(".local/share")))
    };
    root.filter(|p| p.is_absolute())
        .map(|p| p.join("Rosoom/cloud"))
}

/// The folder for what Rosoom keeps, which "Delete my data" deletes.
pub(crate) fn kept() -> Option<PathBuf> {
    store()?.parent().map(PathBuf::from)
}

// All six English excerpts verified verbatim against their SOURCES terms URLs on 2026-12-22.
// Arabic summaries are Rosoom's own descriptions, never replacements for the originals.
fn description(id: &str) -> (&'static str, &'static str, &'static str, &'static str) {
    match id {
        "aws" => (
            "AWS",
            "Amazon",
            "Amazon",
            "تسمح Amazon لعملائها وشركائها باستخدام هذه الأدوات والمواد لرسم مخططات البنية التقنية.",
        ),
        "azure" | "microsoft" => (
            if id == "azure" {
                "Azure"
            } else {
                "Microsoft 365"
            },
            "Microsoft",
            "مايكروسوفت",
            "تسمح مايكروسوفت باستخدام الأيقونات في المخططات المعمارية ومواد التدريب والوثائق.",
        ),
        "gcp" => (
            "Google Cloud",
            "Google",
            "غوغل",
            "توفّر غوغل أيقونات خدماتها السحابية للمخططات والوثائق التقنية وغيرها.",
        ),
        "oci" => (
            "OCI",
            "Oracle",
            "أوراكل",
            "تتيح أوراكل هذه المواد لرسم مخططات مخصّصة لبنيتك السحابية على OCI.",
        ),
        "cisco" => (
            "Cisco",
            "Cisco",
            "سيسكو",
            "يمكنك استخدام الأيقونات بحرية دون تعديلها.",
        ),
        _ => ("", "", "", ""),
    }
}

fn providers(ui: &EditorWindow, dir: Option<&Path>) {
    let ar = ui.get_rtl();
    let items: Vec<_> = SOURCES
        .iter()
        .map(|s| {
            let page = dir.and_then(|path| SetPage::open(s.id, path).ok());
            let installed = page.as_ref().is_some_and(|p| p.saved_bytes.is_some());
            let (name, site, arabic, summary) = description(s.id);
            CloudSource {
                title: if installed {
                    if ar { format!("مجموعة {name} الرسمية") } else { format!("Official {name} set") }
                } else if ar { format!("احصل على مجموعة {name} الرسمية") } else { format!("Get the official {name} set") }.into(),
                summary: if ar { format!("ملخّص رسوم: {summary}") } else { String::new() }.into(),
                notice: if installed || s.archive.is_none() { String::new() } else if ar {
                    format!("بموافقتك، ينزّل رسوم المجموعة من موقع {arabic} إلى جهازك لاستخدامها في رسوماتك فقط.")
                } else {
                    format!("Rosoom downloads this set from {site}’s site to this computer for use only in your diagrams.")
                }.into(),
                maker: s.maker.into(),
                quote: s.sentence.into(),
                attribution: s.attribution(ar).into(),
                url: s.terms.into(),
                download: s.archive.is_some(),
                installed,
                size: page
                    .filter(|_| installed)
                    .map(|p| {
                        if ar && let Some(bytes) = p.saved_bytes {
                            format!("{bytes} بايت")
                        } else {
                            p.size_label(ar)
                        }
                    })
                    .unwrap_or_default()
                    .into(),
            }
        })
        .collect();
    ui.set_providers(VecModel::from_slice(&items));
}

pub type SharedCatalog = Arc<Mutex<Catalog>>;
pub fn wire(ui: &EditorWindow) -> SharedCatalog {
    let catalog = Arc::new(Mutex::new(Catalog::open(if cfg!(test) {
        None
    } else {
        store()
    })));
    let state = catalog.clone();
    let weak = ui.as_weak();
    ui.on_star_cloud(move |index| {
        let Some(w) = weak.upgrade() else { return };
        let mut c = state.lock().unwrap();
        let Ok(row) = c.sign(index) else { return };
        let Some(id) = c.key(row).map(Arc::<str>::from) else {
            return;
        };
        if let Some(i) = c.panel.favourites.iter().position(|v| *v == id) {
            c.panel.favourites.remove(i);
        } else {
            c.panel.favourites.push(id);
        }
        if c.save_choices().is_err() {
            tracing::warn!("cloud preferences unavailable");
        }
        c.search(&w, &w.get_cloud_query());
    });
    let state = catalog.clone();
    let weak = ui.as_weak();
    ui.on_import_logo(move || {
        let Some(w) = weak.upgrade() else { return };
        if w.get_update_installing() {
            return;
        }
        w.set_picking(true);
        let path = rfd::FileDialog::new()
            .add_filter("SVG / PNG", &["svg", "png"])
            .pick_file();
        w.set_picking(false);
        let Some(path) = path else { return };
        let mut c = state.lock().unwrap();
        if c.remember(&path).is_err() {
            w.set_error(
                if w.get_rtl() {
                    "تعذرت إضافة الشعار. تحقق من الملف والاسم وحدّ ٣٢ شعارًا."
                } else {
                    "Cannot add logo. Check file, duplicate name or 32-logo limit."
                }
                .into(),
            );
            return;
        }
        w.set_cloud_filter(11);
        w.set_cloud_query(Default::default());
        c.search(&w, "");
    });
    let state = catalog.clone();
    let weak = ui.as_weak();
    ui.on_read_terms(move || {
        let Some(w) = weak.upgrade() else { return };
        let Some(source) = SOURCES.get(w.get_provider() as usize) else {
            return;
        };
        // Only open the publisher URL from the compiled catalogue, never document input.
        if webbrowser::open(source.terms).is_err() {
            w.set_cloud_status(
                if w.get_rtl() {
                    "تعذّر فتح الرابط في المتصفح."
                } else {
                    "Could not open the link in your browser."
                }
                .into(),
            );
        }
    });
    let weak = ui.as_weak();
    ui.on_search_cloud(move |q| {
        if let Some(w) = weak.upgrade() {
            providers(&w, store().as_deref());
            state.lock().unwrap().search(&w, &q);
        }
    });
    let weak = ui.as_weak();
    let state = catalog.clone();
    ui.on_cancel_set(move || {
        if let Some(cancel) = state.lock().unwrap().cancel.take() {
            cancel.store(true, Ordering::Release);
        }
        if let Some(w) = weak.upgrade() {
            w.set_cloud_busy(false);
            w.set_cloud_status(Default::default());
        }
    });
    let weak = ui.as_weak();
    let state = catalog.clone();
    ui.on_set_action(move |action| {
        let Some(w) = weak.upgrade() else { return };
        let Some(source) = SOURCES.get(w.get_provider() as usize) else {
            return;
        };
        if w.get_cloud_busy() || w.get_update_installing() {
            return;
        }
        let Some(dir) = store() else {
            w.set_cloud_status(
                if w.get_rtl() {
                    "تعذر فتح مجلد البيانات"
                } else {
                    "Data folder unavailable"
                }
                .into(),
            );
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        state.lock().unwrap().cancel = Some(cancel.clone());
        w.set_cloud_busy(true);
        w.set_cloud_status(
            if w.get_rtl() {
                "جارٍ تجهيز المجموعة…"
            } else {
                "Preparing set…"
            }
            .into(),
        );
        let state = state.clone();
        let weak = w.as_weak();
        let path = if action == 1 {
            w.set_picking(true);
            let picked = rfd::FileDialog::new()
                .add_filter("ZIP", &["zip"])
                .pick_file();
            w.set_picking(false);
            let Some(path) = picked else {
                w.invoke_cancel_set();
                return;
            };
            path
        } else {
            PathBuf::new()
        };
        let result = std::thread::Builder::new().spawn(move || {
            let work = || -> Result<Option<Library>> {
                if action == 3 {
                    return Ok(Some(rosoom_sets::reopen(source.id, &dir)?));
                }
                if action == 2 {
                    SetPage::open(source.id, &dir)?.remove(&dir)?;
                    return Ok(None);
                }
                let mode = if action == 0 {
                    Action::AgreeAndDownload
                } else {
                    Action::UseDownloadedFile(&path)
                };
                let candidate =
                    rosoom_sets::prepare(source.id, mode, |_| !cancel.load(Ordering::Acquire))?;
                anyhow::ensure!(!cancel.load(Ordering::Acquire), "cancelled");
                candidate.remember(&dir)?;
                Ok(Some(candidate.library))
            };
            let outcome = work();
            let _ = weak.upgrade_in_event_loop(move |w| {
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                let mut catalog = state.lock().unwrap();
                catalog.cancel = None;
                let message = match outcome {
                    Ok(Some(lib)) => {
                        catalog.libraries.insert(source.id, lib);
                        ("تم تثبيت المجموعة", "Set installed")
                    }
                    Ok(None) => {
                        catalog.libraries.remove(source.id);
                        ("أزيلت المجموعة", "Set removed")
                    }
                    Err(_) => (
                        "تعذّر تجهيز المجموعة. تحقق من الملف والشروط.",
                        "Could not prepare this set. Check the archive and terms.",
                    ),
                };
                w.set_cloud_busy(false);
                w.set_cloud_status(if w.get_rtl() { message.0 } else { message.1 }.into());
                providers(&w, Some(&dir));
                catalog.search(&w, &w.get_cloud_query());
                drop(catalog);
                w.invoke_apply_cloud_art();
            });
        });
        if result.is_err() {
            w.set_cloud_busy(false);
            w.set_cloud_status(
                if w.get_rtl() {
                    "تعذر بدء العملية"
                } else {
                    "Unable to start"
                }
                .into(),
            );
        }
    });
    catalog
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::Model;
    #[test]
    fn the_icon_sets_are_in_the_folder_that_delete_my_data_removes() {
        let home = std::env::temp_dir();
        let name = if cfg!(windows) {
            "LOCALAPPDATA"
        } else {
            "XDG_DATA_HOME"
        };
        let kept = store_in(|var| (var == name).then(|| home.clone())).unwrap();
        assert!(kept.starts_with(home.join("Rosoom")), "{kept:?}");
        assert_eq!(store_in(|_| Some("not/absolute".into())), None);
        assert_eq!(store_in(|_| None), None);
    }
    #[test]
    fn choices_and_personal_logos_survive_reopening() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = EditorWindow::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = Some(dir.path().join("cloud"));
        let catalog = wire(&ui);
        *catalog.lock().unwrap() = Catalog::open(root.clone());
        ui.set_cloud_query("EC2".into());
        ui.invoke_search_cloud(ui.get_cloud_query());
        ui.invoke_star_cloud(0);
        let mut doc = DiagramSession::new_blank(640., 480.).unwrap();
        let mut c = catalog.lock().unwrap();
        c.place(&mut doc, 0, 0, 0).unwrap();
        let path = dir.path().join("شعار.svg");
        std::fs::write(&path,br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><circle cx="4" cy="4" r="3"/></svg>"#).unwrap();
        c.remember(&path).unwrap();
        assert!(c.remember(&path).is_err());
        std::fs::remove_file(path).unwrap();
        let mut reopened = Catalog::open(root);
        for filter in [9, 10] {
            ui.set_cloud_filter(filter);
            reopened.search(&ui, "");
            assert_eq!(reopened.rows.len(), 1);
            assert_eq!(reopened.key(reopened.rows[0]), Some("Amazon EC2"));
        }
        ui.set_cloud_filter(11);
        reopened.search(&ui, "شعار");
        reopened.place(&mut doc, 0, 0, 0).unwrap();
        ui.set_cloud_filter(12);
        ui.set_rtl(true);
        reopened.search(&ui, "مجموعة موارد");
        assert_eq!(reopened.rows.len(), 1);
        reopened.place(&mut doc, 0, 0, 0).unwrap();
        assert!(doc.pages()[0].nodes.last().unwrap().frame.is_some());
    }
    #[test]
    fn search_consent_and_drop_offline() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = EditorWindow::new().unwrap();
        let catalog = wire(&ui);
        ui.set_rtl(false);
        ui.invoke_search_cloud("kubernetes pod".into());
        assert!(ui.get_cloud_tiles().row_count() > 0);
        let mut doc = DiagramSession::new_blank(640., 480.).unwrap();
        let mut layer = rosoom_core::edit::Layer {
            name: "Services".into(),
            hidden: false,
            locked: false,
        };
        doc.change_layer(0, 1, layer.clone()).unwrap();
        catalog.lock().unwrap().place(&mut doc, 0, 1, 0).unwrap();
        assert_eq!(doc.pages()[0].nodes.len(), 1);
        ui.set_rtl(true);
        for q in ["storage", "database", "تخزين", "قاعدة بيانات"] {
            ui.invoke_search_cloud(q.into());
            assert!(ui.get_cloud_tiles().row_count() > 0);
        }
        ui.invoke_search_cloud("s3".into());
        assert!(ui.get_cloud_tiles().row_count() > 0);
        catalog.lock().unwrap().place(&mut doc, 0, 1, 0).unwrap();
        assert_eq!(doc.pages()[0].nodes.len(), 2);
        assert!(doc.pages()[0].nodes.iter().all(|n| n.layer == 1));
        layer.locked = true;
        doc.change_layer(0, 1, layer).unwrap();
        assert!(catalog.lock().unwrap().place(&mut doc, 0, 1, 0).is_err());
        assert_eq!(doc.pages()[0].nodes.len(), 2);
        providers(&ui, None);
        assert_eq!(
            ui.get_providers().row_data(0).unwrap().title.as_str(),
            "احصل على مجموعة AWS الرسمية"
        );
        for (index, s) in SOURCES.iter().enumerate() {
            let source = ui.get_providers().row_data(index).unwrap();
            assert!(source.summary.starts_with("ملخّص رسوم: "));
            assert!(!source.size.contains("128"));
            assert_ne!(description(s.id).0, "");
            assert_eq!(source.quote.as_str(), s.sentence);
            assert_eq!(source.size.is_empty(), !source.installed);
            assert_eq!(
                source.notice.is_empty(),
                source.installed || !source.download
            );
            assert_eq!(source.download, s.archive.is_some());
            assert_eq!(source.url.as_str(), s.terms);
        }
        ui.set_rtl(false);
        providers(&ui, None);
        let aws = ui.get_providers().row_data(0).unwrap();
        assert_eq!(aws.title.as_str(), "Get the official AWS set");
        assert!(aws.summary.is_empty());
        assert!(aws.size.is_empty());
        for (i, target) in [
            Background::Any,
            Background::Light,
            Background::Dark,
            Background::White,
        ]
        .into_iter()
        .enumerate()
        {
            let opts = options(i as i32);
            assert_eq!(opts.target, target);
            rosoom_core::write::write_svg_with_options(&doc, 0, opts).unwrap();
            rosoom_render::picture(&doc.pages()[0], opts, 640, 480, &rosoom_render::LocalText)
                .unwrap();
        }
    }
}
